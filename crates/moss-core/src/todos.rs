//! Persistent 4-column Digital Employee Todos Kanban store under `<moss_home>/todos/`.
//!
//! Layout:
//! - `<moss_home>/todos/.lock` — exclusive/shared advisory `flock` lock file (`0o600`, `O_NOFOLLOW`)
//! - `<moss_home>/todos/index.json` — lightweight column ordering & metadata index (`0o600`, atomic)
//! - `<moss_home>/todos/items/<id>.json` — full [`TodoItem`] payload (`0o600`, `O_NOFOLLOW`, atomic)
//!
//! Security & durability invariants:
//! - Every read and write checks `symlink_metadata` across `<moss_home>`, `todos/`, `todos/items/`,
//!   `.lock`, `index.json`, and `items/<id>.json` and opens files with `O_NOFOLLOW`.
//! - Every mutation acquires an exclusive advisory `flock` on `todos/.lock` before read-modify-write
//!   and commits via `write_file_atomic_no_follow` (`0o600`, `O_EXCL | O_NOFOLLOW`, `fsync`, rename).
//! - IDs, titles, columns, priorities, agent names, session slots, and relative artifact paths are
//!   strictly validated fail-closed.

use std::collections::HashSet;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Deserializer, Serialize};

use crate::brain::{
    check_not_symlink, ensure_real_dir_inside, read_file_no_follow, write_file_atomic_no_follow,
};
use crate::slot::{now_ms, rfc3339};

/// Subdirectory name under `<moss_home>/` storing Kanban todos.
pub const TODOS_DIR: &str = "todos";
/// Schema version for `todos/index.json`.
pub const TODOS_SCHEMA: u32 = 1;
/// Maximum length of a todo ID (`TD-001` or safe ASCII slug).
pub const MAX_TODO_ID_LEN: usize = 48;
/// Maximum Unicode scalar characters for a todo title.
pub const MAX_TODO_TITLE_CHARS: usize = 240;
/// Maximum bytes for a todo description.
pub const MAX_TODO_DESC_BYTES: usize = 16 * 1024;
/// Maximum tags per todo item.
pub const MAX_TODO_TAGS: usize = 32;
/// Maximum checklist steps per todo item.
pub const MAX_TODO_STEPS: usize = 64;
/// Maximum linked artifact paths per todo item.
pub const MAX_TODO_ARTIFACTS: usize = 64;

const LOCK_FILENAME: &str = ".lock";
const INDEX_REL: &str = "todos/index.json";
const ITEMS_DIR_REL: &str = "todos/items";
const DEFAULT_SOURCE: &str = "Owner CLI";

/// Kanban column for a [`TodoItem`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TodoColumn {
    #[default]
    Backlog,
    Doing,
    Review,
    Done,
}

impl TodoColumn {
    pub const ALL: [TodoColumn; 4] = [
        TodoColumn::Backlog,
        TodoColumn::Doing,
        TodoColumn::Review,
        TodoColumn::Done,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            TodoColumn::Backlog => "backlog",
            TodoColumn::Doing => "doing",
            TodoColumn::Review => "review",
            TodoColumn::Done => "done",
        }
    }

    pub fn rank(&self) -> u8 {
        match self {
            TodoColumn::Backlog => 0,
            TodoColumn::Doing => 1,
            TodoColumn::Review => 2,
            TodoColumn::Done => 3,
        }
    }

    /// Parse a column name case-insensitively (`backlog` | `doing` | `review` | `done`).
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "backlog" => Ok(TodoColumn::Backlog),
            "doing" => Ok(TodoColumn::Doing),
            "review" => Ok(TodoColumn::Review),
            "done" => Ok(TodoColumn::Done),
            other => bail!(
                "invalid todo column `{other}` (expected one of: backlog, doing, review, done)"
            ),
        }
    }
}

impl fmt::Display for TodoColumn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TodoColumn {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        Self::parse(s)
    }
}

/// Priority level for a [`TodoItem`].
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub enum TodoPriority {
    P0,
    #[default]
    P1,
    P2,
}

impl TodoPriority {
    pub fn as_str(&self) -> &'static str {
        match self {
            TodoPriority::P0 => "P0",
            TodoPriority::P1 => "P1",
            TodoPriority::P2 => "P2",
        }
    }

    /// Parse a priority token case-insensitively (`P0` | `P1` | `P2`).
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "P0" => Ok(TodoPriority::P0),
            "P1" => Ok(TodoPriority::P1),
            "P2" => Ok(TodoPriority::P2),
            other => bail!("invalid todo priority `{other}` (expected one of: P0, P1, P2)"),
        }
    }
}

impl fmt::Display for TodoPriority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TodoPriority {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        Self::parse(s)
    }
}

/// One checklist step inside a [`TodoItem`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoStep {
    pub text: String,
    #[serde(default)]
    pub done: bool,
}

/// Persistent Kanban todo item matching `notes/web-api-contract.md` §3.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoItem {
    pub id: String,
    pub column: TodoColumn,
    pub priority: TodoPriority,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub steps: Vec<TodoStep>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub session_slot: Option<String>,
    #[serde(default)]
    pub artifact_paths: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub completed_at: Option<String>,
    #[serde(default)]
    pub order: u32,
}

/// Column counts summary matching `notes/web-api-contract.md` §3.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoCounts {
    pub backlog: usize,
    pub doing: usize,
    pub review: usize,
    pub done: usize,
    pub total: usize,
}

/// Payload for creating a new [`TodoItem`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewTodo {
    #[serde(default)]
    pub id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub priority: TodoPriority,
    #[serde(default)]
    pub column: TodoColumn,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub steps: Vec<TodoStep>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub session_slot: Option<String>,
    #[serde(default)]
    pub artifact_paths: Vec<String>,
}

/// Partial update payload for [`TodoStore::update`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoPatch {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub priority: Option<TodoPriority>,
    #[serde(default)]
    pub column: Option<TodoColumn>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub steps: Option<Vec<TodoStep>>,
    /// `Some(Some("agy"))` sets agent, `Some(None)` clears agent, `None` leaves unchanged.
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub agent: Option<Option<String>>,
    /// `Some(Some("slot"))` sets slot, `Some(None)` clears slot, `None` leaves unchanged.
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub session_slot: Option<Option<String>>,
    #[serde(default)]
    pub artifact_paths: Option<Vec<String>>,
    #[serde(default)]
    pub order: Option<u32>,
}

