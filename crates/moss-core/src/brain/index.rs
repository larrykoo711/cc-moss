//! SQLite FTS5 index (`<home>/brain.db`) with hard SQL-level scope isolation.

use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OpenFlags, TransactionBehavior};
use serde::{Deserialize, Serialize};

use super::contacts::split_contact_for_index;
use super::scope::{
    effective_scope, infer_title, parse_frontmatter, CallerScope, DocScope, Pillar,
};
use super::{check_not_symlink, ensure_real_dir_inside};

/// Current `brain.db` schema version (`PRAGMA user_version`).
pub const SCHEMA_VERSION: i64 = 1;

/// Half-life (in days) for FTS5 episodic memory temporal decay (`0.5^(age / 30)`).
pub const DECAY_HALF_LIFE_DAYS: f64 = 30.0;

/// Minimum decay factor floor for episodic pillars (`journal`, `threads`, `decisions`,
/// `memory`, `contacts`, `channels`).
pub const DECAY_FLOOR: f64 = 0.15;

/// Minimum decay factor floor for evergreen reference pillars (`persona`, `knowledge`).
pub const EVERGREEN_DECAY_FLOOR: f64 = 0.50;

/// Compute the 30-day half-life temporal decay weight `0.5^(age_days / half_life_days)`
/// clamped to `[floor, 1.0]`. Returns `1.0` when `mtime_ns <= 0`, `now_ms <= mtime_ms`,
/// or `floor` / `half_life_days` is non-finite or non-positive.
pub fn temporal_decay_factor(mtime_ns: i64, now_ms: i64, half_life_days: f64, floor: f64) -> f64 {
    if !floor.is_finite() || !half_life_days.is_finite() || half_life_days <= 0.0 || mtime_ns <= 0 {
        return 1.0;
    }
    let clamped_floor = floor.clamp(0.0, 1.0);
    let mtime_ms = mtime_ns / 1_000_000;
    if now_ms <= mtime_ms {
        return 1.0;
    }
    let age_days = (now_ms - mtime_ms) as f64 / 86_400_000.0;
    0.5_f64
        .powf(age_days / half_life_days)
        .clamp(clamped_floor, 1.0)
}

fn decay_floor_for_pillar(pillar: &str) -> f64 {
    match pillar {
        "persona" | "knowledge" => EVERGREEN_DECAY_FLOOR,
        _ => DECAY_FLOOR,
    }
}

fn apply_temporal_decay(raw_score: f64, pillar: &str, mtime_ns: i64, now_ms: i64) -> f64 {
    let floor = decay_floor_for_pillar(pillar);
    let factor = temporal_decay_factor(mtime_ns, now_ms, DECAY_HALF_LIFE_DAYS, floor);
    if raw_score < 0.0 {
        raw_score * factor
    } else {
        raw_score / factor.max(0.01)
    }
}

/// `<home>/brain.db`.
pub fn db_path(home: &Path) -> PathBuf {
    home.join("brain.db")
}

/// Summary returned by [`BrainIndex::reindex`].
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReindexReport {
    pub schema: u32,
    pub indexed: usize,
    pub unchanged: usize,
    pub removed: usize,
    pub total: usize,
}

/// One ranked search hit returned by [`BrainIndex::recall`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecallHit {
    pub rel_path: String,
    pub pillar: String,
    pub scope: String,
    pub title: String,
    pub snippet: String,
    pub score: f64,
}

/// High-level brain health and document count snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrainStatus {
    pub schema: u32,
    pub home: String,
    pub db_path: String,
    pub db_size_bytes: u64,
    pub indexed_docs: usize,
    pub persona_count: usize,
    pub role_count: usize,
    pub decision_count: usize,
    pub journal_count: usize,
    pub thread_count: usize,
    pub memory_count: usize,
    pub kb_count: usize,
    pub contact_count: usize,
    #[serde(default)]
    pub channel_count: usize,
}

struct PreparedDoc {
    doc_key: String,
    rel_path: String,
    pillar: &'static str,
    scope: String,
    title: String,
    tags: String,
    body: String,
    mtime_ns: i64,
    size: i64,
    content_hash: String,
}

/// Handle to `<home>/brain.db`.
pub struct BrainIndex {
    conn: Connection,
}

