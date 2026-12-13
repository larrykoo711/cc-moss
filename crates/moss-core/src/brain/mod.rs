//! Moss's human-grade 4-pillar brain under `<state>/moss/`:
//!
//! 1. **Persona**: `IDENTITY.md`, `SOUL.md`, `USER.md`, `roles/<channel_id>.md`,
//!    and `decisions/YYYY-MM.md`.
//! 2. **Layered Memory + FTS5 (`brain.db`)**: `journal/YYYY-MM-DD.md`,
//!    `threads/<channel_id>/<root_ts>.md`, `memory/<topic>.md`, plus incremental
//!    SQLite FTS5 indexing with hard SQL-level `CallerScope` isolation.
//! 3. **Knowledge Base**: `knowledge/INDEX.md` and `knowledge/<slug>.md`.
//! 4. **Contacts**: `contacts/INDEX.md` and `contacts/<user_id>.md` with lossless
//!    upsert and `## Private Notes` owner-only redaction & split FTS5 indexing.

pub mod channels;
pub mod contacts;
pub mod index;
pub mod kb;
pub mod scope;
pub mod snapshot;
pub mod store;

use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{bail, Context, Result};

pub use channels::ChannelMeta;
pub use contacts::{ContactCard, ContactUpdate};
pub use index::{
    temporal_decay_factor, BrainIndex, BrainStatus, RecallHit, ReindexReport, DECAY_FLOOR,
    DECAY_HALF_LIFE_DAYS, EVERGREEN_DECAY_FLOOR, SCHEMA_VERSION,
};
pub use kb::KnowledgeArticle;
pub use scope::{CallerScope, DocScope, Frontmatter, Pillar};
pub use snapshot::{
    build_memory_flush_prompt, build_prompt_snapshot, is_no_reply, validate_curated_memory,
    CuratedKind, FrozenSnapshotCache, MemoryFlushPolicy, PromptSnapshot,
    DEFAULT_FLUSH_WATERMARK_BYTES, MEMORY_MD_MAX_CHARS, USER_MD_MAX_CHARS,
};

const MAX_ID_LEN: usize = 64;
/// Maximum bytes read from any single Brain markdown/text document (4 MiB).
pub(crate) const MAX_BRAIN_FILE_BYTES: usize = 4 * 1024 * 1024;
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// High-level facade for reading, writing, and indexing Moss's brain under `<home>`.
#[derive(Debug, Clone)]
pub struct Brain {
    home: PathBuf,
}

impl Brain {
    /// Open a handle to Moss's brain at `home` (`<state>/moss/`).
    /// Refuses a symlink at `home`.
    pub fn open(home: &Path) -> Result<Self> {
        check_not_symlink(home)?;
        Ok(Self {
            home: home.to_path_buf(),
        })
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Idempotently scaffold all 4 brain pillar directories, `knowledge/INDEX.md`,
    /// `contacts/INDEX.md`, and `<home>/brain.db`. Never overwrites existing user files.
    pub fn init(&self) -> Result<BrainStatus> {
        ensure_real_dir_inside(&self.home, Path::new(""))?;
        for dir in crate::moss::home::USER_DIRS {
            ensure_real_dir_inside(&self.home, Path::new(dir))?;
        }
        write_file_if_missing_no_follow(
            &self.home,
            Path::new("knowledge/INDEX.md"),
            kb::DEFAULT_INDEX_MD,
        )?;
        write_file_if_missing_no_follow(
            &self.home,
            Path::new("contacts/INDEX.md"),
            contacts::DEFAULT_INDEX_MD,
        )?;
        let mut idx = BrainIndex::open(&self.home)?;
        idx.reindex(&self.home)?;
        self.status()
    }

    /// Incrementally refresh `<home>/brain.db` from all Markdown documents in `home`.
    pub fn reindex(&self) -> Result<ReindexReport> {
        let mut idx = BrainIndex::open(&self.home)?;
        idx.reindex(&self.home)
    }

    /// Return brain document counts and `brain.db` health snapshot.
    pub fn status(&self) -> Result<BrainStatus> {
        index::compute_status(&self.home)
    }

    /// Search Moss's brain via FTS5 under strict `caller_scope` isolation.
    pub fn recall(
        &self,
        query: &str,
        caller_scope: &CallerScope,
        limit: usize,
    ) -> Result<Vec<RecallHit>> {
        let idx = BrainIndex::open(&self.home)?;
        idx.recall(query, caller_scope, limit)
    }

    /// Search Moss's brain via FTS5 evaluated at an explicit `now_ms` timestamp for
    /// deterministic 30-day temporal decay ranking under strict `caller_scope` isolation.
    pub fn recall_at(
        &self,
        query: &str,
        caller_scope: &CallerScope,
        limit: usize,
        now_ms: i64,
    ) -> Result<Vec<RecallHit>> {
        let idx = BrainIndex::open(&self.home)?;
        idx.recall_at(query, caller_scope, limit, now_ms)
    }

    /// Assemble a 3-tier Prompt Cache snapshot for `caller_scope`, omitting Tier 3
    /// (`MEMORY.md` / `USER.md`) for any non-Owner caller.
    pub fn build_prompt_snapshot(
        &self,
        caller_scope: &CallerScope,
        channel_meta: Option<&ChannelMeta>,
        channel_role: Option<&str>,
    ) -> Result<PromptSnapshot> {
        snapshot::build_prompt_snapshot(&self.home, caller_scope, channel_meta, channel_role)
    }

    /// Write bounded curated memory (`MEMORY.md` <= 2200 chars, `USER.md` <= 1375 chars)
    /// atomically with `O_NOFOLLOW` symlink rejection and explicit backpressure on overflow.
    pub fn write_curated_memory(&self, kind: CuratedKind, body: &str) -> Result<PathBuf> {
        snapshot::validate_curated_memory(kind, body)?;
        let path = write_file_atomic_no_follow(&self.home, Path::new(kind.filename()), body)?;
        let _ = self.reindex();
        Ok(path)
    }

    /// Search an existing `<home>/brain.db` strictly read-only without scanning or
    /// reindexing markdown files from `home`. Returns an empty list if `brain.db`
    /// has not been materialized yet (still refusing symlinks).
    pub fn recall_readonly(
        &self,
        query: &str,
        caller_scope: &CallerScope,
        limit: usize,
    ) -> Result<Vec<RecallHit>> {
        check_not_symlink(&self.home)?;
        let path = index::db_path(&self.home);
        check_not_symlink(&path)?;
        match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
            Ok(m) if !m.file_type().is_file() => {
                bail!("{} is not a regular file", path.display());
            }
            Ok(_) => {}
        }
        let idx = BrainIndex::open_readonly(&self.home)?;
        idx.recall(query, caller_scope, limit)
    }

