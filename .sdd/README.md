# .sdd: the design archive

This folder is the maintainer's working archive for cc-moss: designs, plans, task specs, review notes and lessons,
written in Chinese while the project was built spec-first. You do not need it to use or contribute to cc-moss;
[CONTRIBUTING.md](../CONTRIBUTING.md) has everything for that.

If you are curious how it works inside, three files are worth reading:

| File | What it holds |
|------|---------------|
| [`archive/20261016-001-cli/DESIGN-cli.md`](archive/20261016-001-cli/DESIGN-cli.md) | The design of the terminal edition: data model, session state machine, commands, risks |
| [`archive/20261016-001-cli/notes/hook-probe.md`](archive/20261016-001-cli/notes/hook-probe.md) | What Claude Code's hooks actually do, measured (the facts the state machine rests on) |
| [`archive/20261016-001-cli/LESSONS.md`](archive/20261016-001-cli/LESSONS.md) | Mistakes made along the way and how the project now avoids them |
| [`design-voice.md`](design-voice.md) | Copy and settings voice rules (living standard) |

Completed iterations live under `archive/YYYYMMDD-<ID>-<slug>/` (immutable):
- `archive/20261016-001-cli/`: Stage 1, the terminal edition (0.1.x)
- `archive/20261017-002-menubar/`: Stage 2, the macOS menu bar app and Mo (0.2.x)
- `archive/20261017-003-site-agent/`: the website at cc-moss.larrykoo.com
- `archive/20261201-004-moss-agent/`: Stage 3, Moss resident agent, ask broker, provider recovery and session ops (0.3.0–0.3.17)
- `archive/20261207-005-agy-support/`: AGY dual-agent support, dual-mode Moss, Slack OAuth & TCC guardrails
- `archive/20261209-007-moss-kube-agent/`: Moss Host digital teammate & Warm Moss Web Console
- `archive/20261210-006-rex-ghostty-craft/`: Rex/Ghostty craft, zero-polling events, zero-trust restore, OSC 7501 & pluggable HostBackend

Active iterations live directly under `.sdd/<ID>-<slug>/`. Each task's spec lives in `tasks/<state>/`, where the folder is its state (draft, todo, in-progress, done). Code comments that mention a task id (for example `T1.5`) point at these specs.
