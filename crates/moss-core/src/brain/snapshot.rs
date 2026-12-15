//! Three-tier Prompt Cache frozen snapshot, bounded curated memory (`MEMORY.md` / `USER.md`)
//! with explicit backpressure, and pre-compaction silent `memoryFlush` helpers.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use super::channels::ChannelMeta;
use super::scope::{effective_scope, parse_frontmatter, scope_for_channel, CallerScope, DocScope};
use super::{check_not_symlink, read_file_no_follow};

/// Maximum character count for distilled long-term memory (`<home>/MEMORY.md`).
pub const MEMORY_MD_MAX_CHARS: usize = 2200;

/// Maximum character count for owner profile memory (`<home>/USER.md`).
pub const USER_MD_MAX_CHARS: usize = 1375;

/// Default transcript byte size watermark before triggering a silent `memoryFlush`.
pub const DEFAULT_FLUSH_WATERMARK_BYTES: u64 = 1_500_000;

/// Bounded curated memory files stored directly under Moss's brain home.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CuratedKind {
    MemoryMd,
    UserMd,
}

impl CuratedKind {
    /// Canonical relative filename inside `<home>/`.
    pub fn filename(self) -> &'static str {
        match self {
            CuratedKind::MemoryMd => "MEMORY.md",
            CuratedKind::UserMd => "USER.md",
        }
    }

    /// Hard character budget enforced with explicit backpressure (never truncated).
    pub fn max_chars(self) -> usize {
        match self {
            CuratedKind::MemoryMd => MEMORY_MD_MAX_CHARS,
            CuratedKind::UserMd => USER_MD_MAX_CHARS,
        }
    }

    /// Parse a CLI / API target identifier (`memory`, `MEMORY.md`, `user`, `USER.md`).
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "memory" | "memory.md" | "memory-md" | "memory_md" => Ok(CuratedKind::MemoryMd),
            "user" | "user.md" | "user-md" | "user_md" => Ok(CuratedKind::UserMd),
            other => bail!(
                "invalid curated memory target `{other}` (expected `memory` / `MEMORY.md` or `user` / `USER.md`)"
            ),
        }
    }
}

/// Validate bounded curated memory content (`MEMORY.md` <= 2200 chars, `USER.md` <= 1375 chars).
///
/// Rejects empty/whitespace-only writes and returns an explicit backpressure error showing
/// `actual / limit` chars when over budget — NEVER silently truncates.
pub fn validate_curated_memory(kind: CuratedKind, text: &str) -> Result<()> {
    if text.trim().is_empty() {
        bail!("{} content must not be empty", kind.filename());
    }
    let actual = text.chars().count();
    let limit = kind.max_chars();
    if actual > limit {
        bail!(
            "{} exceeds curated memory budget ({actual} / {limit} chars); consolidate and distill existing entries before writing (never truncate)",
            kind.filename()
        );
    }
    Ok(())
}

/// Three-tier Prompt Cache snapshot assembled in Stable -> Context -> Volatile order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptSnapshot {
    pub scope: String,
    pub tier1_stable: String,
    pub tier2_context: String,
    pub tier3_volatile: String,
    pub prefix_hash: String,
}

impl PromptSnapshot {
    /// Render all non-empty tiers in canonical Prompt Cache order.
    pub fn render_combined(&self) -> String {
        let mut parts = Vec::with_capacity(3);
        if !self.tier1_stable.is_empty() {
            parts.push(self.tier1_stable.as_str());
        }
        if !self.tier2_context.is_empty() {
            parts.push(self.tier2_context.as_str());
        }
        if !self.tier3_volatile.is_empty() {
            parts.push(self.tier3_volatile.as_str());
        }
        parts.join("\n\n")
    }
}

