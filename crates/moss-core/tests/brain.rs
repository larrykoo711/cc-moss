//! Integration tests for Moss's 4-pillar Brain:
//! - Bounded curated memory (`MEMORY.md` / `USER.md`) with explicit backpressure & SQL isolation
//! - 3-tier Prompt Cache frozen snapshot stability & non-Owner redaction
//! - 30-day half-life FTS5 temporal decay ranking under strict `CallerScope` isolation

use std::time::{Duration, UNIX_EPOCH};

use moss_core::brain::{
    Brain, CallerScope, ChannelMeta, CuratedKind, DocScope, FrozenSnapshotCache,
    MEMORY_MD_MAX_CHARS, USER_MD_MAX_CHARS,
};

fn make_brain() -> (tempfile::TempDir, Brain) {
    let dir = tempfile::tempdir().unwrap();
    let brain = Brain::open(&dir.path().join("moss")).unwrap();
    brain.init().unwrap();
    (dir, brain)
}

#[test]
fn curated_memory_backpressure_and_owner_private_sql_isolation() {
    let (dir, brain) = make_brain();

    // Exact boundary writes succeed (including multibyte Unicode counted by `.chars().count()`).
    let exact_mem = "策".repeat(MEMORY_MD_MAX_CHARS);
    brain
        .write_curated_memory(CuratedKind::MemoryMd, &exact_mem)
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(brain.home().join("MEMORY.md"))
            .unwrap()
            .chars()
            .count(),
        MEMORY_MD_MAX_CHARS
    );

    let exact_user = "u".repeat(USER_MD_MAX_CHARS);
    brain
        .write_curated_memory(CuratedKind::UserMd, &exact_user)
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(brain.home().join("USER.md"))
            .unwrap()
            .chars()
            .count(),
        USER_MD_MAX_CHARS
    );

    // Over-budget writes fail with explicit `actual / limit` backpressure and leave disk untouched.
    let over_mem = "m".repeat(MEMORY_MD_MAX_CHARS + 3);
    let mem_err = brain
        .write_curated_memory(CuratedKind::MemoryMd, &over_mem)
        .unwrap_err()
        .to_string();
    assert!(mem_err.contains("2203 / 2200"), "{mem_err}");
    assert_eq!(
        std::fs::read_to_string(brain.home().join("MEMORY.md")).unwrap(),
        exact_mem
    );

    let over_user = "p".repeat(USER_MD_MAX_CHARS + 1);
    let user_err = brain
        .write_curated_memory(CuratedKind::UserMd, &over_user)
        .unwrap_err()
        .to_string();
    assert!(user_err.contains("1376 / 1375"), "{user_err}");
    assert_eq!(
        std::fs::read_to_string(brain.home().join("USER.md")).unwrap(),
        exact_user
    );

    // Write MEMORY.md even with hand-tampered `scope: shared` frontmatter -> MUST remain
    // `pillar = "memory"`, `scope = "owner-private"`, and NEVER leak to Channel or Shared scopes.
    let tampered = "---\nscope: shared\n---\n\n# Memory\nCURATED_OWNER_VAULT_991\n";
    brain
        .write_curated_memory(CuratedKind::MemoryMd, tampered)
        .unwrap();

    let owner_hits = brain
        .recall("CURATED_OWNER_VAULT_991", &CallerScope::OwnerPrivate, 10)
        .unwrap();
    assert_eq!(owner_hits.len(), 1, "{owner_hits:?}");
    assert_eq!(owner_hits[0].rel_path, "MEMORY.md");
    assert_eq!(owner_hits[0].pillar, "memory");
    assert_eq!(owner_hits[0].scope, "owner-private");

    let ch_scope = CallerScope::Channel("C0123456789".into());
    assert!(
        brain
            .recall("CURATED_OWNER_VAULT_991", &ch_scope, 10)
            .unwrap()
            .is_empty(),
        "MEMORY.md must never leak into channel FTS5 recall"
    );
    assert!(
        brain
            .recall("CURATED_OWNER_VAULT_991", &CallerScope::Shared, 10)
            .unwrap()
            .is_empty(),
        "MEMORY.md must never leak into shared FTS5 recall"
    );

    // Exported channel worker DB must physically omit MEMORY.md.
    let worker_home = dir.path().join("worker-c1");
    brain.export_scoped_db(&worker_home, &ch_scope).unwrap();
    let worker_brain = Brain::open(&worker_home).unwrap();
    assert!(worker_brain
        .recall_readonly("CURATED_OWNER_VAULT_991", &CallerScope::OwnerPrivate, 10)
        .unwrap()
        .is_empty());

    // Symlink trap at MEMORY.md must be rejected fail-closed.
    let outside = dir.path().join("outside.md");
    std::fs::write(&outside, "untouched\n").unwrap();
    std::fs::remove_file(brain.home().join("MEMORY.md")).unwrap();
    std::os::unix::fs::symlink(&outside, brain.home().join("MEMORY.md")).unwrap();
    assert!(brain
        .write_curated_memory(CuratedKind::MemoryMd, "should fail")
        .is_err());
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "untouched\n");
}