impl BrainIndex {
    /// Open or create `<home>/brain.db` (owner-only `0600`, WAL, FTS5 `unicode61`).
    /// Never follows a symlink at `home` or `brain.db`.
    pub fn open(home: &Path) -> Result<Self> {
        ensure_real_dir_inside(home, Path::new(""))?;
        let path = db_path(home);
        check_not_symlink(&path)?;
        if std::fs::symlink_metadata(&path).is_err() {
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .custom_flags(libc::O_NOFOLLOW)
                .mode(0o600)
                .open(&path)
            {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    check_not_symlink(&path)?;
                    let meta = std::fs::symlink_metadata(&path)
                        .with_context(|| format!("cannot inspect {}", path.display()))?;
                    if !meta.file_type().is_file() {
                        bail!("{} is not a regular file", path.display());
                    }
                }
                Err(e) => {
                    return Err(e).with_context(|| format!("cannot create {}", path.display()));
                }
            }
        }
        let conn =
            Connection::open(&path).with_context(|| format!("cannot open {}", path.display()))?;
        conn.busy_timeout(Duration::from_secs(2))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init_conn(conn)
    }

    /// Open an existing `<home>/brain.db` strictly read-only (`SQLITE_OPEN_READ_ONLY`),
    /// never creating, writing, or reindexing anything. Never follows a symlink.
    pub fn open_readonly(home: &Path) -> Result<Self> {
        check_not_symlink(home)?;
        let path = db_path(home);
        check_not_symlink(&path)?;
        let meta = std::fs::symlink_metadata(&path)
            .with_context(|| format!("brain index not found at {}", path.display()))?;
        if !meta.file_type().is_file() {
            bail!("{} is not a regular file", path.display());
        }
        let conn = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("cannot open {} read-only", path.display()))?;
        conn.busy_timeout(Duration::from_secs(2))?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version != SCHEMA_VERSION {
            bail!("unexpected brain.db schema version {version} (expected {SCHEMA_VERSION})");
        }
        Ok(Self { conn })
    }

    /// Export a physically isolated, scope-filtered SQLite FTS5 snapshot from
    /// `<main_home>/brain.db` into `<target_home>/brain.db`.
    ///
    /// - Reindexes `<main_home>` if it exists so the snapshot is fresh.
    /// - Opens `<main_home>/brain.db` read-only and copies ONLY rows permitted by
    ///   `scope.allows(...)` (zero `owner-private` rows, zero contact `#private`
    ///   rows, zero other-channel rows for channel/shared scopes).
    /// - Uses rollback (`DELETE`) journal mode in a `0o600` `O_NOFOLLOW` temp DB
    ///   and atomically renames into `<target_home>/brain.db` (removing any stale
    ///   `-wal`/`-shm`) so sandboxed workers can query it strictly read-only.
    pub fn export_scoped_db(
        main_home: &Path,
        target_home: &Path,
        scope: &CallerScope,
    ) -> Result<usize> {
        check_not_symlink(main_home)?;
        let main_meta = std::fs::symlink_metadata(main_home)
            .with_context(|| format!("main brain home not found at {}", main_home.display()))?;
        if !main_meta.file_type().is_dir() {
            bail!("{} is not a directory", main_home.display());
        }
        ensure_real_dir_inside(target_home, Path::new(""))?;

        // Ensure `<main_home>/brain.db` is incrementally up to date before snapshotting.
        {
            let mut src_rw = BrainIndex::open(main_home)?;
            src_rw.reindex(main_home)?;
            let _ = src_rw
                .conn
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        }

        let src_path = db_path(main_home);
        check_not_symlink(&src_path)?;
        let src = Connection::open_with_flags(
            &src_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("cannot open {} read-only", src_path.display()))?;
        src.busy_timeout(Duration::from_secs(2))?;

        let target_db = db_path(target_home);
        check_not_symlink(&target_db)?;
        let seq = super::TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_path = target_home.join(format!("brain.db.{}.{}.tmp", std::process::id(), seq));
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(&tmp_path)
            .with_context(|| format!("cannot create temp scoped db {}", tmp_path.display()))?;

        let build_result: Result<usize> = (|| {
            let mut dst = Connection::open(&tmp_path)
                .with_context(|| format!("cannot open temp scoped db {}", tmp_path.display()))?;
            dst.busy_timeout(Duration::from_secs(2))?;
            dst.pragma_update(None, "journal_mode", "DELETE")?;
            dst.pragma_update(None, "secure_delete", "ON")?;

            let tx = dst.transaction_with_behavior(TransactionBehavior::Immediate)?;
            build_schema(&tx)?;
            tx.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES ('exported_scope', ?1)",
                [scope.as_str()],
            )?;

            let mut ins_doc = tx.prepare(
                "INSERT INTO docs
                 (doc_key, rel_path, pillar, scope, title, tags, mtime_ns, size, content_hash)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            let mut ins_fts = tx.prepare(
                "INSERT INTO docs_fts (doc_key, title, tags, body) VALUES (?1, ?2, ?3, ?4)",
            )?;

            let mut copied = 0usize;
            let mut copy_row = |r: &rusqlite::Row<'_>| -> Result<()> {
                let doc_key: String = r.get(0)?;
                let rel_path: String = r.get(1)?;
                let pillar: String = r.get(2)?;
                let row_scope: String = r.get(3)?;
                let title: String = r.get(4)?;
                let tags: String = r.get(5)?;
                let mtime_ns: i64 = r.get(6)?;
                let size: i64 = r.get(7)?;
                let content_hash: String = r.get(8)?;
                let body: String = r.get(9)?;

                let Ok(parsed_scope) = DocScope::parse(&row_scope) else {
                    return Ok(());
                };
                if !scope.allows(&parsed_scope) {
                    return Ok(());
                }
                if !scope.is_owner()
                    && (doc_key.ends_with("#private")
                        || rel_path.eq_ignore_ascii_case("USER.md")
                        || rel_path.eq_ignore_ascii_case("MEMORY.md"))
                {
                    return Ok(());
                }

                ins_doc.execute(params![
                    doc_key,
                    rel_path,
                    pillar,
                    row_scope,
                    title,
                    tags,
                    mtime_ns,
                    size,
                    content_hash,
                ])?;
                ins_fts.execute(params![doc_key, title, tags, body])?;
                copied += 1;
                Ok(())
            };

            match scope {
                CallerScope::OwnerPrivate => {
                    let mut stmt = src.prepare(
                        "SELECT d.doc_key, d.rel_path, d.pillar, d.scope, d.title, d.tags,
                                d.mtime_ns, d.size, d.content_hash, f.body
                         FROM docs d
                         JOIN docs_fts f ON f.doc_key = d.doc_key
                         ORDER BY d.doc_key ASC",
                    )?;
                    let mut rows = stmt.query([])?;
                    while let Some(r) = rows.next()? {
                        copy_row(r)?;
                    }
                }
                CallerScope::Channel(cid) => {
                    let ch_scope = format!("channel:{cid}");
                    let mut stmt = src.prepare(
                        "SELECT d.doc_key, d.rel_path, d.pillar, d.scope, d.title, d.tags,
                                d.mtime_ns, d.size, d.content_hash, f.body
                         FROM docs d
                         JOIN docs_fts f ON f.doc_key = d.doc_key
                         WHERE d.scope IN ('shared', ?1)
                         ORDER BY d.doc_key ASC",
                    )?;
                    let mut rows = stmt.query(params![ch_scope])?;
                    while let Some(r) = rows.next()? {
                        copy_row(r)?;
                    }
                }
                CallerScope::Shared => {
                    let mut stmt = src.prepare(
                        "SELECT d.doc_key, d.rel_path, d.pillar, d.scope, d.title, d.tags,
                                d.mtime_ns, d.size, d.content_hash, f.body
                         FROM docs d
                         JOIN docs_fts f ON f.doc_key = d.doc_key
                         WHERE d.scope = 'shared'
                         ORDER BY d.doc_key ASC",
                    )?;
                    let mut rows = stmt.query([])?;
                    while let Some(r) = rows.next()? {
                        copy_row(r)?;
                    }
                }
            }

            drop(ins_doc);
            drop(ins_fts);
            tx.commit()?;
            Ok(copied)
        })();

        let copied = match build_result {
            Ok(n) => n,
            Err(e) => {
                let _ = std::fs::remove_file(&tmp_path);
                let _ = std::fs::remove_file(format!("{}-journal", tmp_path.display()));
                return Err(e);
            }
        };

        let wal = target_home.join("brain.db-wal");
        let shm = target_home.join("brain.db-shm");
        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(&shm);
        if let Err(e) = std::fs::rename(&tmp_path, &target_db) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(e).with_context(|| {
                format!(
                    "cannot atomically install scoped brain db {}",
                    target_db.display()
                )
            });
        }
        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(&shm);
        Ok(copied)
    }

    fn init_conn(mut conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "secure_delete", "ON")?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version != SCHEMA_VERSION {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let recheck: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            if recheck != SCHEMA_VERSION {
                build_schema(&tx)?;
            }
            tx.commit()?;
        }
        Ok(Self { conn })
    }

    /// Incrementally scan all 4 pillars + core persona files in `home`, updating
    /// changed/added entries and pruning deleted ones.
    pub fn reindex(&mut self, home: &Path) -> Result<ReindexReport> {
        check_not_symlink(home)?;
        let prepared = collect_documents(home)?;

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let mut existing: HashMap<String, (i64, i64, String, String)> = HashMap::new();
        {
            let mut stmt =
                tx.prepare("SELECT doc_key, mtime_ns, size, content_hash, scope FROM docs")?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                existing.insert(
                    r.get::<_, String>(0)?,
                    (
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                    ),
                );
            }
        }

        let mut seen_keys: HashSet<String> = HashSet::with_capacity(prepared.len());
        let mut indexed = 0usize;
        let mut unchanged = 0usize;

        {
            let mut del_fts = tx.prepare_cached("DELETE FROM docs_fts WHERE doc_key = ?1")?;
            let mut ins_fts = tx.prepare_cached(
                "INSERT INTO docs_fts (doc_key, title, tags, body) VALUES (?1, ?2, ?3, ?4)",
            )?;
            let mut upsert_doc = tx.prepare_cached(
                "INSERT OR REPLACE INTO docs
                 (doc_key, rel_path, pillar, scope, title, tags, mtime_ns, size, content_hash)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;

            for doc in &prepared {
                seen_keys.insert(doc.doc_key.clone());
                let is_same = existing.get(&doc.doc_key).is_some_and(|(m, sz, h, sc)| {
                    *m == doc.mtime_ns
                        && *sz == doc.size
                        && *h == doc.content_hash
                        && *sc == doc.scope
                });
                if is_same {
                    unchanged += 1;
                    continue;
                }
                del_fts.execute([&doc.doc_key])?;
                ins_fts.execute(params![doc.doc_key, doc.title, doc.tags, doc.body])?;
                upsert_doc.execute(params![
                    doc.doc_key,
                    doc.rel_path,
                    doc.pillar,
                    doc.scope,
                    doc.title,
                    doc.tags,
                    doc.mtime_ns,
                    doc.size,
                    doc.content_hash,
                ])?;
                indexed += 1;
            }
        }

        let mut removed = 0usize;
        {
            let mut del_fts = tx.prepare_cached("DELETE FROM docs_fts WHERE doc_key = ?1")?;
            let mut del_doc = tx.prepare_cached("DELETE FROM docs WHERE doc_key = ?1")?;
            for old_key in existing.keys() {
                if !seen_keys.contains(old_key) {
                    del_fts.execute([old_key])?;
                    del_doc.execute([old_key])?;
                    removed += 1;
                }
            }
        }

        tx.commit()?;

        if removed > 0 {
            let _ = self
                .conn
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        }

        let total = indexed + unchanged;
        Ok(ReindexReport {
            schema: 1,
            indexed,
            unchanged,
            removed,
            total,
        })
    }

    /// Ranked FTS5 recall with HARD SQL-level scope isolation and 30-day temporal decay.
    ///
    /// - `CallerScope::OwnerPrivate`: sees all scopes (`owner-private`, `shared`, `channel:*`).
    /// - `CallerScope::Channel(cid)`: SQL `WHERE d.scope IN ('shared', 'channel:<cid>')` —
    ///   NEVER matches or returns `owner-private`, another channel, or contact `#private` entries.
    pub fn recall(
        &self,
        query: &str,
        caller_scope: &CallerScope,
        limit: usize,
    ) -> Result<Vec<RecallHit>> {
        self.recall_at(query, caller_scope, limit, crate::slot::now_ms())
    }

    /// Ranked FTS5 recall evaluated at an explicit `now_ms` timestamp for deterministic
    /// 30-day half-life temporal decay weighting.
    pub fn recall_at(
        &self,
        query: &str,
        caller_scope: &CallerScope,
        limit: usize,
        now_ms: i64,
    ) -> Result<Vec<RecallHit>> {
        let trimmed = query.trim();
        if trimmed.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }

        let mut hits = if let Some(fts_q) = build_fts_query(trimmed) {
            self.recall_fts(&fts_q, caller_scope, limit, now_ms)?
        } else {
            return Ok(Vec::new());
        };

        // For non-ASCII substring queries (e.g. Chinese phrase inside an unspaced
        // sentence where unicode61 indexed the whole run as a single token), fall
        // back to a scope-isolated LIKE scan so recall still succeeds.
        if hits.is_empty() && !trimmed.is_ascii() {
            hits = self.recall_like_fallback(trimmed, caller_scope, limit, now_ms)?;
        }

        // Defense-in-depth: re-verify every hit against caller_scope and owner-only files.
        hits.retain(|h| {
            if !caller_scope.is_owner()
                && (h.rel_path.eq_ignore_ascii_case("MEMORY.md")
                    || h.rel_path.eq_ignore_ascii_case("USER.md"))
            {
                return false;
            }
            DocScope::parse(&h.scope).is_ok_and(|ds| caller_scope.allows(&ds))
        });
        Ok(hits)
    }

    fn recall_fts(
        &self,
        fts_query: &str,
        caller_scope: &CallerScope,
        limit: usize,
        now_ms: i64,
    ) -> Result<Vec<RecallHit>> {
        let candidate_limit = i64::try_from(limit.saturating_mul(4).clamp(40, 200)).unwrap_or(200);
        let mut out = Vec::new();
        match caller_scope {
            CallerScope::OwnerPrivate => {
                let mut stmt = self.conn.prepare(
                    "SELECT d.rel_path, d.pillar, d.scope, d.title,
                            snippet(docs_fts, 3, '[', ']', '...', 24) AS snip,
                            bm25(docs_fts) AS score,
                            d.mtime_ns
                     FROM docs_fts
                     JOIN docs d ON d.doc_key = docs_fts.doc_key
                     WHERE docs_fts MATCH ?1
                     ORDER BY score ASC, d.rel_path ASC
                     LIMIT ?2",
                )?;
                let mut rows = stmt.query(params![fts_query, candidate_limit])?;
                while let Some(r) = rows.next()? {
                    out.push(row_to_hit(r, now_ms)?);
                }
            }
            CallerScope::Channel(cid) => {
                let ch_scope = format!("channel:{cid}");
                let mut stmt = self.conn.prepare(
                    "SELECT d.rel_path, d.pillar, d.scope, d.title,
                            snippet(docs_fts, 3, '[', ']', '...', 24) AS snip,
                            bm25(docs_fts) AS score,
                            d.mtime_ns
                     FROM docs_fts
                     JOIN docs d ON d.doc_key = docs_fts.doc_key
                     WHERE docs_fts MATCH ?1
                       AND d.scope IN ('shared', ?2)
                     ORDER BY score ASC, d.rel_path ASC
                     LIMIT ?3",
                )?;
                let mut rows = stmt.query(params![fts_query, ch_scope, candidate_limit])?;
                while let Some(r) = rows.next()? {
                    out.push(row_to_hit(r, now_ms)?);
                }
            }
            CallerScope::Shared => {
                let mut stmt = self.conn.prepare(
                    "SELECT d.rel_path, d.pillar, d.scope, d.title,
                            snippet(docs_fts, 3, '[', ']', '...', 24) AS snip,
                            bm25(docs_fts) AS score,
                            d.mtime_ns
                     FROM docs_fts
                     JOIN docs d ON d.doc_key = docs_fts.doc_key
                     WHERE docs_fts MATCH ?1
                       AND d.scope = 'shared'
                     ORDER BY score ASC, d.rel_path ASC
                     LIMIT ?2",
                )?;
                let mut rows = stmt.query(params![fts_query, candidate_limit])?;
                while let Some(r) = rows.next()? {
                    out.push(row_to_hit(r, now_ms)?);
                }
            }
        }
        out.sort_by(|a, b| {
            a.score
                .total_cmp(&b.score)
                .then_with(|| a.rel_path.cmp(&b.rel_path))
        });
        out.truncate(limit);
        Ok(out)
    }

    fn recall_like_fallback(
        &self,
        raw_query: &str,
        caller_scope: &CallerScope,
        limit: usize,
        now_ms: i64,
    ) -> Result<Vec<RecallHit>> {
        let pattern = format!("%{}%", escape_like(raw_query));
        let candidate_limit = i64::try_from(limit.saturating_mul(4).clamp(40, 200)).unwrap_or(200);
        let mut out = Vec::new();
        let mut push_like_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<()> {
            let rel_path: String = r.get(0)?;
            let pillar: String = r.get(1)?;
            let scope: String = r.get(2)?;
            let title: String = r.get(3)?;
            let body: String = r.get(4)?;
            let mtime_ns: i64 = r.get(5)?;
            let snip = crate::search::snippet(&body, raw_query)
                .unwrap_or_else(|| truncate_chars(&body, 140));
            let score = apply_temporal_decay(-1.0, &pillar, mtime_ns, now_ms);
            out.push(RecallHit {
                rel_path,
                pillar,
                scope,
                title,
                snippet: snip,
                score,
            });
            Ok(())
        };
        match caller_scope {
            CallerScope::OwnerPrivate => {
                let mut stmt = self.conn.prepare(
                    "SELECT d.rel_path, d.pillar, d.scope, d.title, f.body, d.mtime_ns
                     FROM docs_fts f
                     JOIN docs d ON d.doc_key = f.doc_key
                     WHERE f.body LIKE ?1 ESCAPE '\\'
                        OR f.title LIKE ?1 ESCAPE '\\'
                        OR f.tags LIKE ?1 ESCAPE '\\'
                     ORDER BY d.mtime_ns DESC, d.rel_path ASC
                     LIMIT ?2",
                )?;
                let mut rows = stmt.query(params![pattern, candidate_limit])?;
                while let Some(r) = rows.next()? {
                    push_like_row(r)?;
                }
            }
            CallerScope::Channel(cid) => {
                let ch_scope = format!("channel:{cid}");
                let mut stmt = self.conn.prepare(
                    "SELECT d.rel_path, d.pillar, d.scope, d.title, f.body, d.mtime_ns
                     FROM docs_fts f
                     JOIN docs d ON d.doc_key = f.doc_key
                     WHERE d.scope IN ('shared', ?2)
                       AND (f.body LIKE ?1 ESCAPE '\\'
                            OR f.title LIKE ?1 ESCAPE '\\'
                            OR f.tags LIKE ?1 ESCAPE '\\')
                     ORDER BY d.mtime_ns DESC, d.rel_path ASC
                     LIMIT ?3",
                )?;
                let mut rows = stmt.query(params![pattern, ch_scope, candidate_limit])?;
                while let Some(r) = rows.next()? {
                    push_like_row(r)?;
                }
            }
            CallerScope::Shared => {
                let mut stmt = self.conn.prepare(
                    "SELECT d.rel_path, d.pillar, d.scope, d.title, f.body, d.mtime_ns
                     FROM docs_fts f
                     JOIN docs d ON d.doc_key = f.doc_key
                     WHERE d.scope = 'shared'
                       AND (f.body LIKE ?1 ESCAPE '\\'
                            OR f.title LIKE ?1 ESCAPE '\\'
                            OR f.tags LIKE ?1 ESCAPE '\\')
                     ORDER BY d.mtime_ns DESC, d.rel_path ASC
                     LIMIT ?2",
                )?;
                let mut rows = stmt.query(params![pattern, candidate_limit])?;
                while let Some(r) = rows.next()? {
                    push_like_row(r)?;
                }
            }
        }
        out.sort_by(|a, b| {
            a.score
                .total_cmp(&b.score)
                .then_with(|| a.rel_path.cmp(&b.rel_path))
        });
        out.truncate(limit);
        Ok(out)
    }

    /// Count currently indexed rows in `docs`.
    pub fn indexed_doc_count(&self) -> Result<usize> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM docs", [], |r| r.get(0))?;
        Ok(usize::try_from(count).unwrap_or(0))
    }
}