/// Assemble a 3-tier prompt cache snapshot from `<home>` for `caller_scope`:
///
/// - **Tier 1 (Stable)**: `SECURITY.md`, `SOUL.md`, `IDENTITY.md` (read via `O_NOFOLLOW`).
/// - **Tier 2 (Context)**: `AGENTS.md` or `CLAUDE.md` (first present), plus channel `#name`,
///   `Topic`, `Purpose`, and channel role body when provided for a permitted channel/owner scope.
/// - **Tier 3 (Volatile)**: `MEMORY.md` and `USER.md` **ONLY when `caller_scope.is_owner()`**.
///   For any non-Owner scope, `tier3_volatile` is unconditionally empty and neither file is read.
pub fn build_prompt_snapshot(
    home: &Path,
    caller_scope: &CallerScope,
    channel_meta: Option<&ChannelMeta>,
    channel_role: Option<&str>,
) -> Result<PromptSnapshot> {
    check_not_symlink(home)?;

    // Tier 1: Stable persona & security invariants.
    let mut tier1_parts = Vec::new();
    for name in ["SECURITY.md", "SOUL.md", "IDENTITY.md"] {
        if let Some(raw) = read_file_no_follow(home, Path::new(name))? {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                tier1_parts.push(format!("<!-- {name} -->\n{trimmed}"));
            }
        }
    }
    let tier1_stable = tier1_parts.join("\n\n");

    // Tier 2: Operational context (`AGENTS.md` or `CLAUDE.md`, plus channel context/role).
    let mut tier2_parts = Vec::new();
    for name in ["AGENTS.md", "CLAUDE.md"] {
        if let Some(raw) = read_file_no_follow(home, Path::new(name))? {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                tier2_parts.push(format!("<!-- {name} -->\n{trimmed}"));
                break;
            }
        }
    }

    let allow_channel_context =
        caller_scope.is_owner() || matches!(caller_scope, CallerScope::Channel(_));
    if allow_channel_context {
        if let Some(meta) = channel_meta {
            let ch_id = meta.channel_id.trim();
            let meta_allowed = !ch_id.is_empty() && caller_scope.allows(&scope_for_channel(ch_id));
            if meta_allowed {
                let mut lines = Vec::new();
                let ch_name = meta.name.trim();
                if !ch_name.is_empty() {
                    lines.push(format!("# #{ch_name} ({ch_id})"));
                } else {
                    lines.push(format!("# {ch_id}"));
                }
                if let Some(topic) = meta
                    .topic
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    lines.push(format!("Topic: {topic}"));
                }
                if let Some(purpose) = meta
                    .purpose
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    lines.push(format!("Purpose: {purpose}"));
                }
                if !lines.is_empty() {
                    tier2_parts.push(format!("<!-- CHANNEL_CONTEXT -->\n{}", lines.join("\n")));
                }
            }
        }

        if let Some(role) = channel_role {
            let (fm, body) = parse_frontmatter(role);
            let declared_allowed =
                match fm.scope.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    Some(raw) => {
                        let declared = DocScope::parse(raw).unwrap_or(DocScope::OwnerPrivate);
                        caller_scope.allows(&declared)
                    }
                    None => true,
                };
            let path_allowed = match channel_meta
                .map(|m| m.channel_id.trim())
                .filter(|id| !id.is_empty())
            {
                Some(ch_id) => {
                    let role_rel = format!("roles/{ch_id}.md");
                    caller_scope.allows(&effective_scope(&role_rel, &fm))
                }
                None => {
                    fm.scope
                        .as_deref()
                        .map(str::trim)
                        .is_some_and(|s| !s.is_empty())
                        || caller_scope.is_owner()
                }
            };
            if declared_allowed && path_allowed {
                let trimmed = body.trim();
                if !trimmed.is_empty() {
                    tier2_parts.push(format!("<!-- CHANNEL_ROLE -->\n{trimmed}"));
                }
            }
        }
    }
    let tier2_context = tier2_parts.join("\n\n");

    // Tier 3: Volatile curated memory — STRICTLY Owner-only.
    // Non-Owner scopes NEVER read or embed MEMORY.md or USER.md.
    let tier3_volatile = if caller_scope.is_owner() {
        let mut tier3_parts = Vec::new();
        for name in ["MEMORY.md", "USER.md"] {
            if let Some(raw) = read_file_no_follow(home, Path::new(name))? {
                let trimmed = raw.trim();
                if !trimmed.is_empty() {
                    tier3_parts.push(format!("<!-- {name} -->\n{trimmed}"));
                }
            }
        }
        tier3_parts.join("\n\n")
    } else {
        String::new()
    };

    let prefix_hash = compute_prefix_hash(&tier1_stable, &tier2_context, &tier3_volatile);
    Ok(PromptSnapshot {
        scope: caller_scope.as_str(),
        tier1_stable,
        tier2_context,
        tier3_volatile,
        prefix_hash,
    })
}