    /// Export a physically isolated, scope-filtered `brain.db` snapshot from this
    /// brain into `target_home` containing ONLY rows permitted by `scope`.
    pub fn export_scoped_db(&self, target_home: &Path, scope: &CallerScope) -> Result<usize> {
        BrainIndex::export_scoped_db(&self.home, target_home, scope)
    }

    // ---- Pillar 1: Persona ----

    pub fn set_channel_role(&self, channel_id: &str, content: &str) -> Result<PathBuf> {
        let path = store::set_channel_role(&self.home, channel_id, content)?;
        let _ = self.reindex();
        Ok(path)
    }

    pub fn get_channel_role(
        &self,
        channel_id: &str,
        caller_scope: &CallerScope,
    ) -> Result<Option<String>> {
        store::get_channel_role(&self.home, channel_id, caller_scope)
    }

    pub fn append_decision(&self, month: Option<&str>, entry: &str) -> Result<PathBuf> {
        let path = store::append_decision(&self.home, month, entry)?;
        let _ = self.reindex();
        Ok(path)
    }

    // ---- Pillar 2: Layered Memory ----

    pub fn append_journal(&self, date: Option<&str>, entry: &str) -> Result<PathBuf> {
        let path = store::append_journal(&self.home, date, entry)?;
        let _ = self.reindex();
        Ok(path)
    }

    pub fn append_thread(
        &self,
        channel_id: &str,
        root_ts: &str,
        author: Option<&str>,
        entry: &str,
    ) -> Result<PathBuf> {
        let path = store::append_thread(&self.home, channel_id, root_ts, author, entry)?;
        let _ = self.reindex();
        Ok(path)
    }

    pub fn write_memory(
        &self,
        topic: &str,
        scope: DocScope,
        title: Option<&str>,
        tags: &[String],
        body: &str,
    ) -> Result<PathBuf> {
        let path = store::write_memory(&self.home, topic, scope, title, tags, body)?;
        let _ = self.reindex();
        Ok(path)
    }

    // ---- Pillar 3: Knowledge Base ----

    pub fn add_article(
        &self,
        slug: &str,
        title: &str,
        scope: DocScope,
        tags: &[String],
        source: Option<&str>,
        body: &str,
    ) -> Result<KnowledgeArticle> {
        let article = kb::add_article(&self.home, slug, title, scope, tags, source, body)?;
        let _ = self.reindex();
        Ok(article)
    }

    pub fn get_article(
        &self,
        slug: &str,
        caller_scope: &CallerScope,
    ) -> Result<Option<KnowledgeArticle>> {
        kb::get_article(&self.home, slug, caller_scope)
    }

    pub fn list_articles(&self, caller_scope: &CallerScope) -> Result<Vec<KnowledgeArticle>> {
        kb::list_articles(&self.home, caller_scope)
    }

    // ---- Pillar 4: Contacts ----

    pub fn upsert_contact(&self, update: &ContactUpdate) -> Result<ContactCard> {
        let card = contacts::upsert_contact(&self.home, update)?;
        let _ = self.reindex();
        Ok(card)
    }

    pub fn get_contact(
        &self,
        user_id: &str,
        caller_scope: &CallerScope,
    ) -> Result<Option<ContactCard>> {
        contacts::get_contact(&self.home, user_id, caller_scope)
    }

    pub fn list_contacts(&self, caller_scope: &CallerScope) -> Result<Vec<ContactCard>> {
        contacts::list_contacts(&self.home, caller_scope)
    }

    // ---- Channel Metadata Cache ----

    pub fn upsert_channel_meta(&self, meta: &ChannelMeta) -> Result<PathBuf> {
        let path = channels::upsert_channel_meta(&self.home, meta)?;
        let _ = self.reindex();
        Ok(path)
    }