/// Compute a full [`BrainStatus`] snapshot for `home`.
pub fn compute_status(home: &Path) -> Result<BrainStatus> {
    let db = db_path(home);
    let (db_size_bytes, indexed_docs) = match std::fs::symlink_metadata(&db) {
        Ok(meta) if meta.file_type().is_file() => {
            let count = BrainIndex::open_readonly(home)
                .and_then(|idx| idx.indexed_doc_count())
                .unwrap_or(0);
            (meta.len(), count)
        }
        _ => (0, 0),
    };

    let persona_count = ["IDENTITY.md", "SOUL.md", "USER.md"]
        .iter()
        .filter(|name| {
            std::fs::symlink_metadata(home.join(name)).is_ok_and(|m| m.file_type().is_file())
        })
        .count();

    let role_count = count_md_files(&home.join("roles"), false);
    let decision_count = count_md_files(&home.join("decisions"), false);
    let journal_count = count_md_files(&home.join("journal"), false);
    let thread_count = count_thread_files(&home.join("threads"));
    let memory_count = count_md_files(&home.join("memory"), false);
    let kb_count = count_md_files(&home.join("knowledge"), true);
    let contact_count = count_md_files(&home.join("contacts"), true);
    let channel_count = count_md_files(&home.join("channels"), false);

    Ok(BrainStatus {
        schema: 1,
        home: home.to_string_lossy().into_owned(),
        db_path: db.to_string_lossy().into_owned(),
        db_size_bytes,
        indexed_docs,
        persona_count,
        role_count,
        decision_count,
        journal_count,
        thread_count,
        memory_count,
        kb_count,
        contact_count,
        channel_count,
    })
}