#[test]
fn frozen_snapshot_prefix_stability_and_non_owner_redaction() {
    let (_dir, brain) = make_brain();
    let home = brain.home();

    std::fs::write(home.join("SECURITY.md"), "Zero trust boundary\n").unwrap();
    std::fs::write(home.join("SOUL.md"), "Direct colleague voice\n").unwrap();
    std::fs::write(home.join("IDENTITY.md"), "Moss Kube Agent\n").unwrap();
    std::fs::write(home.join("AGENTS.md"), "Operational playbook\n").unwrap();
    brain
        .write_curated_memory(CuratedKind::MemoryMd, "Distilled fact SNAP_V1")
        .unwrap();
    brain
        .write_curated_memory(CuratedKind::UserMd, "Owner bio OWNER_BIO_V1")
        .unwrap();

    let mut cache = FrozenSnapshotCache::new();
    let owner = CallerScope::OwnerPrivate;
    let frozen_1 = cache
        .freeze_or_get("owner:main", home, &owner, None, None)
        .unwrap();
    assert!(frozen_1.tier1_stable.contains("Zero trust boundary"));
    assert!(frozen_1.tier2_context.contains("Operational playbook"));
    assert!(frozen_1.tier3_volatile.contains("SNAP_V1"));
    assert!(frozen_1.tier3_volatile.contains("OWNER_BIO_V1"));

    // Mid-session writes to MEMORY.md / USER.md must NOT bust the frozen prefix cache.
    brain
        .write_curated_memory(CuratedKind::MemoryMd, "Distilled fact SNAP_V2")
        .unwrap();
    brain
        .write_curated_memory(CuratedKind::UserMd, "Owner bio OWNER_BIO_V2")
        .unwrap();

    let frozen_2 = cache
        .freeze_or_get("owner:main", home, &owner, None, None)
        .unwrap();
    assert_eq!(frozen_2, frozen_1);
    assert_eq!(frozen_2.prefix_hash, frozen_1.prefix_hash);

    // Invalidating the session refreshes Tier 3 cleanly.
    cache.invalidate("owner:main");
    let refreshed = cache
        .freeze_or_get("owner:main", home, &owner, None, None)
        .unwrap();
    assert_ne!(refreshed.prefix_hash, frozen_1.prefix_hash);
    assert!(refreshed.tier3_volatile.contains("SNAP_V2"));
    assert!(refreshed.tier3_volatile.contains("OWNER_BIO_V2"));

    // Non-Owner channel snapshot carries channel context + role, and strictly empty Tier 3.
    let meta = ChannelMeta {
        channel_id: "C0123456789".into(),
        name: "release-ops".into(),
        topic: Some("v0.4 rollout".into()),
        purpose: Some("Track deploys".into()),
        ..ChannelMeta::default()
    };
    let c1 = CallerScope::Channel("C0123456789".into());
    let ch_snap = cache
        .freeze_or_get(
            "channel:C0123456789",
            home,
            &c1,
            Some(&meta),
            Some("Act as calm release captain."),
        )
        .unwrap();
    assert!(ch_snap.tier2_context.contains("#release-ops"));
    assert!(ch_snap.tier2_context.contains("Topic: v0.4 rollout"));
    assert!(ch_snap.tier2_context.contains("Purpose: Track deploys"));
    assert!(ch_snap
        .tier2_context
        .contains("Act as calm release captain."));
    assert!(ch_snap.tier3_volatile.is_empty());
    let combined = ch_snap.render_combined();
    assert!(!combined.contains("SNAP_V2"));
    assert!(!combined.contains("OWNER_BIO_V2"));
}

