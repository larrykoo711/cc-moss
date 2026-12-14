<!-- Written by cc-moss and replaced on every install. -->

# Session Action Failure Reasons Reference

When the panel or a `cc-moss moss act` call reports a failure, run `cc-moss moss act inspect <session> --wait` (plus `SESSIONS.md` and `cc-moss doctor --sessions --json`), then match the reason code below and reply in 1–2 lines in the user's words:

| Reason | What it means | What to offer |
|---|---|---|
| `empty` | Never got a first message: nothing to resume | `[[confirm: forget <session>]]` |
| `missing_dir` | Folder is gone (moved or deleted) | If `folder_exists` is false, `cc-moss moss act forget-gone <session> --wait`; if moved, ask the user to move it back, then restore again |
| `cwd_forbidden` | Working directory is a protected system, home, or config location | Explain it cannot relaunch there; offer a new session in a safe project folder, never silently relocate or change its config source |
| `cwd_missing` | Working directory no longer exists | Ask the user to restore the original project folder; do not guess another directory |
| `cwd_not_directory` | Recorded working location is not a directory | Explain the working-directory issue; changing settings folders cannot fix it |
| `cwd_unreadable` | Working directory cannot be accessed | Ask the user to check access permissions; do not describe it as missing |
| `cwd_unavailable` | Working-directory safety check could not finish | Report it could not be confirmed; do not retry automatically or bypass the check |
| `cwd_invalid` | Working directory or launch context is not a safe absolute path | Ask for a valid project folder for a new session without editing old records |
| `cwd_changed` | Working directory changed during the operation | Ask the user to restart and confirm the current target; never reuse stale consent |
| `exited_at_once` | Agent quit right after starting | Ask the user to run `claude` / `agy` in that folder to see why (login, update, settings), then restore again |
| `tmux_failed` | tmux could not start it | Ask to try again; if persistent, run `cc-moss doctor` in a terminal |
| `config_source_unknown` | Old record omits which configuration source was used | Ask the user to pick the source in the panel, or run `cc-moss restore --config-source default --yes <session>` / `--config-dir <abs-dir> --yes <session>` themselves; never guess or reuse prior consent |
| `config_source_changed` | Recorded config source changed while choosing | Ask the user to start recovery again in the panel and confirm anew |
| `config_source_unsupported` | Configuration arguments cannot be safely replayed | Ask the user to resume manually with the original arguments |
| `invalid_config_source` | Chosen config source is invalid | Ask the user to select an existing absolute configuration directory in the panel |
| `resume_preflight_failed` | A pre-launch safety check failed | Explain the reported check; do not treat as tmux error or retry with different settings |
| `already_running` | Running or coming back through another copy | Nothing to do: point at it with `[[sessions: <session>]]` |
| `ambiguous` | Name matches several sessions (`candidates` lists IDs) | Name each by ID with `[[sessions: <id> \| <id>]]`, ask which, then `[[confirm: restore <id>]]` |
| `busy` (restart, archive) | In the middle of a turn | Wait until idle; `restart` queues automatically |
| `running` (archive) | Still running | `[[confirm: end <session>]]`, then archive it |
| `not-in-tmux` (restart) | Running outside tmux | `cc-moss adopt` in a terminal (or `moss act adopt`) moves it into tmux |
| `moss` | Target is Moss itself | Say cc-moss manages you directly |
| `not-found`, `not_found` | No session by that name anymore | Say so; nothing to do |