fn deserialize_double_option<'de, T, D>(
    deserializer: D,
) -> std::result::Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TodoIndex {
    #[serde(default = "default_todos_schema")]
    schema: u32,
    #[serde(default = "default_next_seq")]
    next_seq: u64,
    #[serde(default)]
    items: Vec<TodoIndexEntry>,
}

impl Default for TodoIndex {
    fn default() -> Self {
        Self {
            schema: TODOS_SCHEMA,
            next_seq: 1,
            items: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TodoIndexEntry {
    id: String,
    column: TodoColumn,
    priority: TodoPriority,
    order: u32,
    title: String,
    updated_at: String,
}

fn default_todos_schema() -> u32 {
    TODOS_SCHEMA
}

fn default_next_seq() -> u64 {
    1
}

// ---------------------------------------------------------------- Strict Validators

/// Validate a todo ID: `TD-<digits>` or safe ASCII slug (`[A-Za-z0-9][A-Za-z0-9_-]{0,47}`).
/// Rejects `..`, `/`, `\`, leading `.`, whitespace, control characters, and overlong strings.
pub fn validate_todo_id(raw: &str) -> Result<&str> {
    if raw.is_empty() || raw.len() > MAX_TODO_ID_LEN {
        bail!("invalid todo id: must be 1..={MAX_TODO_ID_LEN} ASCII characters");
    }
    if raw.contains("..")
        || raw.contains('/')
        || raw.contains('\\')
        || raw.starts_with('.')
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        bail!("invalid todo id `{raw}`: path traversal or control characters rejected");
    }
    let bytes = raw.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        bail!("invalid todo id `{raw}`: must start with an ASCII letter or digit");
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
    {
        bail!("invalid todo id `{raw}`: only ASCII letters, digits, `-`, and `_` allowed");
    }
    Ok(raw)
}

/// Validate and normalize a todo title (non-empty, single-line, `<= 240` chars, no NUL/control chars).
pub fn validate_title(raw: &str) -> Result<String> {
    if raw.contains('\0') {
        bail!("todo title contains NUL byte");
    }
    let mut cleaned = String::with_capacity(raw.len());
    let mut prev_space = false;
    for ch in raw.chars() {
        if matches!(ch, '\n' | '\r' | '\t') {
            if !prev_space && !cleaned.is_empty() {
                cleaned.push(' ');
                prev_space = true;
            }
            continue;
        }
        if ch.is_control() {
            bail!("todo title contains control character");
        }
        cleaned.push(ch);
        prev_space = ch.is_whitespace();
    }
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        bail!("todo title cannot be empty");
    }
    let count = trimmed.chars().count();
    if count > MAX_TODO_TITLE_CHARS {
        bail!("todo title exceeds {MAX_TODO_TITLE_CHARS} characters ({count})");
    }
    Ok(trimmed.to_string())
}

fn validate_description(raw: &str) -> Result<String> {
    if raw.contains('\0') {
        bail!("todo description contains NUL byte");
    }
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control() || matches!(*c, '\n' | '\r' | '\t'))
        .collect();
    let trimmed = cleaned.trim().to_string();
    if trimmed.len() > MAX_TODO_DESC_BYTES {
        bail!(
            "todo description exceeds {MAX_TODO_DESC_BYTES} bytes ({})",
            trimmed.len()
        );
    }
    Ok(trimmed)
}

fn validate_source(raw: Option<&str>) -> Result<String> {
    let Some(raw) = raw else {
        return Ok(DEFAULT_SOURCE.to_string());
    };
    if raw.contains('\0') {
        bail!("todo source contains NUL byte");
    }
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if matches!(c, '\n' | '\r' | '\t') {
                ' '
            } else {
                c
            }
        })
        .filter(|c| !c.is_control())
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return Ok(DEFAULT_SOURCE.to_string());
    }
    if trimmed.chars().count() > 120 {
        bail!("todo source exceeds 120 characters");
    }
    Ok(trimmed.to_string())
}

/// Validate a todo agent backend (`agy` | `claude`, case-insensitive).
pub fn validate_agent(raw: &str) -> Result<String> {
    let norm = raw.trim().to_ascii_lowercase();
    match norm.as_str() {
        "agy" | "claude" => Ok(norm),
        other => bail!("invalid todo agent `{other}` (expected `agy` or `claude`)"),
    }
}

/// Validate a linked session slot identifier or name (no traversal, slashes, or control chars).
pub fn validate_session_slot(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        bail!("invalid session slot: must be 1..=64 characters");
    }
    if trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.chars().any(char::is_control)
    {
        bail!("invalid session slot `{trimmed}`: traversal or control characters rejected");
    }
    Ok(trimmed.to_string())
}

/// Validate a safe relative artifact path under `outbox/` (no leading `/`, `~`, `\`, `..`, or `.`).
pub fn validate_artifact_path(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 512 {
        bail!("invalid artifact path: must be 1..=512 characters");
    }
    if trimmed.starts_with('/')
        || trimmed.starts_with('~')
        || trimmed.contains('\\')
        || trimmed.chars().any(char::is_control)
    {
        bail!("invalid artifact path `{trimmed}`: must be a safe relative path");
    }
    let mut parts: Vec<&str> = Vec::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(seg) => {
                let Some(s) = seg.to_str() else {
                    bail!("invalid artifact path `{trimmed}`: non-UTF-8 segment");
                };
                if s.is_empty() || s == "." || s == ".." {
                    bail!("invalid artifact path `{trimmed}`: traversal segment rejected");
                }
                parts.push(s);
            }
            _ => {
                bail!("invalid artifact path `{trimmed}`: must contain only normal relative path segments");
            }
        }
    }
    if parts.is_empty() {
        bail!("invalid artifact path `{trimmed}`: empty path");
    }
    Ok(parts.join("/"))
}

fn validate_tags(raw: &[String]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for tag in raw {
        if tag.contains('\0') {
            bail!("todo tag contains NUL byte");
        }
        let cleaned: String = tag
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .to_string();
        if cleaned.is_empty() {
            continue;
        }
        if cleaned.chars().count() > 48 {
            bail!("todo tag `{cleaned}` exceeds 48 characters");
        }
        if seen.insert(cleaned.to_ascii_lowercase()) {
            out.push(cleaned);
        }
        if out.len() > MAX_TODO_TAGS {
            bail!("todo cannot have more than {MAX_TODO_TAGS} tags");
        }
    }
    Ok(out)
}

