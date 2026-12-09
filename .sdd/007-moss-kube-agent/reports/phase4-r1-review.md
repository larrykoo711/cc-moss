# Phase 4 R1 Heavy Review Report — `007-moss-kube-agent` (`T4.1`–`T4.3` & P1–P4 Cross-Phase Perimeter)

- **Review Date**: 2026-12-07
- **Branch**: `feature/007-moss-kube-agent`
- **Scope**: `T4.1` (Rust 0-Token Patrol + `HEARTBEAT.md` + Isolated Cron + `home_channel_id`), `T4.2` (Multi-Session Heavy-Task Offloading + Monotone-Privilege Subtasks), `T4.3` (Untrusted Content Framing + Step-Up 300s Fail-Closed Approval + Ephemeral Session Grants + macOS Settings › Slack UI), plus cross-phase P1–P4 invariants.
- **Methodology**: Dual independent read-only adversarial reviewers (Reviewer #1: Red-Team Security & Sandbox Bypass Auditor; Reviewer #2: Architecture, Concurrency, Reliability & `.sdd/design-voice.md` Auditor) across 3 full verification rounds (Initial R1 → Wave 4D Re-audit → Wave 4E Final Sign-off).

---

## Final Verdict

| Reviewer | Focus | Round 1 | Round 2 | Round 3 (Final) |
|---|---|---|---|---|
| **R1 Reviewer #1** | Adversarial Red-Team & Security Perimeter | FAIL (6 P0, 5 P1, 3 P2) | NOT YET PASS (2 P0, 2 P1, 2 P2) | **PASS (ZERO remaining P0/P1)** |
| **R1 Reviewer #2** | Architecture, Concurrency, Reliability & macOS UI | FAIL (6 P0, 6 P1, 5 P2) | FAIL (2 P0, 3 P1, 2 P2) | **PASS (ZERO remaining P0/P1)** |

---

## Key Risks Caught & Closed Across R1 → Wave 4D → Wave 4E

### Security Perimeter Hardening (Red-Team Reviewer #1)
1. **Shell Environment Mutation Bypass (`printf -v`, `for`, `read`, `select`, `mapfile`, `readarray`, `getopts`)**: Removed `printf` from `PURE_READONLY_CMDS`, blocked `-v` flags, expanded `tampers_with_protected_env` to fail closed on any reference to `PROTECTED_ENV_VARS` outside pure literal `rg`/`grep`, and reinforced `cmd/proactive.rs::refuse_any_agent_role` with canonical/lexical `cwd` checks inside `<state>/moss`.
2. **Write-Capable Binaries & Incomplete Blacklist (`sort -uo`, `sort --compress-program`, `jq env`, `find -delete`, `base64 -o`)**: Blocked combined short `-o`/`-T` and `--compress-program`/`--output` on `sort`, blocked `env`/`$ENV`/`-f` on `jq`, flipped `shell_in` (on protected paths) to strict read-only allowlisting, and tightened `shell_agy_steward`.
3. **Path-Prefix `rsplit('/')` Binary Spoofing (`./cat`, `/tmp/repo/git`, `/tmp/evil/cc-moss`)**: Added `allowed_readonly_binary_name` (bare command or direct child of `/bin/`, `/usr/bin/`, `/opt/homebrew/bin/`, `/usr/local/bin/`) and `is_trusted_cc_moss_binary` (bare `"cc-moss"` or canonical equality with `std::env::current_exe()`).
4. **Daemon Directory Tree & Short `*` Wildcards (`rm -rf ../d*`, `cd ../.. && rm -rf cc-moss/d*`, `rm -f c*/j*`, `> H*`, `../m*/H*`)**: Protected the entire `<canonical_state>/daemon/` tree plus `registry.db*`, `search.db*`, `ask/` across both file tools and shell (`guard.rs` & AGY Seatbelt in `cmd/moss_worker.rs`), added virtual-CWD `cd`/`pushd`/`popd` tracking and zero-threshold wildcard matching (`raw_glob_matches_ci` + `strip_prefix_ci_glob`).
5. **Subtask Privilege & Symlink Containment**: Threaded `home` into `decide_for_subtask_in` (blocking workspace symlinks to `HEARTBEAT.md`, `cron/`, `<state>/daemon/*`), removed Owner-global CLI tools (`find`, `ls`, `events`, `moss chat`, `moss inspect`) from subtask allowlists and refused `moss-worker`/`moss-subtask` in those CLI entrypoints.
6. **Untrusted Framing & Confused-Deputy Defenses**: Expanded `untrusted.rs` invisible/Tag/combining-mark/Cyrillic/Greek/angle-bracket folding; replaced plaintext `\n[Attachments]\n` splitting with structured `PromptContext.attachments`; restricted `!approve`/`!deny` thread commands strictly to pushed cards, same card thread for bare commands, and `>= 8`-char prefixes; enforced Owner-only `moss cron` across all mutating subcommands (`add`/`remove`/`enable`/`disable`/`run`).
7. **Complete Ephemeral Grant Revocation**: Wired `GrantStore::revoke_all_for_slot` across every termination path (`cmd/archive.rs`, `cmd/end.rs`, `cmd/close.rs`, `cmd/hook.rs`, `reconcile.rs`, `cmd/moss_talk.rs`, `pick/mod.rs`, `cmd/act.rs`, `cmd/proactive.rs`).

### Architecture, Reliability & macOS UI Hardening (Reviewer #2)
1. **Non-Blocking Daemon & Deadlock-Free `--no-agent` Cron**: Moved `ProactiveRunner` onto a dedicated background thread (`cmd/proactive.rs::worker`) with 20ms `stop`-responsive `setpgid`/`killpg(SIGKILL)` + `mpsc::recv_timeout` pipe draining (eliminating 100ms main-loop stalls, grandchild pipe deadlocks, and slow daemon shutdowns).
2. **Zero-False-Positive Two-Round Pane Stuck Detection**: Switched `SessionSnapshot::pane_tail_redacted` to `Option<String>` with `pane_captured_at_ms` (skipping non-tmux/failed captures instead of hashing `""`) and enforced post-cooldown fresh capture verification (`captured_at_ms - last_alerted >= cooldown`).
3. **Unified Completion Push & AGY/Claude Delegation Correlation**: Added validated `tmux_pane_id` to `DelegatedTask`, matched `slot_id` + full `session_ids` + `tmux_pane_id` (`Action::Restore` passes `None` to prevent recycled-pane hijacking), unified `<5s` finished events into `PatrolEngine::eval_completion` (single 5s debounce + real Claude/AGY `has_active_subagent` filter + `dispatched_at_ms <= now_ms` guard), and transitioned crashed/closed/archived delegations to `Failed`/`Cancelled` with origin-thread receipts.
4. **Per-Plane Dispatch-Time Taint & Single Authoritative Step-Up Gate**: Isolated taint files under `<state>/daemon/taint/<plane_slug>.json`, carried metadata directly on `inbox::InFlight` with pre-`type_in` fail-closed `Courier::step_with_hook` (eliminating TOCTOU & sticky crashed taint), and delegated pure standalone `cc-moss moss act` Step-Up consumption solely to daemon `Hands::check_step_up` across all `Action` variants.
5. **Proactive Delivery, Chinese Semantic Dedup & macOS Parity**: Wired non-silent `HEARTBEAT.md` & `CronMode::Agent` replies to `ProactiveNotice`, upgraded `SemanticDedupCache` to overlapping CJK bigrams (preventing Chinese polarity-reversal suppression), hardened `flush_proactive_notices` against `thread_not_found`/permanent errors/429 backoff/ack retries, parsed `X-OAuth-Scopes` on `auth.test` for accurate `file_scopes_ready` without clobbering `slack-status.json`, and synced `SlackManifestFallback.yaml` (17 sorted scopes + `assistant_view` + 7 `bot_events`) and `.sdd/design-voice.md` copy in macOS Settings › Slack.

---

## Verification Gate Summary

- **Rust L3**: `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all` — PASS
- **Shell Assets L3**: `zsh -n` across all `.zsh` assets — PASS
- **macOS Swift L3**: `apps/macos/scripts/swift.sh build` & `apps/macos/scripts/swift.sh test` — PASS
- **Public Repo Hygiene**: Zero real workspace/user/channel IDs, hostnames, emails, or credentials across entire diff.