/// In-memory per-session frozen snapshot cache that preserves byte-identical Prompt Cache
/// prefixes across mid-session disk edits to `MEMORY.md` / `USER.md` until explicit
/// `invalidate` (on `/clear`, `/compact`, or session restart).
///
/// Entries are keyed by `(session_key, caller_scope)` so reusing a `session_key` across
/// different caller scopes can never return an OwnerPrivate snapshot to a non-Owner caller.
#[derive(Debug, Default)]
pub struct FrozenSnapshotCache {
    entries: HashMap<(String, String), PromptSnapshot>,
}

impl FrozenSnapshotCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the frozen snapshot for `(session_key, caller_scope)`, or capture and freeze it once on first call.
    pub fn freeze_or_get(
        &mut self,
        session_key: &str,
        home: &Path,
        caller_scope: &CallerScope,
        channel_meta: Option<&ChannelMeta>,
        channel_role: Option<&str>,
    ) -> Result<PromptSnapshot> {
        let key = (session_key.to_string(), caller_scope.as_str());
        if let Some(existing) = self.entries.get(&key) {
            return Ok(existing.clone());
        }
        let snap = build_prompt_snapshot(home, caller_scope, channel_meta, channel_role)?;
        self.entries.insert(key, snap.clone());
        Ok(snap)
    }

    /// Inspect an already-frozen snapshot for `(session_key, caller_scope)` without touching disk.
    pub fn get(&self, session_key: &str, caller_scope: &CallerScope) -> Option<&PromptSnapshot> {
        self.entries
            .get(&(session_key.to_string(), caller_scope.as_str()))
    }

    /// Invalidate all frozen snapshots for `session_key` across all scopes
    /// (e.g. after `/clear` or `/compact`).
    pub fn invalidate(&mut self, session_key: &str) -> Option<PromptSnapshot> {
        let keys: Vec<(String, String)> = self
            .entries
            .keys()
            .filter(|(k, _)| k == session_key)
            .cloned()
            .collect();
        let mut removed = None;
        for key in keys {
            if let Some(snap) = self.entries.remove(&key) {
                removed = Some(snap);
            }
        }
        removed
    }

    /// Clear all frozen snapshots (e.g. on daemon/Moss restart).
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Policy deciding when transcript growth triggers a pre-compaction silent `memoryFlush`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryFlushPolicy {
    pub watermark_bytes: u64,
}

impl Default for MemoryFlushPolicy {
    fn default() -> Self {
        Self {
            watermark_bytes: DEFAULT_FLUSH_WATERMARK_BYTES,
        }
    }
}

impl MemoryFlushPolicy {
    pub fn new(watermark_bytes: u64) -> Self {
        Self { watermark_bytes }
    }

    /// True when `current_bytes` exceeds `watermark_bytes` and has grown by at least 25%
    /// since `last_flushed_size` (or has not yet been watermark-flushed).
    pub fn should_flush_watermark(self, current_bytes: u64, last_flushed_size: u64) -> bool {
        if self.watermark_bytes == 0 || current_bytes < self.watermark_bytes {
            return false;
        }
        if last_flushed_size == 0 {
            return true;
        }
        let min_next = last_flushed_size.saturating_add((last_flushed_size / 4).max(1));
        current_bytes >= min_next
    }
}

/// Concise pre-compaction prompt asking Moss to persist today's key decisions and open
/// threads to `journal/` or distilled `MEMORY.md` and reply `NO_REPLY` / `[[silent]]`.
pub fn build_memory_flush_prompt(zh: bool) -> String {
    if zh {
        "压缩对话前的静默记忆落盘：请把今天的关键决策、待办线索和值得长期保留的结论写入 journal/ 或精炼更新到 MEMORY.md（上限 2200 字符）。若无新内容需要保存，直接回复 NO_REPLY [[silent]]（严禁向用户输出任何消息）。".to_string()
    } else {
        "Pre-compaction silent memory flush: persist today's key decisions, open threads, and durable takeaways to journal/ or distill into MEMORY.md (max 2200 chars). If nothing needs saving, reply NO_REPLY [[silent]] (do not message the user).".to_string()
    }
}

