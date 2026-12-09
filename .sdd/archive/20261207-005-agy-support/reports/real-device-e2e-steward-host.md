# Real-Device E2E Report — `005-agy-support` (Suite B Steward + Suite C Host Mode)

- **Date**: `2026-12-05`
- **Target**: Dedicated Apple Silicon Mac mini (`macOS 27.2.1`, arm64, Auto-Login enabled, FileVault off, `Antigravity CLI 1.5.22`, `Claude Code`, `tmux`)
- **Build**: `feature/005-agy-support` (`51d6306`, CLI + `cc-moss.app` + `cc-moss-toolkit` skill v0.3.17)
- **Scope**: Deployment verification, Suite B (Steward Mode), Suite C (Host Mode & Always-On Mac), Dual-Agent (`claude` + `agy`) lifecycle (`new` → `inspect` → `kill -9` → `restore` → `end --archive`). Suite D (Slack Live OAuth) pending Slack App workspace binding; permanent TCC verification pending Developer ID Application signing switch.

---

## 1. Test Matrix & Results

| Case | Scenario | Result | Evidence |
|---|---|---|---|
| **D1** | Deploy CLI + `cc-moss.app` + `setup --skills-only --yes` | **PASS** | `cc-moss-toolkit` installed to `~/.claude/skills/` and `~/.gemini/skills/`; `install --dry-run --json` reports `hooks`/`skills`/`tmux`/`starship`/`shell`/`app` all `ready`; `cc-moss.app` & LaunchAgent daemon running |
| **B1** | Switch `moss.mode` `host → steward` + `moss restart` | **PASS** | `moss status --json`: `backend="agy"`, `mode="steward"`, `running=true`; `.agents/` present & `.claude/` absent; single `agy --sandbox` process (0 orphans) |
| **B2a** | Live Steward `moss say --` reply | **PASS** | Round-trip reply `PONG` persisted to `chat.jsonl` in ~4.7s |
| **B2b** | Live Steward `/usage` slash command | **PASS** | Full Gemini + Claude/GPT 5h & weekly quota returned into `chat.jsonl` |
| **B2c** | Steward `moss act` consent gate | **PASS** | `moss act new /tmp --wait` without `--because` refused (`new needs the user's go-ahead`) |
| **B3-Claude** | `claude` lifecycle (`new` → `inspect` → `end --archive`) | **PASS** | Hook check-in (`status=running`), `moss inspect --json` sanitized snapshot, `cc-moss end --archive --json` returned `ok=true, result="ended", archived=true`, 0 false `interrupted` alerts, tmux & PID gone |
| **C1** | Switch `moss.mode` `steward → host` + `moss restart` | **PASS** | `moss status --json`: `backend="agy"`, `mode="host"`, `running=true`; single `agy` process without `--sandbox` (0 orphans) |
| **C2** | Always-On Mac `host check --json` | **PASS (5/5 non-TCC)** | `power`, `keep_awake` (`caffeinate` active), `daemon_launchd`, `filevault_autologin`, `agents` all `ok`; `full_disk_access` & `documents_access` accurately `warn` after ad-hoc binary replacement |
| **C3** | Live Host Mode `moss say --` reply | **PASS** | Round-trip reply `HOST_OK` persisted to `chat.jsonl` in ~4.3s |
| **C4a** | Host Mode immutable `purge` guard | **PASS** | `moss act purge-archived --wait` without `--because` refused |
| **C4b** | Daemon TCC anti-pollution guard | **PASS** | When daemon lacked TCC and default tmux server was stopped, `moss act new` cleanly refused with actionable guidance |
| **C4c** | Host Mode autonomous `moss act new --agent agy` | **PASS** | Auto-executed without `--because` in Host Mode (`outcome="done"`); AGY launched inside Aqua LaunchAgent session signed in cleanly |
| **C4d-AGY** | Full AGY lifecycle (`inspect` → `kill -9` → `restore` → `end --archive`) | **PASS** | `kill -9` → `status="interrupted"` → `cc-moss restore --yes --json` → restored to `status="running"` with identical `session_id` and new PID → `cc-moss end --archive --json` cleanly ended & archived with 0 false alerts and 0 orphan `agy` PIDs |

---

## 2. Real-Device Findings (Actionable Follow-Ups)

1. **Ad-hoc signing invalidates TCC on upgrade** *(already planned: Developer ID switch)*:
   - Replacing an ad-hoc signed `cc-moss` binary flips `full_disk_access` and `documents_access` back to `warn` until re-granted. Switching to Developer ID Application signing + notarization permanently resolves this.
2. **`cc-moss new --agent agy` / `restore` over SSH inherits `SSH_*` env**:
   - Invoking `cc-moss new --agent agy` directly from an SSH shell (when the default tmux server starts under SSH) causes `agy` to see `SSH_CONNECTION`/`SSH_CLIENT`/`SSH_TTY` and switch to file-based token storage (`not signed in`), whereas launching via the Aqua LaunchAgent daemon (`moss act new`) signs in via Keychain automatically. Follow-up: apply the same `env -u SSH_CONNECTION -u SSH_CLIENT -u SSH_TTY` stripping used in `cmd/moss.rs` to `cmd/new.rs` and `cmd/restore.rs` for `agy` (and document that on macOS the tmux server itself should originate in the Aqua session for Keychain access).
3. **Suite D (Slack Live OAuth) remaining**:
   - Pending Slack App OAuth binding in `Settings › Slack` on the Always-On Mac host.