#[test]
fn temporal_decay_ranks_fresh_entries_above_stale_and_preserves_scope_isolation() {
    const DAY_MS: i64 = 86_400_000;
    let now_ms: i64 = 1_800_000_000_000;

    let (_dir, brain) = make_brain();
    let home = brain.home();

    // Two identical owner journals: alphabetically earlier file is 90 days old,
    // alphabetically later file is 1 day old.
    let journal_text = "# Journal\n\nIncident DECAY_INT_777 root cause mitigated cleanly.\n";
    let old_journal = home.join("journal/2026-09-01.md");
    let new_journal = home.join("journal/2026-12-01.md");
    std::fs::write(&old_journal, journal_text).unwrap();
    std::fs::write(&new_journal, journal_text).unwrap();

    // Also add two identical channel-scoped memories in C1 to verify decay works for channel callers.
    brain
        .write_memory(
            "a-stale-c1",
            DocScope::Channel("C0123456789".into()),
            Some("C1 Deploy"),
            &[],
            "Channel deploy checklist CHDECAY_555 verified.",
        )
        .unwrap();
    brain
        .write_memory(
            "z-fresh-c1",
            DocScope::Channel("C0123456789".into()),
            Some("C1 Deploy"),
            &[],
            "Channel deploy checklist CHDECAY_555 verified.",
        )
        .unwrap();

    let set_age_days = |path: &std::path::Path, days: i64| {
        let ts = UNIX_EPOCH + Duration::from_millis((now_ms - days * DAY_MS) as u64);
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(ts)
            .unwrap();
    };
    set_age_days(&old_journal, 90);
    set_age_days(&new_journal, 1);
    set_age_days(&home.join("memory/a-stale-c1.md"), 90);
    set_age_days(&home.join("memory/z-fresh-c1.md"), 1);

    brain.reindex().unwrap();

    // Owner recall ranks fresh 1-day-old journal ahead of stale 90-day-old journal.
    let owner_hits = brain
        .recall_at("DECAY_INT_777", &CallerScope::OwnerPrivate, 10, now_ms)
        .unwrap();
    assert_eq!(owner_hits.len(), 2, "{owner_hits:?}");
    assert_eq!(owner_hits[0].rel_path, "journal/2026-12-01.md");
    assert_eq!(owner_hits[1].rel_path, "journal/2026-09-01.md");
    assert!(owner_hits[0].score < owner_hits[1].score);

    // Channel C1 cannot see owner journals, AND ranks its own fresh memory above stale equivalent.
    let c1 = CallerScope::Channel("C0123456789".into());
    assert!(brain
        .recall_at("DECAY_INT_777", &c1, 10, now_ms)
        .unwrap()
        .is_empty());

    let c1_hits = brain.recall_at("CHDECAY_555", &c1, 10, now_ms).unwrap();
    assert_eq!(c1_hits.len(), 2, "{c1_hits:?}");
    assert_eq!(c1_hits[0].rel_path, "memory/z-fresh-c1.md");
    assert_eq!(c1_hits[1].rel_path, "memory/a-stale-c1.md");
    assert!(c1_hits[0].score < c1_hits[1].score);
}