fn validate_steps(raw: &[TodoStep]) -> Result<Vec<TodoStep>> {
    if raw.len() > MAX_TODO_STEPS {
        bail!("todo cannot have more than {MAX_TODO_STEPS} steps");
    }
    let mut out = Vec::with_capacity(raw.len());
    for step in raw {
        let text = validate_title(&step.text).context("invalid todo step text")?;
        out.push(TodoStep {
            text,
            done: step.done,
        });
    }
    Ok(out)
}

fn validate_artifact_list(raw: &[String]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for path in raw {
        let valid = validate_artifact_path(path)?;
        if seen.insert(valid.clone()) {
            out.push(valid);
        }
        if out.len() > MAX_TODO_ARTIFACTS {
            bail!("todo cannot link more than {MAX_TODO_ARTIFACTS} artifacts");
        }
    }
    Ok(out)
}

fn parse_td_seq(id: &str) -> Option<u64> {
    let rest = id.strip_prefix("TD-")?;
    if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
        rest.parse::<u64>().ok()
    } else {
        None
    }
}

fn item_rel_path(id: &str) -> PathBuf {
    PathBuf::from(format!("{ITEMS_DIR_REL}/{id}.json"))
}

// ---------------------------------------------------------------- Advisory flock Guard

struct TodoLockGuard {
    file: File,
}

impl Drop for TodoLockGuard {
    fn drop(&mut self) {
        // SAFETY: `self.file` holds a valid open file descriptor owned by this guard.
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

fn acquire_lock(todos_dir: &Path, exclusive: bool) -> Result<Option<TodoLockGuard>> {
    let lock_path = todos_dir.join(LOCK_FILENAME);
    check_not_symlink(&lock_path)?;

    let file = if exclusive {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(&lock_path)
            .with_context(|| format!("open lock file {}", lock_path.display()))?
    } else {
        match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&lock_path)
        {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                return Err(e).with_context(|| format!("open lock file {}", lock_path.display()));
            }
        }
    };

    let meta = file
        .metadata()
        .with_context(|| format!("stat lock file {}", lock_path.display()))?;
    if !meta.file_type().is_file() {
        bail!("refusing non-regular lock file {}", lock_path.display());
    }

    let op = if exclusive {
        libc::LOCK_EX
    } else {
        libc::LOCK_SH
    };
    loop {
        // SAFETY: `file` is a valid open file descriptor.
        let rc = unsafe { libc::flock(file.as_raw_fd(), op) };
        if rc == 0 {
            return Ok(Some(TodoLockGuard { file }));
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return Err(err).with_context(|| format!("acquire flock on {}", lock_path.display()));
    }
}

// ---------------------------------------------------------------- TodoStore

/// Persistent, `flock`-serialized, symlink-safe 4-column Kanban Todos store.
#[derive(Debug, Clone)]
pub struct TodoStore {
    moss_home: PathBuf,
}

impl TodoStore {
    pub fn new(moss_home: PathBuf) -> Self {
        Self { moss_home }
    }

    pub fn moss_home(&self) -> &Path {
        &self.moss_home
    }

    pub fn todos_dir(&self) -> PathBuf {
        self.moss_home.join(TODOS_DIR)
    }

    /// List todos, optionally filtered to one [`TodoColumn`], sorted by
    /// `(column, order, created_at, id)`.
    pub fn list(&self, column_filter: Option<TodoColumn>) -> Result<Vec<TodoItem>> {
        if !self.check_existing_dirs_safe()? {
            return Ok(Vec::new());
        }
        let _lock = acquire_lock(&self.todos_dir(), false)?;
        let mut items = self.load_all_items_unlocked()?;
        if let Some(col) = column_filter {
            items.retain(|item| item.column == col);
        }
        sort_items(&mut items);
        Ok(items)
    }

    /// Fetch a single todo item by validated ID.
    pub fn get(&self, id: &str) -> Result<Option<TodoItem>> {
        let valid_id = validate_todo_id(id)?;
        if !self.check_existing_dirs_safe()? {
            return Ok(None);
        }
        let _lock = acquire_lock(&self.todos_dir(), false)?;
        self.read_item_unlocked(valid_id)
    }

    /// Count items per column plus total.
    pub fn counts(&self) -> Result<TodoCounts> {
        let items = self.list(None)?;
        let mut counts = TodoCounts {
            total: items.len(),
            ..TodoCounts::default()
        };
        for item in &items {
            match item.column {
                TodoColumn::Backlog => counts.backlog += 1,
                TodoColumn::Doing => counts.doing += 1,
                TodoColumn::Review => counts.review += 1,
                TodoColumn::Done => counts.done += 1,
            }
        }
        Ok(counts)
    }

    /// Alias of [`Self::counts`] for callers expecting `summary_counts`.
    pub fn summary_counts(&self) -> Result<TodoCounts> {
        self.counts()
    }

    /// Create and atomically persist a new [`TodoItem`].
    pub fn create(&self, new: NewTodo) -> Result<TodoItem> {
        let explicit_id = match new.id.as_deref() {
            Some(raw) => Some(validate_todo_id(raw)?.to_string()),
            None => None,
        };
        let title = validate_title(&new.title)?;
        let description = validate_description(&new.description)?;
        let source = validate_source(new.source.as_deref())?;
        let tags = validate_tags(&new.tags)?;
        let steps = validate_steps(&new.steps)?;
        let agent = match new.agent.as_deref() {
            Some(raw) => Some(validate_agent(raw)?),
            None => None,
        };
        let session_slot = match new.session_slot.as_deref() {
            Some(raw) => Some(validate_session_slot(raw)?),
            None => None,
        };
        let artifact_paths = validate_artifact_list(&new.artifact_paths)?;

        self.with_exclusive_lock(|items, index| {
            let id = match explicit_id {
                Some(custom) => {
                    if items.iter().any(|it| it.id == custom) {
                        bail!("todo `{custom}` already exists");
                    }
                    if let Some(seq) = parse_td_seq(&custom) {
                        index.next_seq = index.next_seq.max(seq.saturating_add(1));
                    }
                    custom
                }
                None => {
                    let mut seq = index.next_seq.max(1);
                    loop {
                        let candidate = format!("TD-{seq:03}");
                        if !items.iter().any(|it| it.id == candidate) {
                            index.next_seq = seq.saturating_add(1);
                            break candidate;
                        }
                        seq = seq.saturating_add(1);
                    }
                }
            };

            let now = rfc3339(now_ms());
            let next_order = items.iter().filter(|it| it.column == new.column).count() as u32;
            let completed_at = (new.column == TodoColumn::Done).then(|| now.clone());

            let item = TodoItem {
                id,
                column: new.column,
                priority: new.priority,
                title,
                description,
                source,
                tags,
                steps,
                agent,
                session_slot,
                artifact_paths,
                created_at: now.clone(),
                updated_at: now,
                completed_at,
                order: next_order,
            };

            self.write_item_unlocked(&item)?;
            items.push(item.clone());
            self.normalize_and_persist_index(items, index)?;
            Ok(item)
        })
    }