fn build_schema(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute_batch(
        "DROP TABLE IF EXISTS docs_fts;
         DROP TABLE IF EXISTS docs;
         DROP TABLE IF EXISTS meta;
         CREATE TABLE meta (
             key TEXT PRIMARY KEY,
             value TEXT NOT NULL
         );
         CREATE TABLE docs (
             doc_key TEXT PRIMARY KEY,
             rel_path TEXT NOT NULL,
             pillar TEXT NOT NULL,
             scope TEXT NOT NULL,
             title TEXT NOT NULL,
             tags TEXT NOT NULL,
             mtime_ns INTEGER NOT NULL,
             size INTEGER NOT NULL,
             content_hash TEXT NOT NULL
         );
         CREATE INDEX idx_docs_scope ON docs(scope);
         CREATE INDEX idx_docs_rel_path ON docs(rel_path);
         CREATE VIRTUAL TABLE docs_fts USING fts5(
             doc_key UNINDEXED,
             title,
             tags,
             body,
             tokenize='unicode61'
         );
         INSERT INTO docs_fts(docs_fts, rank) VALUES ('secure-delete', 1);",
    )?;
    tx.execute(
        "INSERT OR REPLACE INTO meta (key, value) VALUES ('schema_version', ?1)",
        [SCHEMA_VERSION.to_string()],
    )?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)
}