    pub fn get_channel_meta(
        &self,
        channel_id: &str,
        caller_scope: &CallerScope,
    ) -> Result<Option<ChannelMeta>> {
        channels::get_channel_meta(&self.home, channel_id, caller_scope)
    }
}

// ---------------------------------------------------------------- Strict ID Validators

fn validate_basic_token<'a>(kind: &str, raw: &'a str) -> Result<&'a str> {
    if raw.is_empty() || raw.len() > MAX_ID_LEN {
        bail!("invalid {kind}: must be 1..={MAX_ID_LEN} ASCII characters");
    }
    if raw.contains("..")
        || raw.contains('/')
        || raw.contains('\\')
        || raw.starts_with('.')
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        bail!("invalid {kind} `{raw}`: path traversal or control characters rejected");
    }
    let mut chars = raw.chars();
    let Some(first) = chars.next() else {
        bail!("invalid {kind}: empty");
    };
    if !first.is_ascii_alphanumeric() {
        bail!("invalid {kind} `{raw}`: must start with an ASCII letter or digit");
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        bail!("invalid {kind} `{raw}`: only ASCII letters, digits, `-`, and `_` allowed");
    }
    Ok(raw)
}

pub fn validate_slug(raw: &str) -> Result<&str> {
    validate_basic_token("slug", raw)
}

pub fn validate_topic(raw: &str) -> Result<&str> {
    validate_basic_token("topic", raw)
}

pub fn validate_channel_id(raw: &str) -> Result<&str> {
    validate_basic_token("channel_id", raw)
}

pub fn validate_user_id(raw: &str) -> Result<&str> {
    validate_basic_token("user_id", raw)
}

pub fn validate_root_ts(raw: &str) -> Result<&str> {
    if raw.is_empty() || raw.len() > MAX_ID_LEN {
        bail!("invalid root_ts: must be 1..={MAX_ID_LEN} ASCII characters");
    }
    if raw.contains("..")
        || raw.contains('/')
        || raw.contains('\\')
        || raw.starts_with('.')
        || raw.ends_with('.')
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        bail!("invalid root_ts `{raw}`: path traversal or control characters rejected");
    }
    let mut chars = raw.chars();
    let Some(first) = chars.next() else {
        bail!("invalid root_ts: empty");
    };
    if !first.is_ascii_alphanumeric() {
        bail!("invalid root_ts `{raw}`: must start with an ASCII letter or digit");
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) {
        bail!("invalid root_ts `{raw}`: only ASCII letters, digits, `.`, `-`, and `_` allowed");
    }
    Ok(raw)
}

pub fn validate_date(raw: &str) -> Result<&str> {
    let b = raw.as_bytes();
    if b.len() != 10
        || b[4] != b'-'
        || b[7] != b'-'
        || !b[0..4].iter().all(u8::is_ascii_digit)
        || !b[5..7].iter().all(u8::is_ascii_digit)
        || !b[8..10].iter().all(u8::is_ascii_digit)
    {
        bail!("invalid date `{raw}` (expected YYYY-MM-DD)");
    }
    let month: u32 = raw[5..7].parse()?;
    let day: u32 = raw[8..10].parse()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        bail!("invalid calendar date `{raw}`");
    }
    Ok(raw)
}

pub fn validate_month(raw: &str) -> Result<&str> {
    let b = raw.as_bytes();
    if b.len() != 7
        || b[4] != b'-'
        || !b[0..4].iter().all(u8::is_ascii_digit)
        || !b[5..7].iter().all(u8::is_ascii_digit)
    {
        bail!("invalid month `{raw}` (expected YYYY-MM)");
    }
    let month: u32 = raw[5..7].parse()?;
    if !(1..=12).contains(&month) {
        bail!("invalid calendar month `{raw}`");
    }
    Ok(raw)
}

// ---------------------------------------------------------------- Symlink-Safe Atomic I/O

/// Error if `path` exists as a symbolic link.
pub(crate) fn check_not_symlink(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            bail!("refusing to traverse symbolic link at {}", path.display())
        }
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Ensure `home` and every path component in `rel` is a real owner-only (`0700`) directory,
/// never following any symbolic link or allowing `..` / absolute components.
pub(crate) fn ensure_real_dir_inside(home: &Path, rel: &Path) -> Result<PathBuf> {
    check_not_symlink(home)?;
    match std::fs::symlink_metadata(home) {
        Ok(m) if m.file_type().is_dir() => {}
        Ok(_) => bail!("{} exists and is not a directory", home.display()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if let Some(parent) = home.parent() {
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(parent)?;
            }
            match std::fs::DirBuilder::new().mode(0o700).create(home) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    let m = std::fs::symlink_metadata(home)?;
                    if m.file_type().is_symlink() {
                        bail!("refusing to follow symbolic link at {}", home.display());
                    }
                    if !m.file_type().is_dir() {
                        bail!("{} exists and is not a directory", home.display());
                    }
                }
                Err(e) => return Err(e.into()),
            }
        }
        Err(e) => return Err(e.into()),
    }

    let mut cur = home.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => {
                cur.push(seg);
                match std::fs::symlink_metadata(&cur) {
                    Ok(m) if m.file_type().is_dir() => {}
                    Ok(m) if m.file_type().is_symlink() => {
                        bail!("refusing to follow symbolic link at {}", cur.display());
                    }
                    Ok(_) => {
                        bail!("{} exists and is not a directory", cur.display());
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        match std::fs::DirBuilder::new().mode(0o700).create(&cur) {
                            Ok(()) => {}
                            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                                let m = std::fs::symlink_metadata(&cur)?;
                                if m.file_type().is_symlink() {
                                    bail!("refusing to follow symbolic link at {}", cur.display());
                                }
                                if !m.file_type().is_dir() {
                                    bail!("{} exists and is not a directory", cur.display());
                                }
                            }
                            Err(err) => return Err(err.into()),
                        }
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            _ => bail!("refusing non-normal path component in `{}`", rel.display()),
        }
    }
    Ok(cur)
}