/// Returns `true` if `raw` is empty, `NO_REPLY` (including backtick/quote/punctuation
/// variants such as `` `NO_REPLY` ``, `NO_REPLY.`, `no_reply。`), `[[silent]]`, or a
/// combination thereof (case-insensitive), meaning zero outbound message should be emitted.
pub fn is_no_reply(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || crate::moss::markers::is_bare_no_reply(trimmed)
        || trimmed.eq_ignore_ascii_case("[[silent]]")
    {
        return true;
    }
    let stripped = strip_silent_markers(trimmed);
    let rest = stripped.trim();
    rest.is_empty() || crate::moss::markers::is_bare_no_reply(rest)
}

fn strip_silent_markers(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(open) = rest.find("[[") {
        let after = &rest[open + 2..];
        let Some(close) = after.find("]]") else {
            out.push_str(rest);
            return out;
        };
        let inner = after[..close].trim();
        if inner.eq_ignore_ascii_case("silent") {
            out.push_str(&rest[..open]);
        } else {
            out.push_str(&rest[..open + 2 + close + 2]);
        }
        rest = &after[close + 2..];
    }
    out.push_str(rest);
    out
}

/// Compute a lowercase 64-character SHA-256 hex digest of `input`.
pub fn sha256_hex(input: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input);
    hasher.finalize_hex()
}

/// Compute a deterministic SHA-256 hex digest over `tier1 + "\0" + tier2 + "\0" + tier3`.
fn compute_prefix_hash(tier1: &str, tier2: &str, tier3: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(tier1.as_bytes());
    hasher.update(&[0u8]);
    hasher.update(tier2.as_bytes());
    hasher.update(&[0u8]);
    hasher.update(tier3.as_bytes());
    hasher.finalize_hex()
}