    /// Apply a partial [`TodoPatch`] to an existing todo under the exclusive lock.
    pub fn update(&self, id: &str, patch: TodoPatch) -> Result<TodoItem> {
        self.apply_edit(id, patch, &[], None)
    }

    /// Atomically apply a [`TodoPatch`], optional artifact additions, and an optional
    /// step toggle inside one `flock` transaction (fail-closed: zero partial writes on error).
    pub fn apply_edit(
        &self,
        id: &str,
        patch: TodoPatch,
        add_artifacts: &[String],
        toggle_step_idx: Option<usize>,
    ) -> Result<TodoItem> {
        let valid_id = validate_todo_id(id)?.to_string();
        let new_title = match patch.title.as_deref() {
            Some(t) => Some(validate_title(t)?),
            None => None,
        };
        let new_desc = match patch.description.as_deref() {
            Some(d) => Some(validate_description(d)?),
            None => None,
        };
        let new_source = match patch.source.as_deref() {
            Some(s) => Some(validate_source(Some(s))?),
            None => None,
        };
        let new_tags = match patch.tags.as_deref() {
            Some(t) => Some(validate_tags(t)?),
            None => None,
        };
        let new_steps = match patch.steps.as_deref() {
            Some(s) => Some(validate_steps(s)?),
            None => None,
        };
        let new_agent = match patch.agent {
            Some(Some(raw)) => Some(Some(validate_agent(&raw)?)),
            Some(None) => Some(None),
            None => None,
        };
        let new_slot = match patch.session_slot {
            Some(Some(raw)) => Some(Some(validate_session_slot(&raw)?)),
            Some(None) => Some(None),
            None => None,
        };
        let replaced_artifacts = match patch.artifact_paths.as_deref() {
            Some(a) => Some(validate_artifact_list(a)?),
            None => None,
        };
        let validated_add_artifacts = validate_artifact_list(add_artifacts)?;

        self.with_exclusive_lock(|items, index| {
            let Some(pos) = items.iter().position(|it| it.id == valid_id) else {
                bail!("todo `{valid_id}` not found");
            };

            let mut updated = items[pos].clone();
            let old_col = updated.column;

            if let Some(title) = new_title {
                updated.title = title;
            }
            if let Some(desc) = new_desc {
                updated.description = desc;
            }
            if let Some(prio) = patch.priority {
                updated.priority = prio;
            }
            if let Some(src) = new_source {
                updated.source = src;
            }
            if let Some(tags) = new_tags {
                updated.tags = tags;
            }
            if let Some(steps) = new_steps {
                updated.steps = steps;
            }
            if let Some(agent) = new_agent {
                updated.agent = agent;
            }
            if let Some(slot) = new_slot {
                updated.session_slot = slot;
            }
            if let Some(arts) = replaced_artifacts {
                updated.artifact_paths = arts;
            }
            for art in &validated_add_artifacts {
                if !updated.artifact_paths.contains(art) {
                    if updated.artifact_paths.len() >= MAX_TODO_ARTIFACTS {
                        bail!("todo cannot link more than {MAX_TODO_ARTIFACTS} artifacts");
                    }
                    updated.artifact_paths.push(art.clone());
                }
            }
            if let Some(idx) = toggle_step_idx {
                let Some(step) = updated.steps.get_mut(idx) else {
                    bail!(
                        "step index {idx} out of range for todo `{valid_id}` (has {} step(s))",
                        updated.steps.len()
                    );
                };
                step.done = !step.done;
            }

            let now = rfc3339(now_ms());
            let target_col = patch.column.unwrap_or(old_col);
            let col_changed = target_col != old_col;
            if col_changed {
                updated.column = target_col;
                if target_col == TodoColumn::Done {
                    if updated.completed_at.is_none() {
                        updated.completed_at = Some(now.clone());
                    }
                } else {
                    updated.completed_at = None;
                }
            }
            updated.updated_at = now;

            items[pos] = updated;
            let final_item = if col_changed || patch.order.is_some() {
                self.reorder_item_in_column(items, &valid_id, target_col, patch.order)?;
                let item = items
                    .iter()
                    .find(|it| it.id == valid_id)
                    .cloned()
                    .expect("reordered item still exists");
                self.write_item_unlocked(&item)?;
                item
            } else {
                let item = items[pos].clone();
                self.write_item_unlocked(&item)?;
                item
            };

            self.normalize_and_persist_index(items, index)?;
            Ok(final_item)
        })
    }

    /// Move a todo to `col` (and optional 0-based `order`), preserving every existing field
    /// (`steps`, `artifact_paths`, `tags`, `description`, `agent`, `session_slot`, `source`).
    pub fn move_column(&self, id: &str, col: TodoColumn, order: Option<u32>) -> Result<TodoItem> {
        let valid_id = validate_todo_id(id)?.to_string();
        self.with_exclusive_lock(|items, index| {
            let Some(pos) = items.iter().position(|it| it.id == valid_id) else {
                bail!("todo `{valid_id}` not found");
            };

            let now = rfc3339(now_ms());
            let target_item = &mut items[pos];
            target_item.column = col;
            if col == TodoColumn::Done {
                if target_item.completed_at.is_none() {
                    target_item.completed_at = Some(now.clone());
                }
            } else {
                target_item.completed_at = None;
            }
            target_item.updated_at = now;

            self.reorder_item_in_column(items, &valid_id, col, order)?;
            let moved = items
                .iter()
                .find(|it| it.id == valid_id)
                .cloned()
                .expect("moved item still exists");
            self.write_item_unlocked(&moved)?;
            self.normalize_and_persist_index(items, index)?;
            Ok(moved)
        })
    }

    /// Toggle the `done` flag of step `step_idx` (0-based) on `id`.
    pub fn toggle_step(&self, id: &str, step_idx: usize) -> Result<TodoItem> {
        self.apply_edit(id, TodoPatch::default(), &[], Some(step_idx))
    }