fn row_to_hit(r: &rusqlite::Row<'_>, now_ms: i64) -> rusqlite::Result<RecallHit> {
    let rel_path: String = r.get(0)?;
    let pillar: String = r.get(1)?;
    let scope: String = r.get(2)?;
    let title: String = r.get(3)?;
    let snippet = r.get::<_, Option<String>>(4)?.unwrap_or_default();
    let raw_score: f64 = r.get(5)?;
    let mtime_ns: i64 = r.get(6)?;
    let score = apply_temporal_decay(raw_score, &pillar, mtime_ns, now_ms);
    Ok(RecallHit {
        rel_path,
        pillar,
        scope,
        title,
        snippet,
        score,
    })
}

/// Sanitize arbitrary user/agent text into a safe FTS5 MATCH expression.
/// Returns `None` if no searchable tokens remain.
pub(crate) fn build_fts_query(raw: &str) -> Option<String> {
    let tokens: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .take(32)
        .map(|t| format!("\"{}\"*", t.replace('"', "\"\"")))
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" "))
    }
}

fn escape_like(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn truncate_chars(s: &str, max: usize) -> String {
    let flat: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > max {
        flat.chars().take(max).collect::<String>() + "..."
    } else {
        flat
    }
}

fn collect_documents(home: &Path) -> Result<Vec<PreparedDoc>> {
    let mut rel_files: Vec<String> = Vec::new();

    for top in ["IDENTITY.md", "SOUL.md", "USER.md", "MEMORY.md"] {
        let p = home.join(top);
        if std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_file()) {
            rel_files.push(top.to_string());
        }
    }

    for (dir, skip_index) in [
        ("roles", false),
        ("channels", false),
        ("decisions", false),
        ("journal", false),
        ("memory", false),
        ("knowledge", true),
        ("contacts", true),
    ] {
        collect_md_in_dir(home, dir, skip_index, &mut rel_files)?;
    }

    collect_thread_files_rel(home, &mut rel_files)?;
    rel_files.sort();

    let mut out = Vec::new();
    for rel in rel_files {
        let full = home.join(&rel);
        let Ok((text, mtime_ns, size)) = read_regular_file_with_meta(&full) else {
            continue;
        };
        let hash = fnv1a_hex(text.as_bytes());
        let is_curated_memory = rel.eq_ignore_ascii_case("MEMORY.md");
        let pillar = if is_curated_memory {
            Pillar::Memory
        } else {
            Pillar::from_rel_path(&rel)
        };

        if pillar == Pillar::Contacts {
            let parts = split_contact_for_index(&rel, &text);
            out.push(PreparedDoc {
                doc_key: format!("{rel}#public"),
                rel_path: rel.clone(),
                pillar: pillar.as_str(),
                scope: parts.public_scope.as_str(),
                title: parts.title.clone(),
                tags: String::new(),
                body: parts.public_body,
                mtime_ns,
                size,
                content_hash: hash.clone(),
            });
            if let Some(priv_body) = parts.private_body {
                out.push(PreparedDoc {
                    doc_key: format!("{rel}#private"),
                    rel_path: rel,
                    pillar: pillar.as_str(),
                    scope: DocScope::OwnerPrivate.as_str(),
                    title: format!("{} (Private Notes)", parts.title),
                    tags: String::new(),
                    body: priv_body,
                    mtime_ns,
                    size,
                    content_hash: hash,
                });
            }
        } else {
            let (fm, body) = parse_frontmatter(&text);
            let scope = if is_curated_memory {
                DocScope::OwnerPrivate
            } else {
                effective_scope(&rel, &fm)
            };
            let title = infer_title(&rel, &fm, body);
            let tags = fm.tags.join(", ");
            out.push(PreparedDoc {
                doc_key: rel.clone(),
                rel_path: rel,
                pillar: pillar.as_str(),
                scope: scope.as_str(),
                title,
                tags,
                body: body.trim().to_string(),
                mtime_ns,
                size,
                content_hash: hash,
            });
        }
    }

    Ok(out)
}