/// Minimal zero-dependency FIPS 180-4 SHA-256 implementation for deterministic prompt-cache hashes.
struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bytes: u64,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];

    fn new() -> Self {
        Self {
            state: [
                0x6a09_e667,
                0xbb67_ae85,
                0x3c6e_f372,
                0xa54f_f53a,
                0x510e_527f,
                0x9b05_688c,
                0x1f83_d9ab,
                0x5be0_cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_bytes: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bytes = self.total_bytes.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        let (chunks, _) = block.as_chunks::<4>();
        for (dst, chunk) in w.iter_mut().zip(chunks) {
            *dst = u32::from_be_bytes(*chunk);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for (&k, &word) in Self::K.iter().zip(w.iter()) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k)
                .wrapping_add(word);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }

    fn finalize_hex(mut self) -> String {
        let total_bits = self.total_bytes.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..64] {
                *b = 0;
            }
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        for b in &mut self.buf[self.buf_len..56] {
            *b = 0;
        }
        self.buf[56..64].copy_from_slice(&total_bits.to_be_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = String::with_capacity(64);
        for word in self.state {
            use std::fmt::Write;
            let _ = write!(&mut out, "{word:08x}");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::Brain;

    #[test]
    fn curated_memory_enforces_char_limits_with_backpressure() {
        // Exact boundaries pass (including multibyte Unicode counted by chars, not bytes).
        let exact_memory = "记".repeat(MEMORY_MD_MAX_CHARS);
        assert!(validate_curated_memory(CuratedKind::MemoryMd, &exact_memory).is_ok());

        let exact_user = "a".repeat(USER_MD_MAX_CHARS);
        assert!(validate_curated_memory(CuratedKind::UserMd, &exact_user).is_ok());

        // Over-budget writes MUST error with explicit `actual / limit` backpressure (never truncate).
        let over_memory = "x".repeat(MEMORY_MD_MAX_CHARS + 1);
        let mem_err = validate_curated_memory(CuratedKind::MemoryMd, &over_memory)
            .unwrap_err()
            .to_string();
        assert!(
            mem_err.contains("2201 / 2200"),
            "expected explicit 2201 / 2200 backpressure message, got: {mem_err}"
        );
        assert!(
            mem_err.contains("MEMORY.md"),
            "expected MEMORY.md in error: {mem_err}"
        );

        let over_user = "y".repeat(USER_MD_MAX_CHARS + 5);
        let user_err = validate_curated_memory(CuratedKind::UserMd, &over_user)
            .unwrap_err()
            .to_string();
        assert!(
            user_err.contains("1380 / 1375"),
            "expected explicit 1380 / 1375 backpressure message, got: {user_err}"
        );
        assert!(
            user_err.contains("USER.md"),
            "expected USER.md in error: {user_err}"
        );

        // Empty / whitespace-only writes are cleanly rejected.
        assert!(validate_curated_memory(CuratedKind::MemoryMd, "").is_err());
        assert!(validate_curated_memory(CuratedKind::UserMd, "   \n\t  ").is_err());

        // Brain::write_curated_memory preserves existing file untouched when over-budget fails.
        let dir = tempfile::tempdir().unwrap();
        let brain = Brain::open(&dir.path().join("moss")).unwrap();
        brain.init().unwrap();
        brain
            .write_curated_memory(CuratedKind::MemoryMd, "Initial distilled facts.")
            .unwrap();
        assert!(brain
            .write_curated_memory(CuratedKind::MemoryMd, &over_memory)
            .is_err());
        assert_eq!(
            std::fs::read_to_string(brain.home().join("MEMORY.md")).unwrap(),
            "Initial distilled facts."
        );
    }

    #[test]
    fn frozen_snapshot_preserves_prefix_across_mid_session_writes() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        std::fs::create_dir_all(&home).unwrap();

        std::fs::write(home.join("SECURITY.md"), "Security rules v1\n").unwrap();
        std::fs::write(home.join("SOUL.md"), "Human voice v1\n").unwrap();
        std::fs::write(home.join("IDENTITY.md"), "Moss identity v1\n").unwrap();
        std::fs::write(home.join("AGENTS.md"), "Agent ops v1\n").unwrap();
        std::fs::write(home.join("MEMORY.md"), "Initial memory FACT_V1\n").unwrap();
        std::fs::write(home.join("USER.md"), "Owner prefs PREF_V1\n").unwrap();

        let owner = CallerScope::OwnerPrivate;
        let mut cache = FrozenSnapshotCache::new();
        let first = cache
            .freeze_or_get("owner:session-1", &home, &owner, None, None)
            .unwrap();

        assert!(first.tier1_stable.contains("Security rules v1"));
        assert!(first.tier1_stable.contains("Human voice v1"));
        assert!(first.tier1_stable.contains("Moss identity v1"));
        assert!(first.tier2_context.contains("Agent ops v1"));
        assert!(first.tier3_volatile.contains("FACT_V1"));
        assert!(first.tier3_volatile.contains("PREF_V1"));
        assert_eq!(first.prefix_hash.len(), 64);

        // Mutate MEMORY.md and USER.md on disk mid-session.
        std::fs::write(home.join("MEMORY.md"), "Updated memory FACT_V2\n").unwrap();
        std::fs::write(home.join("USER.md"), "Updated prefs PREF_V2\n").unwrap();

        // Cached snapshot MUST stay byte-for-byte identical to preserve Prompt Prefix Cache!
        let second = cache
            .freeze_or_get("owner:session-1", &home, &owner, None, None)
            .unwrap();
        assert_eq!(second, first);
        assert_eq!(second.prefix_hash, first.prefix_hash);
        assert!(second.tier3_volatile.contains("FACT_V1"));
        assert!(!second.tier3_volatile.contains("FACT_V2"));

        // Explicit invalidation (on /clear or /compact) picks up the new on-disk files.
        cache.invalidate("owner:session-1");
        let refreshed = cache
            .freeze_or_get("owner:session-1", &home, &owner, None, None)
            .unwrap();
        assert_ne!(refreshed.prefix_hash, first.prefix_hash);
        assert!(refreshed.tier3_volatile.contains("FACT_V2"));
        assert!(refreshed.tier3_volatile.contains("PREF_V2"));
    }

    #[test]
    fn non_owner_snapshot_physically_omits_memory_and_user_md() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        std::fs::create_dir_all(&home).unwrap();

        std::fs::write(home.join("SECURITY.md"), "Never leak private notes\n").unwrap();
        std::fs::write(home.join("SOUL.md"), "Concise colleague\n").unwrap();
        std::fs::write(home.join("CLAUDE.md"), "Claude instructions\n").unwrap();
        std::fs::write(home.join("MEMORY.md"), "OWNER_PRIVATE_MEMORY_SECRET_77\n").unwrap();
        std::fs::write(home.join("USER.md"), "OWNER_PRIVATE_USER_PASSPORT_88\n").unwrap();

        let meta = ChannelMeta {
            channel_id: "C0123456789".into(),
            name: "sre-ops".into(),
            topic: Some("Production deploys".into()),
            purpose: Some("Incident triage".into()),
            ..ChannelMeta::default()
        };
        let role = "---\nscope: channel:C0123456789\n---\n\nAct as concise SRE helper.\n";

        let ch_scope = CallerScope::Channel("C0123456789".into());
        let ch_snap = build_prompt_snapshot(&home, &ch_scope, Some(&meta), Some(role)).unwrap();

        assert!(ch_snap.tier1_stable.contains("Never leak private notes"));
        assert!(ch_snap.tier2_context.contains("Claude instructions"));
        assert!(ch_snap.tier2_context.contains("#sre-ops"));
        assert!(ch_snap.tier2_context.contains("Topic: Production deploys"));
        assert!(ch_snap.tier2_context.contains("Purpose: Incident triage"));
        assert!(ch_snap.tier2_context.contains("Act as concise SRE helper."));
        assert!(
            ch_snap.tier3_volatile.is_empty(),
            "channel snapshot MUST have strictly empty tier3_volatile, got: {}",
            ch_snap.tier3_volatile
        );
        let combined = ch_snap.render_combined();
        assert!(!combined.contains("OWNER_PRIVATE_MEMORY_SECRET_77"));
        assert!(!combined.contains("OWNER_PRIVATE_USER_PASSPORT_88"));

        // Shared scope also omits tier3_volatile AND channel-specific context.
        let shared_snap =
            build_prompt_snapshot(&home, &CallerScope::Shared, Some(&meta), Some(role)).unwrap();
        assert!(shared_snap.tier3_volatile.is_empty());
        assert!(!shared_snap.tier2_context.contains("#sre-ops"));
        assert!(!shared_snap.tier2_context.contains("Act as concise SRE"));

        // Even if MEMORY.md is swapped for a symlink, non-owner snapshot never reads it;
        // owner snapshot refuses symlinks fail-closed.
        let outside = dir.path().join("outside.txt");
        std::fs::write(&outside, "outside secret\n").unwrap();
        std::fs::remove_file(home.join("MEMORY.md")).unwrap();
        std::os::unix::fs::symlink(&outside, home.join("MEMORY.md")).unwrap();
        assert!(build_prompt_snapshot(&home, &ch_scope, None, None).is_ok());
        assert!(build_prompt_snapshot(&home, &CallerScope::OwnerPrivate, None, None).is_err());
    }

    #[test]
    fn frozen_snapshot_cache_isolates_by_caller_scope() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        std::fs::create_dir_all(&home).unwrap();

        std::fs::write(home.join("SECURITY.md"), "Zero trust\n").unwrap();
        std::fs::write(home.join("SOUL.md"), "Concise colleague\n").unwrap();
        std::fs::write(home.join("MEMORY.md"), "OWNER_TOP_SECRET_MEMORY\n").unwrap();
        std::fs::write(home.join("USER.md"), "OWNER_TOP_SECRET_USER\n").unwrap();

        let owner = CallerScope::OwnerPrivate;
        let ch1 = CallerScope::Channel("C0123456789".into());
        let shared = CallerScope::Shared;

        let mut cache = FrozenSnapshotCache::new();
        // Warm cache under OwnerPrivate with session key "shared-key".
        let owner_snap = cache
            .freeze_or_get("shared-key", &home, &owner, None, None)
            .unwrap();
        assert!(owner_snap
            .tier3_volatile
            .contains("OWNER_TOP_SECRET_MEMORY"));
        assert!(owner_snap.tier3_volatile.contains("OWNER_TOP_SECRET_USER"));

        // Reusing the exact same session_key under Channel or Shared MUST NOT return OwnerPrivate!
        let ch_snap = cache
            .freeze_or_get("shared-key", &home, &ch1, None, None)
            .unwrap();
        assert_eq!(ch_snap.scope, ch1.as_str());
        assert!(ch_snap.tier3_volatile.is_empty());
        assert!(!ch_snap.render_combined().contains("OWNER_TOP_SECRET"));

        let shared_snap = cache
            .freeze_or_get("shared-key", &home, &shared, None, None)
            .unwrap();
        assert_eq!(shared_snap.scope, shared.as_str());
        assert!(shared_snap.tier3_volatile.is_empty());
        assert!(!shared_snap.render_combined().contains("OWNER_TOP_SECRET"));
        assert_eq!(cache.len(), 3);

        // `get` is also scope-isolated.
        assert_eq!(cache.get("shared-key", &owner), Some(&owner_snap));
        assert_eq!(cache.get("shared-key", &ch1), Some(&ch_snap));
        assert_eq!(cache.get("shared-key", &shared), Some(&shared_snap));

        // `invalidate("shared-key")` clears all scope entries for that session key.
        cache.invalidate("shared-key");
        assert!(cache.is_empty());

        // Channel meta with empty channel_id is refused; cross-channel / owner-private role is refused.
        let empty_meta = ChannelMeta {
            channel_id: String::new(),
            name: "secret-channel".into(),
            topic: Some("Leaked topic".into()),
            ..ChannelMeta::default()
        };
        let other_ch_role = "---\nscope: channel:C0999999999\n---\nOther channel secret role.\n";
        let owner_role = "---\nscope: owner-private\n---\nOwner private role.\n";
        let valid_meta = ChannelMeta {
            channel_id: "C0123456789".into(),
            name: "ops".into(),
            ..ChannelMeta::default()
        };

        let snap_empty_meta =
            build_prompt_snapshot(&home, &ch1, Some(&empty_meta), Some("Untagged role")).unwrap();
        assert!(!snap_empty_meta.tier2_context.contains("secret-channel"));
        assert!(!snap_empty_meta.tier2_context.contains("Leaked topic"));
        assert!(!snap_empty_meta.tier2_context.contains("Untagged role"));

        let snap_cross_role =
            build_prompt_snapshot(&home, &ch1, Some(&valid_meta), Some(other_ch_role)).unwrap();
        assert!(snap_cross_role.tier2_context.contains("#ops"));
        assert!(!snap_cross_role
            .tier2_context
            .contains("Other channel secret role"));

        let snap_owner_role =
            build_prompt_snapshot(&home, &ch1, Some(&valid_meta), Some(owner_role)).unwrap();
        assert!(!snap_owner_role.tier2_context.contains("Owner private role"));
    }

    #[test]
    fn sha256_matches_nist_vectors_and_flush_helpers_work() {
        let mut h_empty = Sha256::new();
        h_empty.update(b"");
        assert_eq!(
            h_empty.finalize_hex(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        let mut h_abc = Sha256::new();
        h_abc.update(b"abc");
        assert_eq!(
            h_abc.finalize_hex(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        assert!(is_no_reply(""));
        assert!(is_no_reply("   \n "));
        assert!(is_no_reply("NO_REPLY"));
        assert!(is_no_reply("no_reply"));
        assert!(is_no_reply("[[silent]]"));
        assert!(is_no_reply("[[SILENT]]"));
        assert!(is_no_reply("NO_REPLY [[silent]]"));
        assert!(is_no_reply("[[silent]] NO_REPLY"));
        assert!(is_no_reply("`NO_REPLY`"));
        assert!(is_no_reply("NO_REPLY."));
        assert!(is_no_reply("no_reply。"));
        assert!(is_no_reply("\"NO_REPLY\"!"));
        assert!(is_no_reply("[[silent]] `NO_REPLY`。"));
        assert!(!is_no_reply("Saved to journal."));
        assert!(!is_no_reply("Never reply with NO_REPLY here."));
        assert!(!is_no_reply("[[buttons: Yes]]"));

        let policy = MemoryFlushPolicy::new(1_000);
        assert!(!policy.should_flush_watermark(999, 0));
        assert!(policy.should_flush_watermark(1_000, 0));
        assert!(!policy.should_flush_watermark(1_249, 1_000));
        assert!(policy.should_flush_watermark(1_250, 1_000));
        assert!(!MemoryFlushPolicy::new(0).should_flush_watermark(10_000, 0));

        assert!(build_memory_flush_prompt(false).contains("NO_REPLY"));
        assert!(build_memory_flush_prompt(true).contains("NO_REPLY"));
    }
}
