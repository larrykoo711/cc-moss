# 交付总结 — `005-agy-support`（多 Agent、Moss 双后端与双模式、Slack OAuth Agent 与真人级大脑）

- **交付分支**：`feature/005-agy-support`（尚未合并/推送 `main`，等待用户放行）
- **交付日期**：2026-12-01
- **任务完成度**：**12 / 12 全部 Done**（6 个 Stage，全部经过 G3 门禁与独立验收）

## 1. 交付能力总览

| Stage | 任务 | 核心交付 |
|---|---|---|
| **Stage 1 · P1 MVP** | `T1.1` / `T1.2` / `T1.3` | 真机隔离 `agy 1.5.20` P1–P6 探针；`moss-core` 多 Agent 抽象（`AgentKind`、`AgyAgent`、`agy_hooks_json`、`flock` 判活、`is_headless_argv`、`.gemini` 目录保护）；CLI 全链路 `setup --agent` / `doctor` / `hook --agent agy`（`PreToolUse` 严格 0 字节 stdout）/ `new --agent`（含 `sessions.default_agent`）/ `reconcile` 分区对账 / `restore` & `restart`（`--conversation` 无 `SessionStart` 重绑）+ 混合 e2e |
| **Stage 2 · Moss 双后端** | `T2.1` | 守护进程 Moss 严格互斥双后端（`claude` XOR `agy`）：`moss.backend` 漂移自动重启 + `cc-moss moss restart` + `moss-lifecycle.lock` + `.claude/` ↔ `.agents/` 互斥铺设，共享用户记忆与对话资产零丢失 |
| **Stage 3 · 诊断与双模式** | `T3.1` / `T3.2` | `cc-moss moss inspect <session>` 脱敏只读诊断；`moss act` 新增 8 项动作（`inspect` / `unarchive` / `note` / `restart-cancel` / `restart` / `adopt` / `send` / `new`）；管家（`steward`）与主人（`host`）双权限模式（Q1=A：主人模式常规托管免确认并记 `audit.jsonl`，仅 `purge`/`purge-archived` 保留确认；底线护栏始终生效）；macOS TCC `readdir` 探针与防无 TCC 守护进程误建默认 tmux server 守卫 |
| **Stage 4 · macOS App UI** | `T4.1` / `T4.2` | 方案 B 官方原版 Fill 矢量图标（RemixIcon `claude-fill`/`slack-fill` + `antigravity.google` 官方拱翼路径）；混合会话行单色微标；`+ 新会话` 原生左右滑动 Segmented Switch；`设置 › 通用` 默认助手切换；`设置 › Moss` 后端切换自动重启确认、管家/主人二次确认与 TCC 引导卡片；Moss 顶栏后端 × 模式胶囊 |
| **Stage 5 · Slack 与大脑** | `T5.1` / `T5.2` / `T5.3` | 自建 Slack App 预填 Manifest + macOS Keychain（stdin 写入、`exit 36` 锁定态保护）+ 纯同步 Rust Socket Mode 守护桥接（表单编码、3s ACK、120s 休眠看门狗）；Fail-Closed 策略 + 主人模式全量转发原生 Block Kit 选项/投票/多选/多题/Modal 与即时 `chat.update` 回执；macOS App 独立 `设置 › Slack` 菜单页（含 `Owner` 展示 `@username · U...`、在场探测与远程总闸）；Moss 真人级大脑（`roles/`、`decisions/`、`journal/`、`threads/`、`memory/`、`knowledge/`、`contacts/` + `brain.db` FTS5 严格 `owner-private` vs `channel:<id>` 隔离 + `moss-brain` 双后端 Skill） |
| **Stage 6 · 文档与总验收** | `T6.1` | 中英 `README` / `docs/guide` / `site` 同步更新；独立 R1 安全与架构红队评审发现的 **3 P0 + 5 P1 全部修复并补齐回归测试**；全量 L3 验收全绿 |

## 2. 独立 L3 验收证据

- **Rust (`cargo fmt` + `clippy -D warnings` + `cargo test --all`)**：0 警告，**1,360 passed, 0 failed**
- **macOS App (`apps/macos/scripts/swift.sh build && test`)**：0 新增警告，**1,028 / 1,028 passed**（140 suites），含浅/深色离屏视觉核验
- **Site (`build` + `test` + `security-audit`)**：构建 `4 pages, 6 Markdown documents`，**77 / 77 passed**，`security-audit` **0 vulnerabilities**（`picomatch@4.0.7` 零漏洞，未触发豁免）
- **安全与架构评审（R1）**：3 项 P0、5 项 P1 全部清零（见 [security-arch-review-r1.md](security-arch-review-r1.md)）
- **公开仓隐私卫生**：全分支增量 diff 私有词表扫描 **0 命中**

## 3. 待用户确认的后续动作

1. 在本地分支 `feature/005-agy-support` 上审核改动或亲自体验 dev 构建；
2. 确认后决定是否 squash/merge 回 `main`、打版本 tag 发版及部署站点（未获明确指令前保持仅本地分支提交，不推送、不发版）。