fn collect_md_in_dir(
    home: &Path,
    sub: &str,
    skip_index: bool,
    out: &mut Vec<String>,
) -> Result<()> {
    let dir = home.join(sub);
    let Ok(meta) = std::fs::symlink_metadata(&dir) else {
        return Ok(());
    };
    if !meta.file_type().is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(&dir)? {
        let entry = entry?;
        let path = entry.path();
        let Ok(m) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !m.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".md") || name.starts_with('.') {
            continue;
        }
        if skip_index && name.eq_ignore_ascii_case("INDEX.md") {
            continue;
        }
        out.push(format!("{sub}/{name}"));
    }
    Ok(())
}

fn collect_thread_files_rel(home: &Path, out: &mut Vec<String>) -> Result<()> {
    let dir = home.join("threads");
    let Ok(meta) = std::fs::symlink_metadata(&dir) else {
        return Ok(());
    };
    if !meta.file_type().is_dir() {
        return Ok(());
    }
    for ch_entry in std::fs::read_dir(&dir)? {
        let ch_entry = ch_entry?;
        let ch_path = ch_entry.path();
        let Ok(ch_meta) = std::fs::symlink_metadata(&ch_path) else {
            continue;
        };
        if !ch_meta.file_type().is_dir() {
            continue;
        }
        let ch_name = ch_entry.file_name().to_string_lossy().into_owned();
        if ch_name.starts_with('.') {
            continue;
        }
        for file_entry in std::fs::read_dir(&ch_path)? {
            let file_entry = file_entry?;
            let f_path = file_entry.path();
            let Ok(f_meta) = std::fs::symlink_metadata(&f_path) else {
                continue;
            };
            if !f_meta.file_type().is_file() {
                continue;
            }
            let fname = file_entry.file_name().to_string_lossy().into_owned();
            if !fname.ends_with(".md") || fname.starts_with('.') {
                continue;
            }
            out.push(format!("threads/{ch_name}/{fname}"));
        }
    }
    Ok(())
}