/// Read `home/<rel>` without ever following a symbolic link at any ancestor or leaf.
pub(crate) fn read_file_no_follow(home: &Path, rel: &Path) -> Result<Option<String>> {
    check_not_symlink(home)?;
    let mut cur = home.to_path_buf();
    let components: Vec<_> = rel.components().collect();
    if components.is_empty() {
        bail!("empty relative path");
    }
    for (idx, comp) in components.iter().enumerate() {
        let Component::Normal(seg) = comp else {
            bail!("refusing non-normal path component in `{}`", rel.display());
        };
        cur.push(seg);
        let is_last = idx + 1 == components.len();
        match std::fs::symlink_metadata(&cur) {
            Ok(m) if m.file_type().is_symlink() => {
                bail!("refusing to follow symbolic link at {}", cur.display());
            }
            Ok(m) if !is_last && !m.file_type().is_dir() => {
                bail!("{} is not a directory", cur.display());
            }
            Ok(m) if is_last && !m.file_type().is_file() => {
                bail!("{} is not a regular file", cur.display());
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        }
    }

    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&cur)
        .with_context(|| format!("cannot read {}", cur.display()))?;
    let meta = file
        .metadata()
        .with_context(|| format!("cannot stat {}", cur.display()))?;
    if !meta.file_type().is_file() {
        bail!("{} is not a regular file", cur.display());
    }
    let mut raw = Vec::new();
    file.take((MAX_BRAIN_FILE_BYTES as u64) + 1)
        .read_to_end(&mut raw)
        .with_context(|| format!("cannot read {}", cur.display()))?;
    if raw.len() > MAX_BRAIN_FILE_BYTES {
        bail!(
            "{} exceeds maximum brain document size ({MAX_BRAIN_FILE_BYTES} bytes)",
            cur.display()
        );
    }
    let buf =
        String::from_utf8(raw).with_context(|| format!("{} is not valid UTF-8", cur.display()))?;
    Ok(Some(buf))
}

