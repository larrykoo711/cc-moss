# 立项依据与证据（005-agy-support）

> 记录本迭代全部驱动因素的真实证据与 S0 复发检查结果。核实日期：2026-12-01。

## 一、需求驱动（Drivers & Evidence）

| # | 驱动 | 证据来源 | 架构影响 |
|---|---|---|---|
| **D1** | 新增 Google Antigravity CLI（`agy`）会话管理与恢复支持 | 用户 2026-12-01 需求：「我们接下来要给 ccmoss 新增 google agy 的支持了」；本机实测 `agy` v1.5.20 已在日常多会话并行使用，但 `cc-moss` 仅硬编码 `ClaudeAgent`（`crates/moss-core/src/agent/mod.rs`） | `arch_level: yes`：需将 hooks、launch、restore、reconcile、transcript、search 与 UI 全部从 Claude 单实现升级为多 Agent 架构 |
| **D2** | 守护进程 Moss 支持在 `claude` / `agy` 间切换，且严格互斥二选一 | 用户 2026-12-01 需求：「守护进程 agent 支持在 claude/agy 之间切换，当然为了防止冲突这两者只能选其一的」「包括守护进程 Moss 是用 claude/agy 也是需要在设置中可切换，如果不能动态切换，那就提示切换后自动重启」 | 守护进程单实例 `Looker`/`Keeper` + 独占 `tmux -L cc-moss-moss` + 后端切换停旧启新原子状态机 + 托管配置目录互斥清理（`.claude/` ↔ `.agents/`） |
| **D3** | `cc-moss new` 默认 Agent 可在设置中选择 | 用户 2026-12-01 需求：「cc-moss new 默认的 agent 策略应该加入到设置之中选择」 | `config.toml` 新增 `[sessions] default_agent = "claude" \| "agy"`，CLI `--agent` 单次覆盖，App 设置 › 通用与新建表单双向联动 |
| **D4** | Moss 处理会话故障时频繁受限于权限与缺功能 | 用户 2026-12-01 反馈 + 本机源码与运行日志实证（三层墙）：<br>1. **launchd TCC**：守护进程以 ad-hoc 签名在 launchd 下运行（`004` K7），无 `~/Documents` 等隐私目录 `readdir` 权限；<br>2. **Seatbelt 沙箱 + `moss-guard`**：`cmd/moss.rs` 禁止读 `~/.local/state/cc-moss` 与 `~/.claude`，禁用文件工具与联网；本机聊天记录实证 2026-11-19 Moss 回答「`cc-moss find` 要读的数据库被我的沙箱挡住了，打不开」；<br>3. **`moss act` 动作不全**：`cmd/act.rs` 仅 13 个动作，无 `inspect`/`restart`/`restart-cancel`/`adopt`/`unarchive`/`send`/`note`，`moss-doctor` 多数故障只能让用户回终端手动执行 | 补齐受控诊断代理 `moss inspect`、扩展 `moss act` 动作、增加 TCC 主动检测与防污染护栏（双后端共用） |
| **D5** | 面向远程 Slack Bot 整机托管的「管家模式 / 主人模式」双模式架构 | 用户 2026-12-01 需求：「如果后期希望将 ccmoss 接入到用户的 Slack Bot……将整台电脑托管给 ccmoss 去管理，那么 ccmoss agent 就是这台电脑的主人（主人模式）……当然如果能够支持两种模式切换也更好：管家模式（受控）/ 主人模式（完全控制）」 | 新增正交维度 `[moss] mode = "steward" \| "host"`，解耦安全策略与后端实现，确立远程托管的权限、审计、TCC 与紧急制动底座 |

## 二、S0 复发检查（`.sdd/archive/`）

对 `.sdd/archive/` 执行关键词扫描（`K7`、`TCC`、`沙箱`、`sandbox`、`moss-guard`、`headless`、`session_id`、`process_binding`、`SessionEnd`），识别出 4 类历史复发风险，本迭代按架构级问题从源头规避：

| 历史问题 | 归档出处 | 上次修法与局限 | 005 架构规避要求 |
|---|---|---|---|
| **R1：launchd 进程树缺少 macOS TCC（K7）** | `archive/20261201-004-moss-agent/notes/T2.2-design.md`、T2.1 日志 | 仅把 Moss 家目录放在 `~/.local/state/cc-moss/moss/` 绕开 `~/Documents`，未解决 daemon 访问受保护目录或拉起默认 tmux server 时的 TCC 缺失 | `doctor` 实测受保护目录 `readdir`；禁止无 TCC daemon 拉起默认 tmux server；主人模式给出显式 TCC 授权与状态核验（并预留签名 App 宿主代理演进接口） |
| **R2：无头进程被误收编（F20）** | `archive/20261201-004-moss-agent/PLAN.md` L275 | Claude 侧通过检查进程 argv `-p`/`--print` 过滤 | `agy` 侧从第一天起就在钩子与对账两端过滤 `-p`/`--print`/`--prompt`/`acp`/`remote-control` 无头进程 |
| **R3：沙箱内 Moss 读不到所需上下文（F37 / F44）** | `archive/20261201-004-moss-agent/PLAN.md` L334, L344 | 逐次打补丁写 `sessions.json`、`facts.json`、`moss act find` | 抽象统一的「守护进程诊断/行动代理」契约（`moss inspect` + `moss act`），且 `steward` 与 `host` 模式显式声明每项能力的边界，不再零散打补丁 |
| **R4：进程身份与会话 ID 漂移（F41 / F52 / T2.14 / T2.33）** | `archive/20261201-004-moss-agent/PLAN.md` L444, L567 | 改为持久 `process_bindings` + 活进程窗格归属核验 | `agy` 适配器同样接入 `pid + pid_start + process_bindings` 机制，绝不单靠命令行参数或历史快照判活/打标 |

## 三、S0 并行检查

- 仓库主干最新提交：`b17e8ba`（`v0.3.17`，2026-11-24），无并行进行中的多 Agent 或 `agy` 相关分支/PR。
- 已完成前置动作：`chore/archive-sdd-001-004`（`b0f562e`）已将 `001`–`004` 归档并提升 `design-voice.md` 至 `.sdd/design-voice.md`；本迭代分支为 `feature/005-agy-support`。