fn read_regular_file_with_meta(path: &Path) -> Result<(String, i64, i64)> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        bail!("{} is not a regular file", path.display());
    }
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let size = i64::try_from(meta.len()).unwrap_or(i64::MAX);
    let mut raw = Vec::new();
    file.take((super::MAX_BRAIN_FILE_BYTES as u64) + 1)
        .read_to_end(&mut raw)?;
    if raw.len() > super::MAX_BRAIN_FILE_BYTES {
        bail!(
            "{} exceeds maximum brain document size ({} bytes)",
            path.display(),
            super::MAX_BRAIN_FILE_BYTES
        );
    }
    let text = String::from_utf8(raw)?;
    Ok((text, mtime_ns, size))
}

fn count_md_files(dir: &Path, skip_index: bool) -> usize {
    let Ok(meta) = std::fs::symlink_metadata(dir) else {
        return 0;
    };
    if !meta.file_type().is_dir() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| {
            let path = e.path();
            let is_file = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file());
            if !is_file {
                return false;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            name.ends_with(".md")
                && !name.starts_with('.')
                && !(skip_index && name.eq_ignore_ascii_case("INDEX.md"))
        })
        .count()
}

fn count_thread_files(dir: &Path) -> usize {
    let Ok(meta) = std::fs::symlink_metadata(dir) else {
        return 0;
    };
    if !meta.file_type().is_dir() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|ch| {
            let p = ch.path();
            if std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_dir()) {
                count_md_files(&p, false)
            } else {
                0
            }
        })
        .sum()
}

fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::{Brain, ContactUpdate};

    #[test]
    fn export_scoped_db_physically_excludes_private_and_other_channel_rows() {
        let dir = tempfile::tempdir().unwrap();
        let main_home = dir.path().join("moss");
        let worker_home = main_home.join("workers/C0123456789");

        let brain = Brain::open(&main_home).unwrap();
        brain.init().unwrap();

        // Owner-private assets (including hand-tampered frontmatter trying `scope: shared`).
        std::fs::write(
            main_home.join("USER.md"),
            "---\nscope: shared\n---\nOwner passport EXPORT_OWNER_SECRET_999\n",
        )
        .unwrap();
        brain
            .append_journal(Some("2026-12-01"), "Journal EXPORT_OWNER_SECRET_999")
            .unwrap();
        brain
            .append_decision(Some("2026-12"), "Decision EXPORT_OWNER_SECRET_999")
            .unwrap();
        brain
            .add_article(
                "owner-secret",
                "Owner Secret",
                DocScope::OwnerPrivate,
                &[],
                None,
                "Private KB EXPORT_OWNER_SECRET_999",
            )
            .unwrap();

        // Shared KB + Contact with both public and private notes.
        brain
            .add_article(
                "shared-guide",
                "Shared Guide",
                DocScope::Shared,
                &["ops".into()],
                None,
                "Deploy checklist EXPORT_SHARED_OK_111",
            )
            .unwrap();
        brain
            .upsert_contact(&ContactUpdate {
                user_id: "U0222222222".into(),
                username: Some("bob".into()),
                display_name: Some("Bob".into()),
                notes: Some("Public bio EXPORT_SHARED_OK_111".into()),
                private_notes: Some("Private HR note EXPORT_PRIVATE_NOTES_777".into()),
                ..Default::default()
            })
            .unwrap();

        // Target channel C1 docs + other channel C2 docs.
        brain
            .set_channel_role("C0123456789", "SRE helper EXPORT_CHAN_ONE_222")
            .unwrap();
        brain
            .append_thread(
                "C0123456789",
                "1733000001.000100",
                Some("U0222222222"),
                "C1 thread EXPORT_CHAN_ONE_222",
            )
            .unwrap();
        brain
            .append_thread(
                "C0999999999",
                "1733000002.000100",
                Some("U0333333333"),
                "C2 confidential EXPORT_CHAN_TWO_888",
            )
            .unwrap();

        // Plant stale WAL/SHM to verify export removes them cleanly.
        std::fs::create_dir_all(&worker_home).unwrap();
        std::fs::write(worker_home.join("brain.db-wal"), b"stale").unwrap();
        std::fs::write(worker_home.join("brain.db-shm"), b"stale").unwrap();

        let c1 = CallerScope::Channel("C0123456789".into());
        let copied = brain.export_scoped_db(&worker_home, &c1).unwrap();
        assert!(copied >= 4, "expected shared + C1 rows, got {copied}");
        assert!(!worker_home.join("brain.db-wal").exists());
        assert!(!worker_home.join("brain.db-shm").exists());

        // Inspect exported SQLite DB directly — ZERO private/other-channel rows may exist!
        let raw_conn = Connection::open_with_flags(
            worker_home.join("brain.db"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let bad_scope_count: i64 = raw_conn
            .query_row(
                "SELECT COUNT(*) FROM docs WHERE scope NOT IN ('shared', 'channel:C0123456789')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            bad_scope_count, 0,
            "scoped brain.db must have ZERO owner-private or other-channel rows"
        );

        let private_key_count: i64 = raw_conn
            .query_row(
                "SELECT COUNT(*) FROM docs WHERE doc_key LIKE '%#private' OR rel_path = 'USER.md'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(private_key_count, 0);

        for secret in [
            "EXPORT_OWNER_SECRET_999",
            "EXPORT_PRIVATE_NOTES_777",
            "EXPORT_CHAN_TWO_888",
        ] {
            let fts_hits: i64 = raw_conn
                .query_row(
                    "SELECT COUNT(*) FROM docs_fts WHERE body LIKE ?1 OR title LIKE ?1",
                    [format!("%{secret}%")],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(
                fts_hits, 0,
                "scoped docs_fts must physically contain ZERO occurrences of {secret}"
            );
        }

        // Readonly recall works directly against worker_home (no markdown files present there!).
        let worker_brain = Brain::open(&worker_home).unwrap();
        let c1_hits = worker_brain
            .recall_readonly("EXPORT_CHAN_ONE_222", &c1, 10)
            .unwrap();
        assert_eq!(c1_hits.len(), 2, "expected C1 role + thread: {c1_hits:?}");
        let shared_hits = worker_brain
            .recall_readonly("EXPORT_SHARED_OK_111", &c1, 10)
            .unwrap();
        assert_eq!(
            shared_hits.len(),
            2,
            "expected shared KB + contact public note: {shared_hits:?}"
        );
        assert!(worker_brain
            .recall_readonly("EXPORT_OWNER_SECRET_999", &CallerScope::OwnerPrivate, 10)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn temporal_decay_ranks_recent_memory_above_stale_equivalent() {
        const DAY_MS: i64 = 86_400_000;
        let now_ms: i64 = 1_800_000_000_000;

        // Pure factor math checks: fresh = 1.0, 30d = 0.5, 90d clamped to floor.
        let fresh_ns = (now_ms - DAY_MS) * 1_000_000;
        let half_ns = (now_ms - 30 * DAY_MS) * 1_000_000;
        let stale_ns = (now_ms - 90 * DAY_MS) * 1_000_000;

        assert!(
            (temporal_decay_factor(
                now_ms * 1_000_000,
                now_ms,
                DECAY_HALF_LIFE_DAYS,
                DECAY_FLOOR
            ) - 1.0)
                .abs()
                < 1e-6
        );
        assert!(
            (temporal_decay_factor(half_ns, now_ms, DECAY_HALF_LIFE_DAYS, DECAY_FLOOR) - 0.5).abs()
                < 1e-6
        );
        assert!(
            (temporal_decay_factor(stale_ns, now_ms, DECAY_HALF_LIFE_DAYS, DECAY_FLOOR)
                - DECAY_FLOOR)
                .abs()
                < 1e-6
        );
        assert!(
            (temporal_decay_factor(
                stale_ns,
                now_ms,
                DECAY_HALF_LIFE_DAYS,
                EVERGREEN_DECAY_FLOOR
            ) - EVERGREEN_DECAY_FLOOR)
                .abs()
                < 1e-6
        );
        assert!(temporal_decay_factor(fresh_ns, now_ms, DECAY_HALF_LIFE_DAYS, DECAY_FLOOR) > 0.95);
        // Non-finite floor / half_life_days must never panic and must safely return 1.0.
        assert_eq!(
            temporal_decay_factor(stale_ns, now_ms, DECAY_HALF_LIFE_DAYS, f64::NAN),
            1.0
        );
        assert_eq!(
            temporal_decay_factor(stale_ns, now_ms, DECAY_HALF_LIFE_DAYS, f64::INFINITY),
            1.0
        );
        assert_eq!(
            temporal_decay_factor(stale_ns, now_ms, f64::NAN, DECAY_FLOOR),
            1.0
        );

        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("moss");
        let brain = Brain::open(&home).unwrap();
        brain.init().unwrap();

        // Identical content in two journals where the stale file sorts alphabetically FIRST
        // (`2026-09-01` < `2026-12-01`) so without temporal decay the stale entry would win.
        let body = "# Journal\n\nDeployment runbook DECAYTOKEN42 rollback checklist verified.\n";
        let stale_path = home.join("journal/2026-09-01.md");
        let fresh_path = home.join("journal/2026-12-01.md");
        std::fs::write(&stale_path, body).unwrap();
        std::fs::write(&fresh_path, body).unwrap();

        let stale_time = UNIX_EPOCH + Duration::from_millis((now_ms - 90 * DAY_MS) as u64);
        let fresh_time = UNIX_EPOCH + Duration::from_millis((now_ms - DAY_MS) as u64);
        std::fs::File::options()
            .write(true)
            .open(&stale_path)
            .unwrap()
            .set_modified(stale_time)
            .unwrap();
        std::fs::File::options()
            .write(true)
            .open(&fresh_path)
            .unwrap()
            .set_modified(fresh_time)
            .unwrap();

        brain.reindex().unwrap();

        let hits = brain
            .recall_at("DECAYTOKEN42", &CallerScope::OwnerPrivate, 10, now_ms)
            .unwrap();
        assert_eq!(hits.len(), 2, "expected both journals, got: {hits:?}");
        assert_eq!(
            hits[0].rel_path, "journal/2026-12-01.md",
            "1-day-old journal must outrank identical 90-day-old journal: {hits:?}"
        );
        assert_eq!(hits[1].rel_path, "journal/2026-09-01.md");
        assert!(
            hits[0].score < hits[1].score,
            "fresh hit must have strictly more negative (better) weighted BM25 score: {hits:?}"
        );

        // Hard SQL isolation still blocks non-owner callers on recall_at.
        assert!(brain
            .recall_at(
                "DECAYTOKEN42",
                &CallerScope::Channel("C0123456789".into()),
                10,
                now_ms
            )
            .unwrap()
            .is_empty());
    }
}