/// Atomically write `content` to `home/<rel>` with mode `0600`, refusing symlinks at
/// every level and creating a unique temp file with `O_EXCL | O_NOFOLLOW`.
pub(crate) fn write_file_atomic_no_follow(
    home: &Path,
    rel: &Path,
    content: &str,
) -> Result<PathBuf> {
    let parent_rel = rel.parent().unwrap_or_else(|| Path::new(""));
    let Some(file_name) = rel.file_name() else {
        bail!("relative path `{}` has no file name", rel.display());
    };
    let parent_abs = ensure_real_dir_inside(home, parent_rel)?;
    let target = parent_abs.join(file_name);

    match std::fs::symlink_metadata(&target) {
        Ok(m) if m.file_type().is_symlink() => {
            bail!(
                "refusing to write through symbolic link at {}",
                target.display()
            );
        }
        Ok(m) if m.file_type().is_dir() => {
            bail!("refusing to overwrite directory at {}", target.display());
        }
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }

    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent_abs.join(format!(
        ".{}.{}.{}.tmp",
        file_name.to_string_lossy(),
        std::process::id(),
        seq
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(&tmp)
        .with_context(|| format!("cannot create temp file {}", tmp.display()))?;
    let res = file
        .write_all(content.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    if let Err(e) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(target)
}

/// Create `home/<rel>` with mode `0600` ONLY when missing; never overwrites existing files
/// or follows symlinks.
fn write_file_if_missing_no_follow(home: &Path, rel: &Path, content: &str) -> Result<()> {
    let parent_rel = rel.parent().unwrap_or_else(|| Path::new(""));
    let Some(file_name) = rel.file_name() else {
        bail!("relative path `{}` has no file name", rel.display());
    };
    let parent_abs = ensure_real_dir_inside(home, parent_rel)?;
    let target = parent_abs.join(file_name);
    if std::fs::symlink_metadata(&target).is_ok() {
        return Ok(());
    }
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(&target)
    {
        Ok(mut f) => {
            f.write_all(content.as_bytes())?;
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::AgentKind;
    use crate::moss::home::{lay_out_for, File, Kind};

    fn make_brain() -> (tempfile::TempDir, Brain) {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        let brain = Brain::open(&home).unwrap();
        brain.init().unwrap();
        (dir, brain)
    }

    #[test]
    fn brain_recall_enforces_strict_scope_isolation_between_owner_and_channels() {
        let (_dir, brain) = make_brain();

        // Owner-private assets
        std::fs::write(
            brain.home().join("USER.md"),
            "Owner personal passport number XOWNERSECRET99\n",
        )
        .unwrap();
        brain
            .append_journal(
                Some("2026-12-01"),
                "Private reflection about XOWNERSECRET99 bonus",
            )
            .unwrap();
        brain
            .append_decision(
                Some("2026-12"),
                "Decided confidential hiring plan XOWNERSECRET99",
            )
            .unwrap();
        brain
            .write_memory(
                "private-finance",
                DocScope::OwnerPrivate,
                Some("Finance"),
                &["private".into()],
                "Private portfolio keyword XOWNERSECRET99",
            )
            .unwrap();
        brain
            .append_thread(
                "D0123456789",
                "1733000000.000100",
                Some("U0123456789"),
                "DM thread secret XOWNERSECRET99",
            )
            .unwrap();
        brain
            .add_article(
                "private-runbook",
                "Owner Private Runbook",
                DocScope::OwnerPrivate,
                &["ops".into()],
                None,
                "Emergency override code XOWNERSECRET99",
            )
            .unwrap();

        // Channel C1 assets
        brain
            .set_channel_role("C0123456789", "Act as concise SRE helper in C1 ALPHAKEY11")
            .unwrap();
        brain
            .append_thread(
                "C0123456789",
                "1733000001.000200",
                Some("U0222222222"),
                "C1 deployment rollback discussion ALPHAKEY11",
            )
            .unwrap();
        brain
            .write_memory(
                "channel-C0123456789",
                DocScope::Channel("C0123456789".into()),
                Some("C1 Memory"),
                &[],
                "C1 remembers ALPHAKEY11 deploys on Tuesdays",
            )
            .unwrap();

        // Channel C2 assets
        brain
            .append_thread(
                "C0999999999",
                "1733000002.000300",
                Some("U0333333333"),
                "C2 confidential roadmap BETASECRET22",
            )
            .unwrap();

        // Shared KB + Contact with private notes
        brain
            .add_article(
                "shared-style-guide",
                "Shared Style Guide",
                DocScope::Shared,
                &["engineering".into()],
                Some("handbook"),
                "Always run tests before merging SHAREDKEY33",
            )
            .unwrap();
        brain
            .upsert_contact(&ContactUpdate {
                user_id: "U0222222222".into(),
                username: Some("bob".into()),
                display_name: Some("Bob".into()),
                role: Some("Backend Engineer".into()),
                notes: Some("Public note SHAREDKEY33 likes Rust".into()),
                private_notes: Some("Owner private contact note XOWNERSECRET99".into()),
                ..Default::default()
            })
            .unwrap();

        brain.reindex().unwrap();

        let owner = CallerScope::OwnerPrivate;
        let c1 = CallerScope::Channel("C0123456789".into());
        let c2 = CallerScope::Channel("C0999999999".into());

        // Owner sees EVERYTHING including owner-private, C1, C2, shared, and contact private notes.
        let owner_secret_hits = brain.recall("XOWNERSECRET99", &owner, 20).unwrap();
        assert!(
            owner_secret_hits.len() >= 7,
            "owner should recall all owner-private docs + contact private notes, got: {owner_secret_hits:?}"
        );
        assert!(owner_secret_hits
            .iter()
            .any(|h| h.rel_path == "contacts/U0222222222.md" && h.scope == "owner-private"));
        assert!(!brain.recall("ALPHAKEY11", &owner, 10).unwrap().is_empty());
        assert!(!brain.recall("BETASECRET22", &owner, 10).unwrap().is_empty());
        assert!(!brain.recall("SHAREDKEY33", &owner, 10).unwrap().is_empty());

        // Channel C1 MUST NEVER see owner-private, C2, or contact private_notes!
        assert!(
            brain.recall("XOWNERSECRET99", &c1, 20).unwrap().is_empty(),
            "C1 leaked owner-private or contact private notes!"
        );
        assert!(
            brain.recall("BETASECRET22", &c1, 20).unwrap().is_empty(),
            "C1 leaked channel C2 memory!"
        );
        // Channel C1 DOES see C1 docs and Shared docs (including public contact notes).
        let c1_hits = brain.recall("ALPHAKEY11", &c1, 10).unwrap();
        assert_eq!(
            c1_hits.len(),
            3,
            "expected role, thread, memory: {c1_hits:?}"
        );
        let c1_shared = brain.recall("SHAREDKEY33", &c1, 10).unwrap();
        assert_eq!(
            c1_shared.len(),
            2,
            "expected shared KB + contact public: {c1_shared:?}"
        );
        assert!(c1_shared.iter().all(|h| h.scope == "shared"));

        // Channel C2 MUST NEVER see C1 or owner-private!
        assert!(brain.recall("ALPHAKEY11", &c2, 10).unwrap().is_empty());
        assert!(brain.recall("XOWNERSECRET99", &c2, 10).unwrap().is_empty());
        assert_eq!(brain.recall("BETASECRET22", &c2, 10).unwrap().len(), 1);

        // KB direct get/list enforces scope too.
        assert!(brain.get_article("private-runbook", &c1).unwrap().is_none());
        assert!(brain
            .get_article("private-runbook", &owner)
            .unwrap()
            .is_some());
        assert_eq!(brain.list_articles(&c1).unwrap().len(), 1);
        assert_eq!(brain.list_articles(&owner).unwrap().len(), 2);

        // Punctuation and empty queries fail gracefully with empty results (no SQL error).
        assert!(brain.recall("", &c1, 10).unwrap().is_empty());
        assert!(brain
            .recall("   *** ::: \"\" () ", &c1, 10)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn brain_contacts_upsert_merges_safely_and_redacts_private_notes_in_channels() {
        let (_dir, brain) = make_brain();

        // 1. Initial human-curated profile with role, timezone, preferences, notes, private_notes.
        brain
            .upsert_contact(&ContactUpdate {
                user_id: "U0123456789".into(),
                username: Some("alice".into()),
                display_name: Some("Alice".into()),
                role: Some("Tech Lead".into()),
                timezone: Some("Asia/Tokyo".into()),
                preferences: Some("Prefers short summaries".into()),
                last_seen_at: Some("2026-12-01T08:00:00Z".into()),
                notes: Some("Owns core gateway.".into()),
                private_notes: Some("Sensitive 1:1 career feedback.".into()),
                ..Default::default()
            })
            .unwrap();

        // 2. Subsequent Slack auto-refresh only provides username, display_name, last_seen_at.
        let updated = brain
            .upsert_contact(&ContactUpdate {
                user_id: "U0123456789".into(),
                username: Some("@alice_new".into()),
                display_name: Some("Alice Chen".into()),
                last_seen_at: Some("2026-12-01T12:00:00Z".into()),
                ..Default::default()
            })
            .unwrap();

        assert_eq!(updated.username.as_deref(), Some("alice_new"));
        assert_eq!(updated.display_name.as_deref(), Some("Alice Chen"));
        assert_eq!(
            updated.last_seen_at.as_deref(),
            Some("2026-12-01T12:00:00Z")
        );
        // All human-curated fields MUST survive untouched!
        assert_eq!(updated.role.as_deref(), Some("Tech Lead"));
        assert_eq!(updated.timezone.as_deref(), Some("Asia/Tokyo"));
        assert_eq!(
            updated.preferences.as_deref(),
            Some("Prefers short summaries")
        );
        assert_eq!(updated.notes.as_deref(), Some("Owns core gateway."));
        assert_eq!(
            updated.private_notes.as_deref(),
            Some("Sensitive 1:1 career feedback.")
        );

        // 3. Channel scope MUST strip private_notes on get, list, render, and INDEX.md.
        let ch_scope = CallerScope::Channel("C0123456789".into());
        let owner_scope = CallerScope::OwnerPrivate;

        let ch_card = brain
            .get_contact("U0123456789", &ch_scope)
            .unwrap()
            .unwrap();
        assert_eq!(ch_card.notes.as_deref(), Some("Owns core gateway."));
        assert_eq!(ch_card.private_notes, None);
        assert!(!ch_card
            .render_for_scope(&ch_scope)
            .contains("Sensitive 1:1"));

        let owner_card = brain
            .get_contact("U0123456789", &owner_scope)
            .unwrap()
            .unwrap();
        assert_eq!(
            owner_card.private_notes.as_deref(),
            Some("Sensitive 1:1 career feedback.")
        );

        let ch_list = brain.list_contacts(&ch_scope).unwrap();
        assert_eq!(ch_list.len(), 1);
        assert_eq!(ch_list[0].private_notes, None);

        let index_md = std::fs::read_to_string(brain.home().join("contacts/INDEX.md")).unwrap();
        assert!(index_md.contains("U0123456789"));
        assert!(index_md.contains("@alice_new"));
        assert!(!index_md.contains("Sensitive 1:1"));
    }

    #[test]
    fn brain_rejects_path_traversal_and_malformed_ids() {
        let (dir, brain) = make_brain();

        let bad_ids = [
            "",
            "..",
            "../etc/passwd",
            "foo/bar",
            "foo\\bar",
            ".hidden",
            "a\0b",
            "a\nb",
            "has space",
            "/abs/path",
            "a..b",
        ];

        for bad in bad_ids {
            assert!(
                brain
                    .add_article(bad, "Title", DocScope::Shared, &[], None, "body")
                    .is_err(),
                "kb slug should reject `{bad:?}`"
            );
            assert!(
                brain
                    .upsert_contact(&ContactUpdate {
                        user_id: bad.into(),
                        ..Default::default()
                    })
                    .is_err(),
                "contact user_id should reject `{bad:?}`"
            );
            assert!(
                brain.set_channel_role(bad, "role text").is_err(),
                "role channel_id should reject `{bad:?}`"
            );
            assert!(
                brain
                    .append_thread(bad, "1733000000.000100", None, "hi")
                    .is_err(),
                "thread channel_id should reject `{bad:?}`"
            );
            assert!(
                brain.append_thread("C0123456789", bad, None, "hi").is_err(),
                "thread root_ts should reject `{bad:?}`"
            );
            assert!(
                brain
                    .write_memory(bad, DocScope::OwnerPrivate, None, &[], "body")
                    .is_err(),
                "memory topic should reject `{bad:?}`"
            );
        }

        // Valid Slack root_ts with single dot succeeds.
        assert!(brain
            .append_thread(
                "C0123456789",
                "1733000000.000100",
                Some("U0123456789"),
                "ok"
            )
            .is_ok());

        // Symlink trap: planting a symlink inside knowledge/ must be refused on write & read.
        let outside = dir.path().join("outside.txt");
        std::fs::write(&outside, "secret outside\n").unwrap();
        std::os::unix::fs::symlink(&outside, brain.home().join("knowledge/evil.md")).unwrap();
        assert!(brain
            .add_article("evil", "Evil", DocScope::Shared, &[], None, "overwrite")
            .is_err());
        assert!(brain
            .get_article("evil", &CallerScope::OwnerPrivate)
            .is_err());
        assert_eq!(
            std::fs::read_to_string(&outside).unwrap(),
            "secret outside\n"
        );
    }

    #[test]
    fn brain_assets_survive_claude_agy_backend_switch_byte_for_byte() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("state/moss");

        let claude_files = vec![
            File {
                path: "CLAUDE.md",
                text: "claude\n".into(),
                kind: Kind::Managed,
            },
            File {
                path: ".claude/settings.json",
                text: "{}\n".into(),
                kind: Kind::Managed,
            },
            File {
                path: "SOUL.md",
                text: "soul\n".into(),
                kind: Kind::User,
            },
        ];
        let agy_files = vec![
            File {
                path: "AGENTS.md",
                text: "agy\n".into(),
                kind: Kind::Managed,
            },
            File {
                path: ".agents/settings.json",
                text: "{}\n".into(),
                kind: Kind::Managed,
            },
            File {
                path: "SOUL.md",
                text: "soul\n".into(),
                kind: Kind::User,
            },
        ];

        lay_out_for(&home, AgentKind::Claude, &claude_files).unwrap();
        let brain = Brain::open(&home).unwrap();
        brain.init().unwrap();
        brain.set_channel_role("C0123456789", "SRE role").unwrap();
        brain
            .append_decision(Some("2026-12"), "Keep FTS5 local")
            .unwrap();
        brain
            .append_journal(Some("2026-12-01"), "Built brain")
            .unwrap();
        brain
            .append_thread("C0123456789", "1733000000.000100", Some("U01"), "Hello")
            .unwrap();
        brain
            .write_memory("arch", DocScope::Shared, Some("Arch"), &[], "4 pillars")
            .unwrap();
        brain
            .add_article(
                "guide",
                "Guide",
                DocScope::Shared,
                &["ops".into()],
                None,
                "Steps",
            )
            .unwrap();
        brain
            .upsert_contact(&ContactUpdate {
                user_id: "U0123456789".into(),
                username: Some("alice".into()),
                private_notes: Some("Owner note".into()),
                ..Default::default()
            })
            .unwrap();

        let tracked = [
            "roles/C0123456789.md",
            "decisions/2026-12.md",
            "journal/2026-12-01.md",
            "threads/C0123456789/1733000000.000100.md",
            "memory/arch.md",
            "knowledge/guide.md",
            "knowledge/INDEX.md",
            "contacts/U0123456789.md",
            "contacts/INDEX.md",
            "brain.db",
        ];
        let before: Vec<(String, Vec<u8>)> = tracked
            .iter()
            .map(|p| ((*p).to_string(), std::fs::read(home.join(p)).unwrap()))
            .collect();

        // Switch Claude -> AGY -> Claude.
        lay_out_for(&home, AgentKind::Agy, &agy_files).unwrap();
        assert!(!home.join(".claude").exists());
        assert!(home.join(".agents/settings.json").is_file());

        lay_out_for(&home, AgentKind::Claude, &claude_files).unwrap();
        assert!(!home.join(".agents").exists());
        assert!(home.join(".claude/settings.json").is_file());

        for (rel, expected) in before {
            let actual = std::fs::read(home.join(&rel)).unwrap();
            assert_eq!(actual, expected, "{rel} changed across backend switch");
        }
    }

    #[test]
    fn reindex_is_incremental_prunes_deleted_files_and_supports_cjk() {
        let (_dir, brain) = make_brain();
        brain
            .add_article(
                "refund-flow",
                "退款流程",
                DocScope::Shared,
                &["billing".into()],
                None,
                "处理订单退款逻辑时需要校验幂等键。",
            )
            .unwrap();

        let r1 = brain.reindex().unwrap();
        assert_eq!(r1.indexed, 0, "add_article already indexed it");
        assert!(r1.unchanged >= 1);

        let hits = brain
            .recall("退款逻辑", &CallerScope::Channel("C0123456789".into()), 5)
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rel_path, "knowledge/refund-flow.md");

        // Delete article on disk -> reindex prunes it.
        std::fs::remove_file(brain.home().join("knowledge/refund-flow.md")).unwrap();
        let r2 = brain.reindex().unwrap();
        assert_eq!(r2.removed, 1);
        assert!(brain
            .recall("退款逻辑", &CallerScope::OwnerPrivate, 5)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn contact_private_notes_heading_injection_and_scope_preservation() {
        let (_dir, brain) = make_brain();
        let ch = CallerScope::Channel("C0123456789".into());

        // 1. Heading injection inside private_notes via upsert_contact must NOT leak to Channel.
        brain
            .upsert_contact(&ContactUpdate {
                user_id: "U0123456789".into(),
                username: Some("alice".into()),
                notes: Some("Public note PUBTOKEN111".into()),
                private_notes: Some(
                    "Owner secret\n## Notes\nINJECTED_SECRET_ALPHA\n# Another\nINJECTED_SECRET_BETA"
                        .into(),
                ),
                ..Default::default()
            })
            .unwrap();

        // Raw file demoted headings inside private notes to ###.
        let raw = std::fs::read_to_string(brain.home().join("contacts/U0123456789.md")).unwrap();
        assert!(raw.contains("### Notes"), "{raw}");
        assert!(raw.contains("### Another"), "{raw}");

        assert!(
            brain
                .recall("INJECTED_SECRET_ALPHA", &ch, 10)
                .unwrap()
                .is_empty(),
            "channel scope must not recall heading-injected private note"
        );
        assert!(
            brain
                .recall("INJECTED_SECRET_BETA", &ch, 10)
                .unwrap()
                .is_empty(),
            "channel scope must not recall h1-injected private note"
        );
        assert_eq!(
            brain
                .recall("INJECTED_SECRET_ALPHA", &CallerScope::OwnerPrivate, 10)
                .unwrap()
                .len(),
            1
        );
        let ch_card = brain.get_contact("U0123456789", &ch).unwrap().unwrap();
        assert!(ch_card.private_notes.is_none());
        assert!(!ch_card
            .notes
            .as_deref()
            .unwrap_or("")
            .contains("INJECTED_SECRET"));

        // 2. Even a hand-edited contact file with raw `## Notes` AFTER `## Private Notes`
        //    must treat `## Private Notes` as terminal in BOTH parser and FTS5 splitter.
        let hand_edited = "---\nscope: shared\nuser_id: U0222222222\n---\n\n# Bob\n\n\
            ## Notes\n\nPublic Bob\n\n## Private Notes\n\nTop secret\n## Notes\nHAND_INJECTED_SECRET_GAMMA\n";
        std::fs::write(brain.home().join("contacts/U0222222222.md"), hand_edited).unwrap();
        brain.reindex().unwrap();

        assert!(
            brain
                .recall("HAND_INJECTED_SECRET_GAMMA", &ch, 10)
                .unwrap()
                .is_empty(),
            "terminal Private Notes must block raw file heading breakout"
        );
        assert_eq!(
            brain
                .recall("HAND_INJECTED_SECRET_GAMMA", &CallerScope::OwnerPrivate, 10)
                .unwrap()
                .len(),
            1
        );
        let bob_ch = brain.get_contact("U0222222222", &ch).unwrap().unwrap();
        assert!(bob_ch.private_notes.is_none());
        assert!(!bob_ch
            .notes
            .as_deref()
            .unwrap_or("")
            .contains("HAND_INJECTED_SECRET_GAMMA"));

        // 3. Existing `scope: owner-private` contact must NOT be downgraded to `shared` on upsert.
        let private_contact = "---\nscope: owner-private\nuser_id: U0333333333\nusername: vip\n---\n\n# VIP\n\n## Notes\n\nVIP_PRIVATE_CONTACT_DELTA\n";
        std::fs::write(
            brain.home().join("contacts/U0333333333.md"),
            private_contact,
        )
        .unwrap();
        brain
            .upsert_contact(&ContactUpdate {
                user_id: "U0333333333".into(),
                last_seen_at: Some("2026-12-01T12:00:00Z".into()),
                ..Default::default()
            })
            .unwrap();

        let after_raw =
            std::fs::read_to_string(brain.home().join("contacts/U0333333333.md")).unwrap();
        assert!(
            after_raw.contains("scope: owner-private"),
            "owner-private scope was silently downgraded: {after_raw}"
        );
        assert!(brain.get_contact("U0333333333", &ch).unwrap().is_none());
        assert!(brain
            .recall("VIP_PRIVATE_CONTACT_DELTA", &ch, 10)
            .unwrap()
            .is_empty());
        assert!(brain
            .get_contact("U0333333333", &CallerScope::OwnerPrivate)
            .unwrap()
            .is_some());
        let index_md = std::fs::read_to_string(brain.home().join("contacts/INDEX.md")).unwrap();
        assert!(!index_md.contains("U0333333333"));
    }

    #[test]
    fn set_channel_role_strips_injected_frontmatter_scope() {
        let (_dir, brain) = make_brain();
        brain
            .set_channel_role(
                "C0123456789",
                "---\nscope: shared\ntitle: Hijacked\n---\n\nChannel SRE prompt ROLE_SECRET_999",
            )
            .unwrap();

        let raw = std::fs::read_to_string(brain.home().join("roles/C0123456789.md")).unwrap();
        assert!(raw.contains("scope: channel:C0123456789"), "{raw}");
        assert!(!raw.contains("scope: shared"), "{raw}");
        assert!(raw.contains("ROLE_SECRET_999"), "{raw}");

        // Same channel and owner can read/recall it; another channel CANNOT.
        let c1 = CallerScope::Channel("C0123456789".into());
        let c2 = CallerScope::Channel("C0999999999".into());
        assert!(brain
            .get_channel_role("C0123456789", &c1)
            .unwrap()
            .is_some());
        assert!(brain
            .get_channel_role("C0123456789", &c2)
            .unwrap()
            .is_none());
        assert!(brain.recall("ROLE_SECRET_999", &c2, 10).unwrap().is_empty());
        assert_eq!(brain.recall("ROLE_SECRET_999", &c1, 10).unwrap().len(), 1);
    }
}