    /// Delete a todo by ID. Returns `Ok(true)` if removed, `Ok(false)` if not found.
    pub fn delete(&self, id: &str) -> Result<bool> {
        let valid_id = validate_todo_id(id)?.to_string();
        if !self.check_existing_dirs_safe()? {
            return Ok(false);
        }
        self.with_exclusive_lock(|items, index| {
            let rel = item_rel_path(&valid_id);
            let abs = self.moss_home.join(&rel);
            let mut removed_file = false;
            match std::fs::symlink_metadata(&abs) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    bail!("refusing to delete symbolic link at {}", abs.display());
                }
                Ok(meta) if !meta.file_type().is_file() => {
                    bail!("refusing to delete non-regular file at {}", abs.display());
                }
                Ok(_) => {
                    std::fs::remove_file(&abs)
                        .with_context(|| format!("remove {}", abs.display()))?;
                    removed_file = true;
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    if !items.iter().any(|it| it.id == valid_id) {
                        return Ok(false);
                    }
                }
                Err(e) => return Err(e).with_context(|| format!("inspect {}", abs.display())),
            }

            let before = items.len();
            items.retain(|it| it.id != valid_id);
            self.normalize_and_persist_index(items, index)?;
            Ok(removed_file || items.len() < before)
        })
    }

    /// Link an active clone/orchestrator session slot (and optional agent backend) to a todo.
    pub fn link_session_slot(&self, id: &str, agent: Option<&str>, slot: &str) -> Result<TodoItem> {
        let valid_slot = validate_session_slot(slot)?;
        let valid_agent = match agent {
            Some(raw) => Some(Some(validate_agent(raw)?)),
            None => None,
        };
        self.update(
            id,
            TodoPatch {
                agent: valid_agent,
                session_slot: Some(Some(valid_slot)),
                ..TodoPatch::default()
            },
        )
    }

    /// Append a validated relative `outbox/` artifact path to a todo (deduplicated).
    pub fn link_artifact(&self, id: &str, rel_path: &str) -> Result<TodoItem> {
        let valid = validate_artifact_path(rel_path)?;
        self.apply_edit(id, TodoPatch::default(), &[valid], None)
    }

    /// Link an optional delivered artifact and move an in-progress todo into `Review`
    /// (preserving `Done` if already completed).
    pub fn mark_review_on_delivery(&self, id: &str, rel_path: Option<&str>) -> Result<TodoItem> {
        let valid_id = validate_todo_id(id)?.to_string();
        let art = match rel_path {
            Some(p) => Some(validate_artifact_path(p)?),
            None => None,
        };
        self.with_exclusive_lock(|items, index| {
            let Some(pos) = items.iter().position(|it| it.id == valid_id) else {
                bail!("todo `{valid_id}` not found");
            };
            let now = rfc3339(now_ms());
            let mut moved_to_review = false;
            {
                let item = &mut items[pos];
                if let Some(ref rel) = art {
                    if !item.artifact_paths.contains(rel) {
                        if item.artifact_paths.len() >= MAX_TODO_ARTIFACTS {
                            bail!("todo cannot link more than {MAX_TODO_ARTIFACTS} artifacts");
                        }
                        item.artifact_paths.push(rel.clone());
                    }
                }
                if item.column != TodoColumn::Done && item.column != TodoColumn::Review {
                    item.column = TodoColumn::Review;
                    moved_to_review = true;
                }
                item.updated_at = now;
            }
            if moved_to_review {
                self.reorder_item_in_column(items, &valid_id, TodoColumn::Review, None)?;
            }
            let updated = items
                .iter()
                .find(|it| it.id == valid_id)
                .cloned()
                .expect("item still exists");
            self.write_item_unlocked(&updated)?;
            self.normalize_and_persist_index(items, index)?;
            Ok(updated)
        })
    }

    // ---- Internal Helpers ----

    /// Check that `<moss_home>`, `<moss_home>/todos`, and `<moss_home>/todos/items` are
    /// never symlinks. Returns `Ok(false)` when `todos/` does not exist yet.
    fn check_existing_dirs_safe(&self) -> Result<bool> {
        check_not_symlink(&self.moss_home)?;
        let todos = self.todos_dir();
        match std::fs::symlink_metadata(&todos) {
            Ok(m) if m.file_type().is_symlink() => {
                bail!("refusing to follow symbolic link at {}", todos.display());
            }
            Ok(m) if !m.file_type().is_dir() => {
                bail!("{} exists and is not a directory", todos.display());
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e.into()),
        }
        let items_dir = self.moss_home.join(ITEMS_DIR_REL);
        match std::fs::symlink_metadata(&items_dir) {
            Ok(m) if m.file_type().is_symlink() => {
                bail!(
                    "refusing to follow symbolic link at {}",
                    items_dir.display()
                );
            }
            Ok(m) if !m.file_type().is_dir() => {
                bail!("{} exists and is not a directory", items_dir.display());
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        check_not_symlink(&self.moss_home.join(INDEX_REL))?;
        Ok(true)
    }

    fn with_exclusive_lock<F, R>(&self, f: F) -> Result<R>
    where
        F: FnOnce(&mut Vec<TodoItem>, &mut TodoIndex) -> Result<R>,
    {
        let _items_dir = ensure_real_dir_inside(&self.moss_home, Path::new(ITEMS_DIR_REL))?;
        let todos_dir = self.todos_dir();
        let _lock = acquire_lock(&todos_dir, true)?;
        let mut index = self.read_index_unlocked()?;
        let mut items = self.load_all_items_unlocked()?;
        // Ensure `next_seq` never collides with existing `TD-NNN` items even if `index.json` was missing.
        for item in &items {
            if let Some(seq) = parse_td_seq(&item.id) {
                index.next_seq = index.next_seq.max(seq.saturating_add(1));
            }
        }
        f(&mut items, &mut index)
    }

    fn read_index_unlocked(&self) -> Result<TodoIndex> {
        let Some(raw) = read_file_no_follow(&self.moss_home, Path::new(INDEX_REL))? else {
            return Ok(TodoIndex::default());
        };
        if raw.trim().is_empty() {
            return Ok(TodoIndex::default());
        }
        let parsed: TodoIndex = serde_json::from_str(&raw)
            .with_context(|| format!("parse {}", self.moss_home.join(INDEX_REL).display()))?;
        Ok(parsed)
    }

    fn read_item_unlocked(&self, valid_id: &str) -> Result<Option<TodoItem>> {
        let rel = item_rel_path(valid_id);
        let Some(raw) = read_file_no_follow(&self.moss_home, &rel)? else {
            return Ok(None);
        };
        let item: TodoItem = serde_json::from_str(&raw)
            .with_context(|| format!("parse {}", self.moss_home.join(&rel).display()))?;
        if item.id != valid_id {
            bail!(
                "todo file `{}` id mismatch (found `{}`)",
                rel.display(),
                item.id
            );
        }
        Ok(Some(item))
    }

    fn load_all_items_unlocked(&self) -> Result<Vec<TodoItem>> {
        let items_dir = self.moss_home.join(ITEMS_DIR_REL);
        match std::fs::symlink_metadata(&items_dir) {
            Ok(m) if m.file_type().is_symlink() => {
                bail!(
                    "refusing to follow symbolic link at {}",
                    items_dir.display()
                );
            }
            Ok(m) if !m.file_type().is_dir() => {
                bail!("{} is not a directory", items_dir.display());
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        }

        let mut items = Vec::new();
        for entry in std::fs::read_dir(&items_dir)
            .with_context(|| format!("read {}", items_dir.display()))?
        {
            let entry = entry?;
            let fname = entry.file_name();
            let Some(name) = fname.to_str() else {
                continue;
            };
            if name.starts_with('.') || !name.ends_with(".json") {
                continue;
            }
            let stem = &name[..name.len() - 5];
            if validate_todo_id(stem).is_err() {
                continue;
            }
            let path = entry.path();
            let meta = std::fs::symlink_metadata(&path)
                .with_context(|| format!("inspect {}", path.display()))?;
            if meta.file_type().is_symlink() {
                bail!("refusing to follow symbolic link at {}", path.display());
            }
            if !meta.file_type().is_file() {
                continue;
            }
            if let Some(item) = self.read_item_unlocked(stem)? {
                items.push(item);
            }
        }
        sort_items(&mut items);
        Ok(items)
    }

    fn write_item_unlocked(&self, item: &TodoItem) -> Result<()> {
        let valid_id = validate_todo_id(&item.id)?;
        let mut text = serde_json::to_string_pretty(item).context("serialize todo item JSON")?;
        text.push('\n');
        write_file_atomic_no_follow(&self.moss_home, &item_rel_path(valid_id), &text)?;
        Ok(())
    }

    /// Re-order `target_id` inside `target_col` at `desired_order` (clamped, or appended if `None`),
    /// then re-number `order` contiguously (`0..N`) across every column and persist any item whose
    /// `order` changed.
    fn reorder_item_in_column(
        &self,
        items: &mut [TodoItem],
        target_id: &str,
        target_col: TodoColumn,
        desired_order: Option<u32>,
    ) -> Result<()> {
        let mut col_ids: Vec<(String, u32, String)> = items
            .iter()
            .filter(|it| it.column == target_col && it.id != target_id)
            .map(|it| (it.id.clone(), it.order, it.created_at.clone()))
            .collect();
        col_ids.sort_by(|a, b| {
            a.1.cmp(&b.1)
                .then_with(|| a.2.cmp(&b.2))
                .then_with(|| a.0.cmp(&b.0))
        });

        let insert_idx = match desired_order {
            Some(idx) => (idx as usize).min(col_ids.len()),
            None => col_ids.len(),
        };
        col_ids.insert(
            insert_idx,
            (target_id.to_string(), insert_idx as u32, String::new()),
        );

        for (new_order, (id, _, _)) in col_ids.iter().enumerate() {
            if let Some(it) = items.iter_mut().find(|x| x.id == *id) {
                let desired = new_order as u32;
                if it.order != desired {
                    it.order = desired;
                    if it.id != target_id {
                        self.write_item_unlocked(it)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn normalize_and_persist_index(
        &self,
        items: &mut [TodoItem],
        index: &mut TodoIndex,
    ) -> Result<()> {
        // Normalize contiguous `0..N` orders within each column so deletes/moves never leave gaps.
        for col in TodoColumn::ALL {
            let mut col_indices: Vec<usize> = items
                .iter()
                .enumerate()
                .filter(|(_, it)| it.column == col)
                .map(|(i, _)| i)
                .collect();
            col_indices.sort_by(|&a, &b| {
                items[a]
                    .order
                    .cmp(&items[b].order)
                    .then_with(|| items[a].created_at.cmp(&items[b].created_at))
                    .then_with(|| items[a].id.cmp(&items[b].id))
            });
            for (new_order, idx) in col_indices.into_iter().enumerate() {
                let desired = new_order as u32;
                if items[idx].order != desired {
                    items[idx].order = desired;
                    self.write_item_unlocked(&items[idx])?;
                }
            }
        }

        sort_items(items);
        index.schema = TODOS_SCHEMA;
        index.items = items
            .iter()
            .map(|it| TodoIndexEntry {
                id: it.id.clone(),
                column: it.column,
                priority: it.priority,
                order: it.order,
                title: it.title.clone(),
                updated_at: it.updated_at.clone(),
            })
            .collect();

        let mut text = serde_json::to_string_pretty(index).context("serialize todos index JSON")?;
        text.push('\n');
        write_file_atomic_no_follow(&self.moss_home, Path::new(INDEX_REL), &text)?;
        Ok(())
    }
}

fn sort_items(items: &mut [TodoItem]) {
    items.sort_by(|a, b| {
        a.column
            .rank()
            .cmp(&b.column.rank())
            .then_with(|| a.order.cmp(&b.order))
            .then_with(|| a.created_at.cmp(&b.created_at))
            .then_with(|| a.id.cmp(&b.id))
    });
}

// ---------------------------------------------------------------- Tests

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{symlink, PermissionsExt};
    use std::sync::Arc;

    use super::*;

    fn temp_store() -> (tempfile::TempDir, TodoStore) {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("state/moss");
        std::fs::create_dir_all(&home).unwrap();
        (dir, TodoStore::new(home))
    }

    #[test]
    fn crud_move_and_invalid_inputs_fail_closed() {
        let (_dir, store) = temp_store();

        // Empty store starts clean without mutating disk on read.
        assert!(store.list(None).unwrap().is_empty());
        assert_eq!(store.counts().unwrap(), TodoCounts::default());
        assert!(!store.todos_dir().exists());

        // Create two items (auto-ID + explicit ID) with steps, tags, and artifact.
        let first = store
            .create(NewTodo {
                title: "Fix gateway retry backoff".into(),
                description: "Add exponential jitter for 502 responses".into(),
                priority: TodoPriority::P0,
                column: TodoColumn::Backlog,
                source: Some("Owner DM".into()),
                tags: vec!["security".into(), "gateway".into(), "Security".into()],
                steps: vec![
                    TodoStep {
                        text: "Reproduce timeout flake".into(),
                        done: false,
                    },
                    TodoStep {
                        text: "Add bounded jitter".into(),
                        done: false,
                    },
                ],
                agent: Some("agy".into()),
                session_slot: Some("api-gateway".into()),
                artifact_paths: vec!["20261207/report.html".into()],
                ..NewTodo::default()
            })
            .unwrap();
        assert_eq!(first.id, "TD-001");
        assert_eq!(first.column, TodoColumn::Backlog);
        assert_eq!(first.priority, TodoPriority::P0);
        assert_eq!(first.tags, vec!["security", "gateway"]);
        assert_eq!(first.steps.len(), 2);
        assert_eq!(first.artifact_paths, vec!["20261207/report.html"]);
        assert_eq!(first.completed_at, None);

        // Verify strict 0600/0700 permissions on disk.
        let todos_mode = std::fs::metadata(store.todos_dir())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(todos_mode, 0o700);
        let item_mode = std::fs::metadata(store.todos_dir().join("items/TD-001.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(item_mode, 0o600);
        let index_mode = std::fs::metadata(store.todos_dir().join("index.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(index_mode, 0o600);

        let second = store
            .create(NewTodo {
                id: Some("TD-105".into()),
                title: "Audit release checklist".into(),
                priority: TodoPriority::P1,
                column: TodoColumn::Doing,
                ..NewTodo::default()
            })
            .unwrap();
        assert_eq!(second.id, "TD-105");
        assert_eq!(second.source, "Owner CLI");

        // Next auto-generated ID advances past explicit TD-105 -> TD-106.
        let third = store
            .create(NewTodo {
                title: "Polish weekly digest".into(),
                priority: TodoPriority::P2,
                column: TodoColumn::Backlog,
                ..NewTodo::default()
            })
            .unwrap();
        assert_eq!(third.id, "TD-106");

        // Toggle step 0 and link extra artifact + session slot.
        let toggled = store.toggle_step("TD-001", 0).unwrap();
        assert!(toggled.steps[0].done);
        assert!(!toggled.steps[1].done);

        let linked = store
            .link_session_slot("TD-105", Some("claude"), "release-slot")
            .unwrap();
        assert_eq!(linked.agent.as_deref(), Some("claude"));
        assert_eq!(linked.session_slot.as_deref(), Some("release-slot"));

        let with_art = store.link_artifact("TD-001", "20261207/bench.md").unwrap();
        assert_eq!(
            with_art.artifact_paths,
            vec!["20261207/report.html", "20261207/bench.md"]
        );

        // Move TD-001 across Backlog -> Doing (order 0) -> Review -> Done:
        // steps, artifact links, tags, agent, and session_slot MUST survive every transition!
        let in_doing = store
            .move_column("TD-001", TodoColumn::Doing, Some(0))
            .unwrap();
        assert_eq!(in_doing.column, TodoColumn::Doing);
        assert_eq!(in_doing.order, 0);
        assert_eq!(in_doing.steps.len(), 2);
        assert!(in_doing.steps[0].done);
        assert_eq!(
            in_doing.artifact_paths,
            vec!["20261207/report.html", "20261207/bench.md"]
        );
        assert_eq!(in_doing.agent.as_deref(), Some("agy"));
        assert_eq!(in_doing.session_slot.as_deref(), Some("api-gateway"));
        // TD-105 shifted down to order 1 in Doing.
        assert_eq!(store.get("TD-105").unwrap().unwrap().order, 1);

        let in_review = store
            .mark_review_on_delivery("TD-001", Some("20261207/final.html"))
            .unwrap();
        assert_eq!(in_review.column, TodoColumn::Review);
        assert_eq!(in_review.artifact_paths.len(), 3);
        assert_eq!(in_review.completed_at, None);

        let in_done = store.move_column("TD-001", TodoColumn::Done, None).unwrap();
        assert_eq!(in_done.column, TodoColumn::Done);
        assert!(in_done.completed_at.is_some());
        assert_eq!(in_done.steps.len(), 2);
        assert!(in_done.steps[0].done);
        assert_eq!(in_done.artifact_paths.len(), 3);

        // Moving out of Done clears completed_at.
        let reopened = store
            .move_column("TD-001", TodoColumn::Review, None)
            .unwrap();
        assert_eq!(reopened.column, TodoColumn::Review);
        assert_eq!(reopened.completed_at, None);

        // Reopen store from scratch and verify full persistence & counts.
        let reopened_store = TodoStore::new(store.moss_home().to_path_buf());
        let counts = reopened_store.counts().unwrap();
        assert_eq!(
            counts,
            TodoCounts {
                backlog: 1,
                doing: 1,
                review: 1,
                done: 0,
                total: 3,
            }
        );
        assert_eq!(
            reopened_store.list(Some(TodoColumn::Review)).unwrap().len(),
            1
        );
        let reloaded = reopened_store.get("TD-001").unwrap().unwrap();
        assert_eq!(reloaded.steps, reopened.steps);
        assert_eq!(reloaded.artifact_paths, reopened.artifact_paths);

        // Partial update preserves untouched fields & clears nullable fields when Some(None).
        let patched = reopened_store
            .update(
                "TD-105",
                TodoPatch {
                    title: Some("Audit release checklist v2".into()),
                    priority: Some(TodoPriority::P0),
                    agent: Some(None),
                    ..TodoPatch::default()
                },
            )
            .unwrap();
        assert_eq!(patched.title, "Audit release checklist v2");
        assert_eq!(patched.priority, TodoPriority::P0);
        assert_eq!(patched.agent, None);
        assert_eq!(patched.session_slot.as_deref(), Some("release-slot"));

        // Delete item and verify counts update.
        assert!(reopened_store.delete("TD-106").unwrap());
        assert!(!reopened_store.delete("TD-106").unwrap());
        assert_eq!(reopened_store.counts().unwrap().total, 2);

        // Invalid columns, priorities, IDs, empty/overlong titles, bad agents, bad artifact paths,
        // duplicate IDs, and out-of-bounds step indices MUST fail closed!
        for bad_col in ["", "todo", "archived", "in-progress", "BACKLOG "] {
            if bad_col.trim().eq_ignore_ascii_case("backlog") {
                continue;
            }
            assert!(TodoColumn::parse(bad_col).is_err(), "column `{bad_col}`");
        }
        for bad_prio in ["", "P3", "high", "urgent", "0"] {
            assert!(TodoPriority::parse(bad_prio).is_err(), "prio `{bad_prio}`");
        }
        assert!(reopened_store
            .create(NewTodo {
                id: Some("TD-001".into()),
                title: "Duplicate".into(),
                ..NewTodo::default()
            })
            .is_err());
        assert!(reopened_store
            .create(NewTodo {
                title: "   ".into(),
                ..NewTodo::default()
            })
            .is_err());
        assert!(reopened_store
            .create(NewTodo {
                title: "x".repeat(MAX_TODO_TITLE_CHARS + 1),
                ..NewTodo::default()
            })
            .is_err());
        assert!(reopened_store
            .create(NewTodo {
                title: "Bad agent".into(),
                agent: Some("gpt".into()),
                ..NewTodo::default()
            })
            .is_err());
        for bad_art in [
            "/etc/passwd",
            "../secret.md",
            "20261207/../../escape.html",
            "~/private.md",
            "dir\\file.md",
            "./dot.md",
            "",
        ] {
            assert!(
                reopened_store.link_artifact("TD-001", bad_art).is_err(),
                "artifact path `{bad_art}` must be rejected"
            );
        }
        assert!(reopened_store.toggle_step("TD-001", 99).is_err());
        assert!(reopened_store
            .move_column("TD-999", TodoColumn::Done, None)
            .is_err());

        // Verify JSON contract serialization shape (lowercase column, uppercase P0/P1/P2).
        let json_val = serde_json::to_value(&reloaded).unwrap();
        assert_eq!(json_val["id"], "TD-001");
        assert_eq!(json_val["column"], "review");
        assert_eq!(json_val["priority"], "P0");
        assert!(json_val["completed_at"].is_null());
    }

    #[test]
    fn move_column_rejects_symlink_and_traversal() {
        let (dir, store) = temp_store();
        let created = store
            .create(NewTodo {
                title: "Legitimate item".into(),
                column: TodoColumn::Backlog,
                ..NewTodo::default()
            })
            .unwrap();
        assert_eq!(created.id, "TD-001");

        // 1. Traversal & malformed IDs fail closed everywhere.
        let bad_ids = [
            "../escape",
            "../../etc/passwd",
            "foo/bar",
            "foo\\bar",
            ".hidden",
            "..",
            "-leading-dash",
            "has space",
            "",
            &"a".repeat(MAX_TODO_ID_LEN + 1),
        ];
        for bad in bad_ids {
            assert!(
                store.move_column(bad, TodoColumn::Doing, None).is_err(),
                "move_column must reject `{bad}`"
            );
            assert!(store.get(bad).is_err(), "get must reject `{bad}`");
            assert!(store.delete(bad).is_err(), "delete must reject `{bad}`");
        }

        // 2. Symlink at items/<id>.json is refused and victim file stays untouched.
        let victim = dir.path().join("victim.json");
        std::fs::write(&victim, "{\"keep\":true}\n").unwrap();
        let item_path = store.todos_dir().join("items/TD-001.json");
        std::fs::remove_file(&item_path).unwrap();
        symlink(&victim, &item_path).unwrap();

        assert!(
            store
                .move_column("TD-001", TodoColumn::Doing, None)
                .is_err(),
            "move_column must fail closed when item file is a symlink"
        );
        assert!(
            store.get("TD-001").is_err(),
            "get must fail closed when item file is a symlink"
        );
        assert!(
            store.delete("TD-001").is_err(),
            "delete must fail closed when item file is a symlink"
        );
        assert_eq!(
            std::fs::read_to_string(&victim).unwrap(),
            "{\"keep\":true}\n"
        );

        // Restore real item file, then swap index.json for a symlink.
        std::fs::remove_file(&item_path).unwrap();
        let index_path = store.todos_dir().join("index.json");
        std::fs::remove_file(&index_path).unwrap();
        symlink(&victim, &index_path).unwrap();
        assert!(
            store
                .move_column("TD-001", TodoColumn::Doing, None)
                .is_err(),
            "move_column must fail closed when index.json is a symlink"
        );
        assert_eq!(
            std::fs::read_to_string(&victim).unwrap(),
            "{\"keep\":true}\n"
        );

        // 3. Symlink at <home>/todos itself is refused.
        let outside_dir = dir.path().join("outside-todos");
        std::fs::create_dir_all(&outside_dir).unwrap();
        let home2 = dir.path().join("state2/moss");
        std::fs::create_dir_all(&home2).unwrap();
        symlink(&outside_dir, home2.join("todos")).unwrap();
        let store2 = TodoStore::new(home2);
        assert!(store2.list(None).is_err());
        assert!(store2
            .create(NewTodo {
                title: "Should fail".into(),
                ..NewTodo::default()
            })
            .is_err());
        assert!(store2
            .move_column("TD-001", TodoColumn::Done, None)
            .is_err());
        assert!(std::fs::read_dir(&outside_dir).unwrap().next().is_none());

        // 4. Symlink at <home>/todos/.lock is refused.
        let home3 = dir.path().join("state3/moss");
        std::fs::create_dir_all(home3.join("todos/items")).unwrap();
        symlink(&victim, home3.join("todos/.lock")).unwrap();
        let store3 = TodoStore::new(home3);
        assert!(store3
            .create(NewTodo {
                title: "Blocked by symlink lock".into(),
                ..NewTodo::default()
            })
            .is_err());
        assert_eq!(
            std::fs::read_to_string(&victim).unwrap(),
            "{\"keep\":true}\n"
        );
    }

    #[test]
    fn flock_serializes_concurrent_creates_and_moves() {
        let (_dir, store) = temp_store();
        let store = Arc::new(store);
        let mut handles = Vec::new();
        for i in 0..8 {
            let s = Arc::clone(&store);
            handles.push(std::thread::spawn(move || {
                let created = s
                    .create(NewTodo {
                        title: format!("Concurrent task {i}"),
                        priority: TodoPriority::P1,
                        ..NewTodo::default()
                    })
                    .unwrap();
                s.move_column(&created.id, TodoColumn::Doing, Some(0))
                    .unwrap();
                created.id
            }));
        }
        let mut ids: Vec<String> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(
            ids.len(),
            8,
            "every concurrent create must receive a unique ID"
        );

        let listed = store.list(Some(TodoColumn::Doing)).unwrap();
        assert_eq!(listed.len(), 8);
        let orders: Vec<u32> = listed.iter().map(|it| it.order).collect();
        assert_eq!(orders, vec![0, 1, 2, 3, 4, 5, 6, 7]);
    }
}
