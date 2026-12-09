# PLAN：004 Stage 3 Moss agent（4 Phase × 11 Task + R1）

## 配套文档
- 权威设计：`DESIGN-moss-agent.md`（D1–D4 已拍板，A1–A18，C1–C9）
- 立项依据：`notes/drivers-evidence.md`；现状：`notes/current-state-baseline.md`；锚点：`notes/anchors.md`（2026-10-18）
- 外部事实：`notes/claude-code-facts.md`、`notes/slack-presence-facts.md`；参考：`notes/reference-study.md`
- 图：`diagrams/architecture-moss-agent.html`、`diagrams/sequence-ask.html`

## 铁律
- 本 PLAN 只编排不实施；每个任务先有 spec（`tasks/draft/` → gate → `todo/`）再动代码
- 实施落 `feature/004-moss-agent` 的子分支，走 PR squash 合入 `main`（`.sdd/config.md` `{REPOS}`）
- 合入前跑 CI 同款：`cargo fmt --all --check && cargo clippy --all-targets -- -D warnings && cargo test --all`，
  App 侧 `apps/macos/scripts/swift.sh test`，官网改动 `pnpm -s build && pnpm -s test`
- 端到端只用独立 tmux socket + 临时 HOME + `CC_MOSS_STATE_DIR`，不碰真实会话与 `~/.claude`
- 公开仓：不写参考项目名、主机名、账号、token
- 文案中英双语、遵守 `002-menubar/notes/design-voice.md`；README 与 guide 中英同改

## 总览

| Phase | 主题 | Task | 版本 | 价值 |
|-------|------|------|------|------|
| P1 | 放手干 + 替你接住问题（MVP） | T1.1–T1.4 | 0.3.0（与 P2 合发） | 新会话不再卡权限；选择题不用进会话就能答 |
| P2 | Moss 住进来 | T2.1–T2.6 | 0.3.0；T2.5、T2.6 → 0.3.1 | 常驻守护、能和 Moss 对话、一键体检、会话归档、换供应商原地重开 |
| P3 | Moss 派活 | T3.1 | 0.4.0 | Moss 自己挑目录起 bypass 会话、做完回报 |
| P4 | Slack 与路由 | T4.1–T4.2 | 0.5.0 | 团队在频道里用 Moss；人不在时问题转到 Slack |
| R | 收口 | R1 | — | 整迭代重型评审 |

## 依赖图

```
P1  T1.1 探针 ──► T1.3 代答中枢 ──► T1.4 桌面答题
    T1.2 bypass 默认（独立，与 T1.1 并行）

P2  T2.1 守护进程 ──► T2.2 Moss 常驻 ──► T2.3 和 Moss 对话 ──► T2.4 Doctor（另需 T1.3）
P3                                        T2.3 + T1.3 ──► T3.1 派发
P4                                        T2.3 ──► T4.1 Slack ──► T4.2 在场与路由（另需 T1.4）
R1 ◄── 全部
```

- **关键路径**：T2.1 → T2.2 → T2.3 → T4.1 → T4.2
- **并行窗口**：第一波 T1.1 ∥ T1.2 ∥ T2.1（三者无依赖）；T1.3 等 T1.1 的探针结论；P2 链可与 P1 后半并行
- 每个 Phase 收尾发一个小版本（总览「版本」列）；发版沿用 release-protocol 与 0.2.x 的流程

## 任务

### T1.1 代答探针
- 目标：用真 Claude Code 定下三件事，结论写 `notes/ask-probe.md`：
  ①AskUserQuestion 的答案怎么回填（`updatedInput` 带答案 / `deny` + 理由当答案，两条都试）；
  ②bypass 下 PermissionRequest 是否触发；③代答 hook 超时或不表态后，会话是否照常显示自己的提示
- 文件：`notes/ask-probe.md`、探针脚本放 scratch（不入库），必要时 `notes/` 附录记录原始输入输出
- 内容：临时 HOME + 独立 tmux socket，起真 `claude` 会话，挂最小 PreToolUse / PermissionRequest hook，引导它调用 AskUserQuestion
- 验收：三问各有「行 / 不行 + 原始证据」；给 T1.3 选定回填方式
- commit：`docs(sdd): ask probe for answering AskUserQuestion`
- 依赖：无

### T1.2 新会话默认 bypass
- 目标：命令行与 App 起的新会话默认 bypass；`--safe` 单次普通模式；不卡在首次警告框
- 文件：`crates/moss-core/src/config.rs`（`[claude] permission_mode`）、`crates/cc-moss/src/cmd/new.rs`、
  `crates/moss-core/src/launch_args.rs`、`crates/moss-core/src/settings_json.rs` + `cmd/install`（受管写入 `skipDangerousModePermissionPrompt`）、
  `cmd/doctor`（检测管理策略禁用 bypass）、`apps/macos/Sources/MossKit/NewSession.swift`、`apps/macos/Sources/CCMoss/SessionForms.swift`、
  通用设置页、`docs/guide*.md`、`CHANGELOG.md`
- TDD：配置默认值与解析；`new` 的 claude 命令行（默认 / `--safe` / `default_args` 叠加不重复）；受管写入可撤销；策略禁用时退回
- 验收：临时 HOME 下 `new` 与 App 表单起的会话都带 bypass；tmux 里不出现警告框；`--safe` 不带
- commit：`feat: new sessions start in bypass mode`
- 依赖：无

### T1.3 代答中枢（CLI）
- 目标：会话问选择题（或 `--safe` 会话问权限）时，问题被完整记下，任何一方答了就交回会话；不开或没人接手时行为和现在一样
- 文件：`crates/cc-moss/src/cmd/hook.rs`（新子命令 `hook ask`，独立契约）、`crates/moss-core/src/ask.rs`（新：ask 文件协议）、
  `crates/cc-moss/src/cmd/ask.rs`（新：`ask list|answer|watch --json`）、`settings_json.rs`（登记 PreToolUse(AskUserQuestion) 与 PermissionRequest）、
  `crates/cc-moss/tests/fixtures/fake-claude`（能发 PreToolUse 并读回 hook 输出）、e2e 测试、guide
- TDD：ask 文件读写与先答者胜（`O_EXCL`）；超时 / 出错不表态；PostToolUse 到达即撤回；按 T1.1 定的方式回填；开关关闭时立即返回
- 验收：假 claude e2e：问 → `ask answer` → 会话收到答案；超时走原生提示；代答 hook 不影响现有 6 个 hook 的耗时
- commit：`feat: catch a session's question and answer it from outside`
- 依赖：T1.1

### T1.4 桌面答题
- 目标：面板和小莫上直接答会话的问题；「它在等你」时能直接回一句
- 文件：`apps/macos/Sources/MossKit/`（ask 解码与监听）、`apps/macos/Sources/CCMoss/`（面板答题卡、`PetBubble` detail 区、通知动作、设置「替会话接住问题」与等待时长）、
  `AlertRouter.swift`（ask 也只去一处）、`Render.swift`（离屏渲染四种卡片）、guide、官网截图
- TDD：ask 解码；卡片状态（单选 / 多选 / 自由输入 / 允许拒绝）；路由；答完撤回
- 验收：离屏渲染四种卡片；`--click` 探针点选后 `ask answer` 被调用；真机：在面板答完，会话继续
- commit：`feat(app): answer a session's question from the panel or Mo`
- 依赖：T1.3

### T2.1 守护进程
- 目标：`cc-moss daemon` 由 launchd 托管常驻，挂了自动回来；App 退出不影响它
- 文件：`crates/cc-moss/src/cmd/daemon.rs`（新：`run|start|stop|status`）、`crates/moss-core/src/daemon/`（单实例锁、状态文件、日志轮转、重启阶梯）、
  LaunchAgent plist 生成与 `install` / `uninstall`、`doctor`、App 设置新页「Moss」（守护进程状态、开关）
- TDD：plist 生成；单实例锁；重启阶梯计时；状态文件
- 验收：`kill -9` 后 launchd 拉回；`daemon status` 准确；卸载干净
- commit：`feat: a resident cc-moss daemon under launchd`
- 依赖：无

### T2.2 Moss 常驻
- 目标：Moss 是一个一直在的会话，列表里固定显示、结束不掉，被杀后自动恢复并读台账接着干
- 文件：`crates/moss-core/src/moss/`（新：档案模板布置与受管升级、会话拉起、判活）、模板目录（CLAUDE.md、SECURITY、IDENTITY、SOUL、USER、journal、memory、`.claude/settings.json` 防护 hook、skills 骨架）、
  `cmd/daemon`（守护 Moss）、`pick` / `close` / 面板（保护 Moss）、App 面板固定行
- TDD：模板布置不覆盖用户改过的文件；防护 hook 拒绝改自身 settings / 写目录外；判活宁漏不误杀；阶梯重启
- 验收：独立环境下守护进程拉起 Moss；`tmux kill-session` 后按阶梯回来且读了台账；`pick` 与面板里结束不了
- commit：`feat: Moss, a resident session cc-moss keeps alive`
- 依赖：T2.1

### T2.3 和 Moss 对话
- 目标：在面板里和 Moss 说话、看它回复；Moss 知道各会话的动态（需要你 / 断了 / 做完了）
- 文件：`crates/moss-core/src/moss/inbox.rs`（注入 + 回读确认）与 `reply.rs`（Stop 标记 + 对话记录认领，带降级）、事件摘要批处理、
  `moss-sessions` skill、App 面板「Moss」对话视图、回复控制标记解析（`[[silent]]` `[[buttons:]]`）
- TDD：注入确认与重试；认领回复（含格式变化时降级）；摘要合并与限频；控制标记
- 验收：独立环境下发一句话 → 面板显示 Moss 回复；会话断了 30 秒内 Moss 知道
- commit：`feat: talk to Moss from the panel`
- 依赖：T2.2

### T2.4 Doctor
- 目标：一键让 Moss 体检会话：能直接整理的整理，要问的先问
- 文件：`cmd/doctor`（新 `--sessions --json`）、`moss-doctor` skill（预制 prompt）、需要的整理命令（批量关闭 / 补名字 / 便条）、
  面板「让 Moss 体检」入口、每天一次的定时（可关）
- TDD：会话事实各类判定；破坏性动作必经 ask
- 验收：演示数据下体检报告与预期一致；关闭类动作先弹问题
- commit：`feat: Moss checks up on your sessions`
- 依赖：T2.3、T1.3

### T3.1 派发
- 目标：Moss 能自己起一个 bypass 会话去干活：挑目录、拿不准问你、做完回报来源
- 文件：`crates/cc-moss/src/cmd/dispatch.rs`（新：`dispatch` 与 `dispatch resolve`）、`audit.jsonl`、暂停开关（设置与命令）、
  `moss-dispatch` skill（L0–L3 分级）、Moss 防护 hook 的「产出文件必派发」规则、完成回报
- TDD：目录候选打分；低置信度走 ask；审计行；暂停时拒绝；完成事件回到来源
- 验收：独立环境下 Moss 收到任务 → 派发 → 子会话 Stop → Moss 回报
- commit：`feat: Moss hands work to new sessions`
- 依赖：T2.3、T1.3

### T4.1 Slack
- 目标：Moss 绑定到一个 Slack App，在允许的频道里被 @ 时回复（只回频道，不接私聊），带自定义人设
- 文件：`crates/moss-core/src/slack/`（Socket Mode：连接、ack、重连、去重；Web API：发消息、线程）、钥匙串存 token、
  App 设置「Slack」页（预填 manifest 链接、粘贴 token、允许的频道、提醒频道、人设名字与头像）、guide
- TDD：信封 ack 与去重（录制样本）；频道过滤（私聊、非允许频道、bot 自己的消息都忽略）；人设字段
- 验收：开发用工作区里 @Moss 得到线程回复；私聊无响应
- commit：`feat: Moss on Slack`
- 依赖：T2.3

### T4.2 在场与路由
- 目标：问题和提醒送到你在的地方：在场去桌面，离开或锁屏去 Slack；绑定 Slack 后桌面安静；小莫可一键回到桌面
- 文件：`crates/moss-core/src/presence.rs`（空闲秒数、锁屏、睡眠、状态机）、路由（守护进程内，`AlertRouter` 迁移或对齐）、
  Slack 端 ask 渲染（Block Kit）与回答回写、撤回、App 设置「交给谁」、小莫菜单「回到桌面」、菜单栏待答数
- TDD：在场状态机（含回到在场的防抖）；路由表；状态变化时重新路由未答的 ask；两边先答者胜与撤回
- 验收：模拟空闲 / 锁屏下 ask 去向正确；Slack 点按钮后会话继续、桌面卡片撤回
- commit：`feat: questions follow you between the desktop and Slack`
- 依赖：T4.1、T1.4

### R1 收口评审
- 目标：整迭代重型评审（安全维度必有：bypass、代答 hook、Moss 权限、Slack token 与频道）+ 交付报告四桶
- 依赖：T1.1–T4.2

### T2.7 恢复模型请求探针
- 目标：本机假 API 验证恢复优先级、同一会话与历史保留；F42 实现前置。
- 依赖：T2.6；先验证再实施，用户 2026-10-21 批准。

### T2.8 显式渠道模型与重开队列
- 目标：依据 T2.7 实测，实现模型策略、队列保持/取消与诚实恢复反馈；F42。
- 依赖：T2.7；spec 随探针结论冻结。

### T2.9 重开交互与视觉
- 目标：文字状态、行内目标模型说明、一键应用、通用重开菜单；F43。
- 依赖：T2.8 契约冻结；先 TDD，再离屏明暗验收。

### T2.20 Moss 的跳过警告写进本地级设置（F59a）
- 目标：Moss 启动不再停在 bypass 警告框；键写在 Claude Code 认的本地级设置里
- 依赖：—；设计 `notes/round-0310-design.md`

### T2.21 Moss 卡在确认框时如实报告（F59b）
- 目标：识别 Moss 窗格里的确认框，`moss status` 报 `blocked` 与原因，Moss 页不再无限「发送中…」，给「打开 Moss 的窗口」
- 依赖：T2.20

### T2.22 收件箱：你的消息先送、动态去旧并带时间（F60、F63）
- 目标：你的消息优先；同会话动态合并、超过 6 小时丢弃、超过 15 分钟带时间；已有待送体检时不再加
- 依赖：—

### T2.23 同名会话自动加编号（F61）
- 目标：分叉或后台接手产生的新会话与开着的会话重名时加 `-2`、`-3`，补名不改回
- 依赖：—

### T2.24 没说过话就退出的会话直接关掉（F62）
- 目标：各条退出路径统一关掉从没说过话的会话；对账关掉现有的这类行
- 依赖：—

### T2.25 信任此文件夹默认选 No 时也替 Moss 选 Yes（F64）
- 目标：信任框不管默认选哪项都替 Moss 选 Yes 再确认，No 被选中时绝不按回车；处理不了就报卡住
- 依赖：T2.21

## Kanban

| Task | 仓 | 依赖 | 状态 | SDD | 验收锚点 |
|------|----|------|------|-----|----------|
| **T1.1** 代答探针 | cc-moss | — | ✅ Done | done/T1.1-ask-probe.spec.md | 三问各有证据，选定回填方式 |
| **T1.2** 新会话默认 bypass | cc-moss | — | ✅ Done | done/T1.2-bypass-default.spec.md | 新会话带 bypass、不卡警告框 |
| **T1.3** 代答中枢（CLI） | cc-moss | T1.1 | ✅ Done | done/T1.3-ask-broker.spec.md | 假 claude 问答闭环、超时走原生 |
| **T1.4** 桌面答题 | cc-moss | T1.3 | ✅ Done | done/T1.4-desktop-answer.spec.md | 面板答完会话继续（侧栏 + 待处理页 + 小莫气泡，真机验收通过） |
| **T2.1** 守护进程 | cc-moss | — | ✅ Done | done/T2.1-daemon.spec.md | kill -9 后自动回来 |
| **T2.2** Moss 常驻 | cc-moss | T2.1 | ✅ Done | done/T2.2-moss-resident.spec.md | 杀掉后阶梯恢复、列表里结束不了 |
| **T2.3** 和 Moss 对话 | cc-moss | T2.2 | ✅ Done | done/T2.3-talk-to-moss.spec.md | 面板发一句、看到回复（AMEND-1～4，真机验收通过） |
| **T2.4** 体检 | cc-moss | T2.3,T1.3 | ✅ Done | done/T2.4-moss-fixes.spec.md | 能修的直接修、要定的弹选项、体检简报 |
| **T2.5** 会话归档与清理 | cc-moss | T2.4 | ✅ Done | done/T2.5-archive.spec.md | 30 天不用自动归档；清理经 Moss 确认、对话记录进废纸篓 |
| **T2.6** 换供应商后原地重开 | cc-moss | T2.4 | ✅ Done | done/T2.6-provider-switch.spec.md | 能热生效的只提示；要重开的一键原地重开，pane 不变、忙的等这轮结束 |
| **T2.7** 恢复模型请求探针 | cc-moss | T2.6 | ✅ Done | done/T2.7-model-probe.spec.md | 首个主请求模型、同 ID 与历史保留 |
| **T2.8** 渠道模型策略与队列 | cc-moss | T2.7 | ✅ Done | done/T2.8-provider-model.spec.md | 显式目标模型、排队保持与取消 |
| **T2.9** 重开交互与视觉 | cc-moss | T2.8 | ✅ Done | done/T2.9-restart-ux.spec.md | 文字状态、目标模型、一键应用与普通重开 |
| **T2.10** API失败与恢复信号 | cc-moss | T2.7 | ✅ Done | done/T2.10-api-failure.spec.md | 实际错误去重、成功恢复、旧会话不漏检 |
| **T2.11** 嵌套终端安全重开 | cc-moss | T2.8 | ✅ Done | done/T2.11-nested-restart.spec.md | 同TTY安全重开、PTY独立确认重建 |
| **T2.12** 目标模型响应证据 | cc-moss | T2.8,T2.10 | ✅ Done | done/T2.12-model-evidence.spec.md | 新epoch成功消除模型误报、removed与故障保留 |
| **T2.13** 退出确认与单一终态 | cc-moss | T2.11,T2.12 | ✅ Done | done/T2.13-restart-lifecycle.spec.md | 旧进程退出前零新启动、超时不重试、单loading与单错误呈现 |
| **T2.14** 同进程恢复身份一致性 | cc-moss | T2.13 | ✅ Done | done/T2.14-resume-identity.spec.md | A→B恢复后操作可用，严格证据关联、跨代次拒绝 |
| **T2.15** MCP启动来源保真 | cc-moss | T2.14 | ✅ Done | done/T2.15-mcp-launch-source.spec.md | unset/explicit不混淆，未知或不可回放在退出前拒绝 |
| **T2.16** 面板当前状态与操作层级 | cc-moss | T2.15 | ✅ Done | done/T2.16-panel-current-state.spec.md | 搜索返回最新会话，正常渠道无强告警CTA |
| **T2.17** 旧会话来源选择 | cc-moss | T2.15,T2.16 | ✅ Done | done/T2.17-restore-source-choice.spec.md | typed来源错误、单次选择、零隐式授权 |
| **T2.18** 恢复选择布局重整 | cc-moss | T2.17 | ✅ Done | done/T2.18-restore-choice-layout.spec.md | 单标题、轻量选择、相邻取消与唯一找回 |
| **T2.19** 原来源优先与异常更换 | cc-moss | T2.18 | ✅ Done | done/T2.19-source-first-restore.spec.md | 有效原源直接恢复，灰路径，异常才更换 |
| **T2.20** Moss 跳过警告写本地级 | cc-moss | — | ✅ Done | done/T2.20-moss-bypass-local.spec.md | 隔离环境真 Claude Code 不出警告框 |
| **T2.21** Moss 卡住如实报告 | cc-moss | T2.20 | ✅ Done | done/T2.21-moss-blocked.spec.md | 窗格有确认框时 status 报 blocked、页面给打开窗口 |
| **T2.22** 收件箱优先与去旧 | cc-moss | — | ✅ Done | done/T2.22-inbox-order.spec.md | 你的先送、动态合并过期带时间、体检不重复 |
| **T2.23** 同名自动加编号 | cc-moss | — | ✅ Done | done/T2.23-unique-names.spec.md | 分叉行得 -2，补名不改回 |
| **T2.25** 信任框默认 No 也选 Yes | cc-moss | T2.21 | ✅ Done | done/T2.25-trust-prompt-yes.spec.md | 选中 No 时先移到 Yes 核对再回车，处理不了报卡住 |
| **T2.24** 没说过话的会话退出即关 | cc-moss | — | ✅ Done | done/T2.24-silent-sessions.spec.md | 三条退出路径与对账都关掉，有对话的不受影响 |
| **T2.26** 批量重启回执按记录定位 | cc-moss | T2.6 | ⬜ Backlog | — | 同对话多个运行副本的回执逐记录匹配，不误报失败 |
| **T2.27** 既有活跃副本清理的身份保护 | cc-moss | T2.14 | ⬜ Backlog | — | 清理写入前复核身份和恢复声明，不用旧快照关闭新状态 |
| **T2.28** 名称冲突的显式记录定位 | cc-moss | — | ⬜ Backlog | — | 无 tmux 的同对话副本与记录 ID 名称冲突仍有安全定位通道 |
| **T2.29** 旧 Done 视觉与真机证据补齐 | cc-moss | — | ✅ Done | — | 16 条未勾验收逐条补证，不能以 Done 或已发布替代 |
| **T2.30** 面板关着时工作小环不耗 CPU | cc-moss | — | ✅ Done | done/T2.30-working-ring-cpu.spec.md | 面板隐藏时小环停转、改由 Core Animation 转，App 空闲 CPU 42%→0.1% |
| **T2.31** `ls --json` 不再逐会话起 ps | cc-moss | — | ✅ Done | done/T2.31-ls-json-speed.spec.md | 89 条会话 1.55 秒→0.05 秒，ps 186 次→1 次；工作目录不再超时误报 |
| **T2.32** tmux 会话打上 `@managed-by cc-moss` | cc-moss | — | ✅ Done | done/T2.32-managed-by.spec.md | 新建 / 恢复即带标记；旧会话列会话时补上；只设会话级选项 |
| **T2.33** 核实活进程归属再打标，并清理过期标记 | cc-moss | T2.32 | ✅ Done | done/T2.33-verify-tmux-owner.spec.md | server 重启重用 `$N` 不再误标；过期 `@managed-by cc-moss` / `@cc-moss-name` 自动撤回；他工具标记不碰 |
| **T3.1** 派发 | cc-moss | T2.3,T1.3 | ⬜ Backlog | — | 派发 → 完成 → 回报 |
| **T4.1** Slack | cc-moss | T2.3 | ⬜ Backlog | — | 频道 @Moss 有线程回复、私聊不回 |
| **T4.2** 在场与路由 | cc-moss | T4.1,T1.4 | ⬜ Backlog | — | 离开时问题去 Slack、答完桌面撤回 |
| **R1** 收口评审 | cc-moss | T1.1–T4.2 | ⬜ Backlog | — | 评审报告与交付四桶 |

## 日志
- G1：设计批准 approved-by=user date=2026-10-18
- G2：编排确认 approved-by=user date=2026-10-18（「确认，开始第一波」）
- G3：T1.1、T1.2、T2.1 spec 过 `sdd-gate.sh`（2026-10-18）
- T1.1 ✅ 2026-10-18：探针结论 `notes/ask-probe.md`（f150399），controller 抽查 verify 全绿
- DESIGN-AMEND: A5 等待 90s→300s、A6 回填定为 PermissionRequest + updatedInput.answers、K1 改写 reason=T1.1 实测 approved-by=controller（不弱化任何验收，按探针事实修订）date=2026-10-18
- AMEND: T1.2 `--safe` 同时去掉 default_args 里的权限参数（加强，不弱化）reason=「--safe = 这一次普通模式」 approved-by=controller date=2026-10-18
- T1.2 ✅ 2026-10-18：CI 同款 522 通过、Swift 297 通过；controller 复跑 verify 9 项全绿
- T2.1 合入档案分支 1020d6c（合并树 CI：Rust 553、Swift 302 全绿）；真机：独立 probe label + 临时状态目录，`kill -9` 后约 22 秒由 launchd 拉回、单实例第二份退出 1、已清理；发现 K7（TCC），程序在 `~/Documents` 下会被卡住
- 2026-10-18 教训：T1.3 真机补测的两个 claude 会话加载了用户全局的 cc-moss hook，登记进用户真实 registry，探针结束后显示为「断了」，用户发现。已 `cc-moss close <session_id>` 清理。规避：探针启动真 claude 一律带临时 `CC_MOSS_STATE_DIR`（已写入派发纪律）。
- 2026-10-18 教训补充：临时 `CC_MOSS_STATE_DIR` 只挡 hook；用户 App / `ls` 刷新时经 `claude agents --json` 收编所有正在跑的 claude，探针会话仍进真实 registry（T1.3 修复的 I5 探针）。更早 T1.1 的两个探针会话被 kill 后显示「断了」、被「找回」进用户默认 tmux 一直运行。经用户同意结束并 close。规避：探针 claude 一律 `/exit` 正常退出、`ps` 确认无残留、报告列出全部 session_id，controller 事后核对清理
- T2.1 ✅ 2026-10-18：评审 I1–I4、M1–M12 已修（10 个回退必红变异全红）；合并树 CI Rust 599、Swift 303 全绿；M13 转 T2.2
- T1.2 → main：PR #36（45d7ce4），CI 全绿，用户授权「T1.2 好了就合并」
- T1.3 ✅ 2026-10-18：评审 I1–I4 + Minor 已修（变异全红），I5 探针：Claude Code 采用第一个给出决定的 PermissionRequest hook，不拖住用户的 hook；合并树 Rust 630 全绿
- AMEND: T1.3 契约（asks/done、临时文件 + hard_link 落地、`invalid-answer`、`tool.input_hash`）reason=评审修复 approved-by=controller（派发时预先批准）date=2026-10-18
- T2.2 合入档案分支 c7aaaab（合并树 Rust 666、Swift 309 全绿），独立评审中。真机：全新目录以 bypass 启动 Claude Code 2.1.302 不出现「信任此文件夹」与 bypass 警告框，直接可输入（Moss 首次启动不会卡）；探针按规则 `/exit`，被 reconcile 收编的一条已 close
- 裁决（T2.2）：`daemon stop` 由 CLI 一侧顺带停掉 Moss（升级的 kickstart 不停）；网站 FAQ「联网」一条补上 Moss 用你的 Claude Code 登录（与 guide 一致），T2.2 修正轮做
- T1.4 合入档案分支（合并树 Rust 670、Swift 362 全绿；高负载下两次全量各有带时限用例超时，单独与负载降后全量均绿）；裁决：`ask answer --json`（契约加项）；顺带修 T1.3 临时文件名在线程间撞名导致 `first_answer_wins` 偶发失败。待真机验收（真 Claude Code 在面板答一道题）
- T2.2 ✅ 2026-10-18：评审 I1–I10、M1–M10 已修（变异全红），Moss 的 Bash 进 Claude Code 沙箱并经真机探针确认；合并树 Rust 692、Swift 364 全绿；探针 4 个 claude 会话已在用户 registry 里 close，遗留测试 tmux 已关
- 裁决（T2.2 → T3.1）：沙箱里的 Moss 连不上 tmux；派发、发消息等需要 tmux 的动作**由守护进程代办**（Moss 写请求，守护进程校验、执行、审计），不把命令放出沙箱 approved-by=controller date=2026-10-18

- AMEND（T2.2 → T2.3 实施中，用户发起 2026-10-19）：「置顶怎么有两部分？… Moss agent 默认应该藏起来吧？因为 moss agent 有自己专门的 sidebar 菜单和单独的面板了」→ 会话列表不再固定显示 Moss 行（T2.2「App 面板固定行」作废），Moss 的提醒走侧栏点、待处理与小莫；`pick` / `close` 的保护不变 approved-by=user date=2026-10-19

### 2026-10-19
- P1 先发：从 main 开 `release/p1`（T1.3 + 修正 + T1.4，去掉 Moss 相关）装到本机真机验收；用户反馈后加：面板侧栏（会话 / 待处理 / Moss）、「待处理」队列页、小莫答题气泡重做、面板关闭时把题交给小莫；PR #34 的点击 / 行按钮修复并入。随后 `release/p1` 并回本分支
- T2.3 开工（G3 过 gate；用户批准三条默认口径）。Rust（inbox / 认领 / 动态摘要 / 控制标记）与 App（Moss 页）两路并行，独立评审 0 Critical / 5 Important / 8 Minor 全修；真机：Moss 加载用户 MCP 启动慢 → `--strict-mcp-config`；输入框没画出就粘贴 → 就绪判断
- T2.3 AMEND-1 内置动作优先、打字收进键盘图标；AMEND-2 Claude Code 命令（/usage /status 等）截屏回传，`/usage` `/status` 图形卡片，按账号类型（订阅 / API / 云）推荐；AMEND-3 统一快捷栏（按用量排序 + Moss `[[quick:]]` 推荐）；AMEND-4 会话搜索增强 + 「让 Moss 帮你找」+ `[[sessions:]]` 会话卡片
- T2.3 真机修正：Markdown 块级渲染、气泡 10 分钟内合并、对话分页 30/100、长回复折叠、动态灰字不显示、只回「做完了」的动态强制静默、残留输入自动清、上下文 500k（`CLAUDE_CODE_AUTO_COMPACT_WINDOW=500000`）、加载状态、自动滚到底
- T2.4 体检开工：`doctor --sessions --json` 事实、守护进程代办通道 `moss act`（要点头的动作核对你的回复）、每天体检、体检简报、整理会话补名字 / 改正名字 / `sync-names`
- 性能：App 刷新约每秒一次（读 registry 产生的 -wal/-shm 与名字扫描写入自我唤醒）→ 写入时碰 `registry.changed`、App 只盯它，面板开 1.5 秒 / 关 5 秒最小间隔，`claude agents` 每 30 秒一次；实测 30 秒 30 次 → 40 秒 3 次
- tmux 名保留原名（中文、大小写、emoji），只换 tmux / shell 不认的字符（`notes/session-names.md`）
- 会话页体验：发送中锁定、发送后跟随、置顶分组（一张扁平列表修复悬停卡住）、点击行展开回复并预填 Claude Code 的下一句建议（`cc-moss suggest`，缓存按轮次 + 10 分钟）、齿轮统一 App 菜单、面板高度三档、Moss 退出会话列表、「移进 tmux / 整理并移进 tmux」（`cc-moss adopt`，进行中）
- 教训：替换开发版 CLI 时用 `cp` 原地覆盖正在运行的二进制，macOS 签名缓存失效、所有钩子被 SIGKILL 约 2 分钟。规避：一律 `cp` 到临时名再 `mv`
- 教训：真机探针起的 claude 会被 `claude agents` 收编进真实 registry、Moss 随之播报「断了」。规避：探针结束立刻 close 并核对
- 2026-10-19 收尾评审两轮：R1（Rust / App / 安全三路）与 R2（代码 + 安全复核）全部已修；R2 安全复核新发现 4 项 TOCTOU（文件工具竞态、actions 目录替换、profile --from、同意绑定不可见提议）与 `~/.claude.json` 读取，均已修；复核再报两处遗留（改名冒充确认按钮、`~/.claude.json*` 备份）也已修
- T1.4 ✅ T2.3 ✅ T2.4 ✅ 2026-10-19：真机验收（冷启动链接、历史卡片回执、会话卡片状态、提及徽标）通过，spec 归位 done/
- 版本裁决 2026-10-19：P1 未单独发版，与 P2 合发 0.3.0；T2.5 归档（用户新需求）发 0.3.1；P3→0.4.0、P4→0.5.0
- 2026-10-19 收尾期真机反馈并入 0.3.0：冷启动链接面板（激活 + 屏外定位）、历史会话卡片缩成回执、多题问题每题可自写（`--text N:TEXT`）、「推荐」标签、加载圈漂移
- STAGE-CLEAN: 2026-10-19 commits=[cc-moss:分支内保留，PR #35 squash 合入 main] review=[fixed:R1 全部 + R2 代码 10 + R2 安全 5+2 held:0] artifacts=0 kanban=ok
- 反馈车道 F1–F3（Moss 设置：Finder 打开家目录、去技术化文案、引导去快捷操作）延后到下一轮
- 2026-10-20：其他设备升 0.3.0 时发现 `remember` 插件的 `claude -p` 摘要被 `claude agents` 报成 interactive、经对账收进 registry（一台 118 条、一台 19 条）；修复 `fix/headless-adopt`（对账读进程参数、跳过 `-p`/`--print`，自动名不分大小写）并入 0.3.1
- 2026-10-20：用户新需求「cc-switch 换供应商后不用退出会话」→ 实测（`notes/provider-switch-probe.md`）：第三方之间热生效，删键 / 换固定模型要重开；立 T2.6，并入 0.3.1；T2.5、T2.6 过 G3
- AMEND-1 T2.5 2026-10-20（加宽，不弱化）：App 会话行为「没在运行」的会话加「归档」行内操作（spec 只写了 CLI `archive`）；`ls --json` 列出全部会话并带 `archived_at`，由 App 过滤。接口契约统一写在派发纪律里，两路 agent 并行实施
- 2026-10-20：T2.5、T2.6 实施完（Rust 305d615 / 91d16eb，App b6c4581 / 5cdd5d5，docs b279669）。verify 全有同名测试，spec 列出的变异全部变红；macOS Rust 864 + Swift 744 全绿；本地 Linux（rust:1.89 + tmux 3.5）除 moss_chat_e2e 4 项外全绿，这 4 项在 main 上同样失败，属本地镜像环境问题，另查。开发版已装本机，待真机验收（cc-switch 第三方↔第三方、切回官方各一次；归档与清理）
- 行为变化（rust-031，controller 认可）：restore / restart 占位后 60 秒内进程退出只改状态、不记 `interrupted` 事件，避免重开时误报「断了」
- 2026-10-20 真机反馈并入 0.3.1：F22 Moss 确认按钮折行不截断；F23 会话等你处理改为 Moss 页一张实时「等你处理」卡、Moss 不再播报（用户选定方案）；F24 Moss 跟随 API 供应商（0.3.0 回归：`--setting-sources project` 丢了用户 env）——供应商键写进 Moss 家 `.claude/settings.local.json`（600），沙箱 denyRead 该文件，真机 claude 实测更具体的 denyRead 压过 allowRead ["."]（cat 被拒）；另含结束并归档、拿回来的已结束会话回到列表、后台任务通知不当最后一句、齿轮菜单与关于页重排、回到底部朦胧条
- AMEND-2 T2.6 2026-10-20（精确化，不弱化；来自 rev031-rust M6/M9/M10）：(a) 重开判据 = 删键，或 env `ANTHROPIC_MODEL` 变了；顶层 `model`（`/model`）不再要求重开，重开时只在 env 指定了 `ANTHROPIC_MODEL` 才去掉 `--model`；(b) 每个会话对照它启动时读的那份 settings（钩子记录路径），守护进程同时盯这些文件，与 `[claude] config_dir` / `CLAUDE_CONFIG_DIR` / `~/.claude` 不一致时 doctor 提醒；(c) 重开队列记尝试次数，3 次失败放弃并记 `restart-failed` 事件，`--stale` 或抢占失败入队的条目在切换已生效后丢弃。R-RUST 合入 ea6672d…877d015；H1、L11 偏差 controller 认可（L11 改为写事务内重读 slot 比对，不加 `status <> 'running'`，以免崩溃会话无法自动归档/清理）
- 2026-10-20：R-SEC 合入（04c5750…c388837：SM1 Moss 的 key 走 `cc-moss moss provider-key`、SM2 Moss 归档要同意 + `archived_by`、SL1–SL6、信任提示、headless 精确读 argv）；ls_cli 偶发红定位为 macOS 首次执行新写脚本的检查超过 `claude agents` 3 秒，测试先预热桩（4a246a6，修前 3/16 红、修后 0/12）。合并树：macOS Rust 902 + Swift 803 全绿；Linux 本地 898/902，moss_chat_e2e 4 项为本地镜像环境问题（GitHub CI ubuntu 上通过）。开发版已装本机，doctor / Moss / 列表抽查正常
- STAGE-CLEAN: 2026-10-20 commits=[cc-moss:分支内保留，发版 PR squash 合入 main] review=[fixed:R-RUST 4 高 6 中 5 低 + R-APP 2 中 6 低 + R-SEC 2 中 7 低 held:0] artifacts=3 个已合入的 agent worktree kanban=ok
- 2026-10-20：PR #37 squash 合入 main（b394184，树与 feature/0.3.1 逐字节一致），打 v0.3.1，Release 与 Site 部署成功（4 平台包 + Homebrew；首页与 /changelog/ 上线）。发版前补修 F35（fseventsd 卡死拖死 App）、F36（同名会话：App 一律按会话 id 下命令）、CI 偶发（ls_cli 桩预热、argv 测试 dash exec）。四台 Mac 升 0.3.1（CLI + App + 钩子），doctor 全绿；升级前遗留的无头会话已归档（两台共 7 个），升级后无新增。本机 App 的开发期 `cliPath` 覆盖已清除
- 2026-10-20：0.3.2 发布（PR #38 squash → main a0d9b5b，树与 feature/0.3.2 一致，tag v0.3.2）：F37 Moss 在沙箱里用 `cc-moss ls`（守护进程写脱敏 `sessions.json`）、F38 新版本提示三件套（面板提示条、升级后新变化卡片、小莫气泡；启动约 30 秒后 + 每 6 小时 + 打开面板时检查，`update.check` 只读配置键）；ask_e2e 计时余量放宽（CI 1014 ms / 轮询错过 1 秒窗口）
- 2026-10-20：0.3.3 发布（PR #39 squash → main 44a57eb，树与 feature/0.3.3 一致，tag v0.3.3）：F39 App 原地更新、多余副本移入废纸篓；F40 compact / clear 保留会话目录；F41 分叉或 /clear 过的会话能移进 tmux（用户真机验证：两个 App → 一个，本会话已移进 tmux）；测试修复：桩首次运行遇 ETXTBSY 重试。四台升 0.3.3，本机从开发版切回 brew（钩子 /opt/homebrew/bin、cliPath 已删、dev bin 指向 brew、开发版 App 移入废纸篓）

## Round 0.3.1（里程碑，卡不归档）

- E2E: 2026-10-20 macOS Rust 902 + Swift 805、Linux 本地 898/902（moss_chat_e2e 4 项本地镜像环境，CI ubuntu 绿）、CI 全绿；真机：四台 doctor 全绿，本机 fseventsd 卡死下 App 仍刷新（轮询兜底）、同名会话按 id 归档
- DISTILL: (1) 系统服务调用（FSEvents、SMAppService）一律离开主线程并有兜底，主线程等系统守护进程 = 整个 App 卡死；(2) App 对单个会话下命令一律用会话 id，名字可重复；(3) 测试里新写的可执行桩先运行一次再计时（macOS 首次执行检查）；shell 桩用 `cmd; :` 防 dash exec 替换；(4) 远端 zsh 不做变量分词，批量参数走 xargs
- REPORT: 完成 = T2.5 归档与清理、T2.6 换供应商原地重开、真机反馈 F19–F36（F1–F3 除外）、三路评审全部修复、站点首页改版 + 更新记录时间线；新独立 = 「App 使用的命令行比 App 旧时提示并可一键改用最新」（用户 2026-10-20 反馈引出，待排期）；子任务 = 无；延后 = F1–F3（Moss 设置文案与引导）、P3 T3.1 派发、P4 T4.1 Slack / T4.2 在场与路由

## 反馈车道（真机反馈）

| # | 反馈 | 状态 |
|---|------|------|
| F1 | 设置 › Moss「在 Finder 中打开」Moss 的家 | ✅ 已修 · 0.3.8 |
| F2 | 设置 › Moss 文案太技术，按 C 端重做 | ✅ 已修 · 0.3.8 |
| F3 | 引导用户找到 Moss 对话页并点快捷动作 | ✅ 已修 · 0.3.8 |
| F4 | 体检的 tmux 名事实由守护进程代算 | ✅ 已修 |
| F5 | 小莫答题气泡：答案引用样式、切题不乱跳 | ✅ 已修 |
| F6 | 面板改名不生效 | ✅ 已修 |
| F7 | 行按钮跳动、点击选中、发送锁定与跟随 | ✅ 已修 |
| F8 | 刷新太频繁 | ✅ 已修 |
| F9 | 置顶分组、悬停卡住、底色粘连 | ✅ 已修 |
| F10 | 点击行展开回复并预填建议（浅灰、直接填入、缓存有有效期） | ✅ 已修 |
| F11 | 齿轮统一设置入口 | ✅ 已修 |
| F12 | 面板高度三档 | ✅ 已修 |
| F13 | 不在 tmux 的会话一键整理并移进 tmux | ✅ 已修 |
| F14 | 偶发测试：共用全局语言设置 | ✅ 已修 |
| F15 | 冷启动点链接面板不出现 | ✅ 已修 |
| F16 | 同一会话的历史卡片一起刷新状态 | ✅ 已修 |
| F17 | 小莫气泡多题时不能自己写 | ✅ 已修 |
| F18 | 会话图标上的加载圈漂到左下角 | ✅ 已修 |
| F19 | 会话归档：30 天不用自动归档、经 Moss 清理（T2.5） | ✅ 已修 · 0.3.1 |
| F20 | 插件的后台 `claude -p` 被当成会话收进列表 | ✅ 已修 · 0.3.1 |
| F21 | cc-switch 换供应商后要退出会话、重进 tmux（T2.6） | ✅ 已修 · 0.3.1 |
| F22 | Moss 确认按钮被截断、看不全要同意什么 | ✅ 已修 · 0.3.1 |
| F23 | 两个提问出现四条消息：改成一张实时「等你处理」卡 | ✅ 已修 · 0.3.1 |
| F24 | Moss 不跟随 API 供应商切换（0.3.0 回归） | ✅ 已修 · 0.3.1 |
| F25 | 找回失败没有任何提示：统一失败提示，可「交给 Moss 处理」；被顶替的副本安静关闭 | ✅ 已修 · 0.3.1 |
| F26 | 闲着但还在跑的会话没法手动归档：加「结束并归档」 | ✅ 已修 · 0.3.1 |
| F27 | 会话最后一句显示看不懂的 id（后台任务通知） | ✅ 已修 · 0.3.1 |
| F28 | 齿轮菜单按 Mac 习惯重排；关于页加 slogan、MIT 开源、网站与 GitHub | ✅ 已修 · 0.3.1 |
| F29 | 展开「已归档」后没滚到可见处 | ✅ 已修 · 0.3.1 |
| F30 | 「回到最新」改成朦胧条 + 灰色小字，悬停浅 badge | ✅ 已修 · 0.3.1 |
| F31 | 已结束的会话从归档拿回后在列表里找不到 | ✅ 已修 · 0.3.1 |
| F32 | 等你处理卡按钮位置突兀；小莫选项悬停不是手形 | ✅ 已修 · 0.3.1 |
| F33 | 点「关于」卡死（系统登录项服务卡住主线程） | ✅ 已修 · 0.3.1 |
| F34 | 中文输入法回车选词时把消息发出去了 | ✅ 已修 · 0.3.1 |
| F35 | 本机 App 整个卡死：系统 fseventsd 不回话时主线程卡在 FSEventStreamStart | ✅ 已修 · 0.3.1 |
| F36 | 同名会话在 App 里归档失败（App 按名字下命令，命令行分不清）：一律按会话 id | ✅ 已修 · 0.3.1 |
| F37 | Moss 找不到归档 / 30 天内关掉的会话：沙箱打不开注册表，`cc-moss ls` 失效 → 守护进程写脱敏的 `sessions.json`，Moss 的 `ls` 读它 | ✅ 已修 · 0.3.2 |
| F38 | 新版本更新提示：面板提示条（有新版时，可关、按版本记住）+ 升级后「这版有什么新」卡片（读打包进 App 的网站更新记录）+ 小莫气泡（每个新版本一次） | ✅ 已修 · 0.3.2 |
| F39 | 出现两个 cc-moss：App 原在 /Applications，`cc-moss install` 又装进 ~/Applications 并启动 → install 应原地更新已有位置的 App，并先退出旧实例 | ✅ 已修 · 0.3.3 |
| F40 | 会话目录被子代理 worktree 覆盖：compact / clear 时的 SessionStart 用当时的工作目录改写了会话目录，worktree 删除后找回、移进 tmux 都失败 → compact / clear 保留启动目录 | ✅ 已修 · 0.3.3 |
| F41 | 移进 tmux 报 not-its-process：进程以 `--resume <母会话> --fork-session` 启动（或 `/clear` 后换了编号），命令行里的编号不是当前会话的 → 认会话用过的全部编号，`--fork-session` 时不比对 `--resume` 的编号 | ✅ 已修 · 0.3.3 |

| F42 | 切换供应商后恢复旧会话仍请求旧模型，渠道返回 unknown provider；研究读取当前生效的渠道默认模型，显式覆盖恢复模型，并提供通用重开入口（2026-10-21 用户真机反馈；方案见 `notes/provider-model-recovery.md`） | ✅ 已修 · 0.3.4 |

| F43 | 重开入口仅为标题旁小黄刷新图标，缺少动作文字与目标模型说明；手动切好后仍有标记。重设状态、行内说明与一键操作 UX，见 `notes/provider-model-recovery.md` | ✅ 已修 · 0.3.4 |

| F44 | 按做过的事情找历史会话：名称/备注不足，Moss不能检索历史正文而把工作交回用户。方案：保留沙箱，由受信任进程限定工作区、本地按需检索，返回最小命中片段与找回卡；片段进入模型请求需告知 | ✅ 已做 · 0.3.8，收尾评审修补 · 0.3.9（本地文字索引 + `cc-moss find` + 面板「在对话内容里找到」；Moss 搜索默认关，设计见 `notes/f44-history-search.md`） |

| F45 | API 400模型不可用未进入故障状态：历史有isApiErrorMessage/apiErrorStatus，事件仍只有working/finished。F42补强：识别实际请求失败，重试去重，成功响应后清除，不靠finished判恢复 | ✅ 已修 · 0.3.4 |

| F46 | 重开误拒绝多层shell；实测为不同TTY的终端集成PTY代理。用户批准单独确认的重建窗格方案，不授权立即操作真实会话 | ✅ 已修 · 0.3.4 |
| F47 | 操作按钮纵排且文案太长：主按钮右对齐、次要操作降级、故障隐藏保持选择、去重复收起、短标签 | ✅ 已修 · 0.3.4 |
| F48 | 目标模型已正常响应仍提示待应用；busy后台为true但截图等待，需分别处理过期模型提示与核对UI刷新 | ✅ 已修 · 0.3.4 |

| F49 | 旧Claude未在10秒内退出，重开失败后仍留占用/重试；行与展开区重复loading。需明确超时终态、停止无意义重试、单一操作状态展示 | ✅ 已修 · 0.3.4 |
| F50 | 真机重建后旧记录PID为orphan，记录pane已有新进程，继续重开报not descendant；确认卡与状态tips矛盾。先验证旧进程真正退出再启动，不自动改绑或强杀 | ✅ 已修 · 0.3.4（旧现场未自动清理） |

| F51 | 空闲会话重开却四处显示本轮结束后；busy=0、工作轮次已结束。排队与忙碌混淆、旧操作状态不收敛 → 纳入T2.13统一终态 | ✅ 已修 · 0.3.4 |
| F52 | 同进程 `/resume` 换到另一段对话后「结束并归档」误拒绝：进程身份只认启动时那段 → 持久进程绑定（T2.14） | ✅ 已修 · 0.3.5 |
| F53 | 恢复后 `/mcp` 全部失效：没设 `CLAUDE_CONFIG_DIR` 与显式设成默认目录被当成一回事 → 来源分 Unknown/Unset/Explicit 原样回放（T2.15） | ✅ 已修 · 0.3.5 |
| F54 | 恢复后面板状态与重开提示滞留：搜索缓存旧会话、正常渠道仍显示强告警（T2.16） | ✅ 已修 · 0.3.5 |
| F55 | 旧会话来源未知时启动前被拒却报 tmux_failed；来源选择界面粗糙 → typed 错误、原来源优先、异常才更换（T2.17–T2.19） | ✅ 已修 · 0.3.5 |
| F56 | Claude Code 自动升级后旧版本进程上的会话结束不了、归档失败：身份校验认 `versions` 目录里的较早版本 | ✅ 已修 · 0.3.6 |
| F57 | 同一段对话两行、名字状态不一致，改名改到另一行：`/resume` 把会话交给 Claude Code 后台进程，钩子被当成 `claude -p` 丢掉 → 识别后台会话，`attach` 走 `claude attach` | ✅ 已修 · 0.3.7 |
| F58 | 没有 UTF-8 区域设置时守护进程与 App 把中文会话名读成 `_`：读 tmux 统一 `tmux -u` | ✅ 已修 · 0.3.7 |
| F59 | Moss 卡在 bypass 警告框三天、状态报空闲、消息一直「发送中…」：跳过键写在项目级（无效）→ 写本地级、卡住如实报告（T2.20–T2.21） | ✅ 已修 · 0.3.10 |
| F60 | Moss 积压时你的消息排在系统动态后面，旧动态不带时间被当成刚发生（含 F63「闲置天数不更新」）（T2.22） | ✅ 已修 · 0.3.10 |
| F61 | Claude Code 后台分叉出的新会话继承原名，面板两行同名（F41、F57 同族）（T2.23） | ✅ 已修 · 0.3.10 |
| F62 | 没说过话就退出的会话被列成「断了」，找回报 empty（T2.24） | ✅ 已修 · 0.3.10 |
| F64 | Claude Code 2.1.319 的「信任此文件夹」默认选中 No，新机器上 Moss 会停在这个框上且不报卡住（T2.20 探针发现，用户要求默认替它选 Yes）（T2.25） | ✅ 已修 · 0.3.10 |
| F65 | 英文界面与 Moss 动态用「dropped」，不是固定词「stopped」；演示数据有行话「reinstalled the hooks」→ 全部改为 stopped、官网四张 Moss 截图按演示数据重出（9858084 / 0453479） | ✅ 已修 · 0.3.10 |
| F66 | 闲置压缩（Claude Code 2.1.319「Compacted while idle」）后会话被当成在忙，排队的重开一直等一轮结束：压缩摘要记成你的话 → `turn_open` 跳过 `isCompactSummary` | ✅ 已修 · 0.3.10 |
| F67 | 重启后才接手的会话（对话记录最后写于开机前、进程正在跑）被当成断了；配上 F62 会被直接关掉。CI 上 `ls_cli::adopted_sessions_keep_their_real_last_activity` 双平台必挂（runner 刚开机）→ 有启动时间时由进程本身判，开机时间只在没有启动时间时用 | ✅ 已修 · 0.3.10 |

## 推进节奏
- 第一波（并行）：T1.1 探针、T1.2 bypass、T2.1 守护进程
- 汇合点 1：T1.1 结论 → T1.3 开工；T1.3 合入 → T1.4；P1 四个都合入 → 发 0.3.0
- 汇合点 2：T2.3 合入后三路并行：T2.4、T3.1、T4.1

## 开放问题
- Q1 版本号：每个 Phase 一个小版本（0.3.0 起），P4 后是否直接 1.0？P4 收尾时定
- ~~Q2 Moss 默认名字与头像~~：默认「Moss」，头像为 ∞ 标志的品牌色圆角方块（T2.3 定）
- ~~Q3 代答默认等待时长~~：T1.1 实测后定为 300 秒（A5）

## 已定调（防翻案）
- D1 Slack 只在频道、不接私聊，频道内人人权限一样（兜底：允许频道、审计、暂停）
- D2 bypass 直接默认开启，升级不询问
- D3 Moss 一直在线，空闲不耗额度
- D4 先 bypass 与代答（P1 = MVP）

- G1/F42–F43：2026-10-21 用户批准「没问题，按这个方案开工，先验证再实现」；分支 feature/004-provider-model-recovery；无真实渠道探测、无用户会话重开。

- T2.7 ✅ 2026-10-21：bare/safe 各五组10/10请求级断言通过，原ID/历史/同transcript保留；首轮采样器失败如实保留，详见reports/provider-model-probe.md。
- AMEND: T2.7 verify补齐实际必填--claude和两种--mode，reason=复跑命令对齐，标准未弱化，approved-by=controller date=2026-10-21。T2.8准入依据为真实请求实测，不是文档猜测。

- AMEND: F42补强F45实际API失败识别，reason=用户截图与只读历史存在明确错误元数据、原配置监听漏检，标准加强、不自动重开或重试，approved-by=controller date=2026-10-21。

- G3：2026-10-21 T2.9、T2.10 gate PASS；T2.8契约冻结，三个实现按文件所有权并行。
- RULING: 项目/local相关provider覆盖拒绝而非忽略；无基线允许显式按当前默认应用；安全revision包含host/键名集；队列最后明确操作覆盖、执行中不能声称取消成功。已直接回给provider-backend。
- T2.9 补强：queued-only不能退为live；保留当前选择不清API故障、不隐藏removed连接变化；默认模型==故障模型不循环建议同一应用。

- RULING: T2.10缓存可用独立SQLite或JSON+flock，不得扫描持主registry写锁/把每次追加游标写主库（避免hook阻塞及App自刷新）；已直接回api-failure。

- REVIEW-AMEND: T2.8独立评审确认普通重开误将响应模型当选择、直接执行完成误删后续队列两个P2；撤回controller观测模型优先建议，补策略保真与统一执行所有权回归。源码未冻结，远端全量尚未启动。

- REVIEW-AMEND: T2.9补齐restore新增result=starting兼容；现有ok过滤会误报已恢复，已解冻对应Swift模块做定向回归。远端CI镜像与Swift目录均已准备，等待这项与T2.8两个P2冻结后传同树快照。

- REPORT: 2026-10-21 F42/F43/F45实现与自动验证完成，T2.8/T2.9/T2.10进入Review待用户真机验收。最终产品tree47853695；Linux Rust956通过/6既有ignored，Swift857通过/113 suites；fmt/clippy/build/离屏图通过。聊天镜像缺Time::HiRes已完成基线与补依赖因果对照，无产品绕过。详见reports/provider-delivery.md；未安装/提交/推送/发版。

- LOCAL-ACCEPTANCE: 2026-10-21 用户授权「安装到本机，我测试一下」。已原位安装候选App、原子替换开发CLI、更新8个受管钩子及t入口、重启后台服务；App单实例，10个普通会话PID未变化。旧版App/registry与入口回滚信息已私有备份，Homebrew正式版保留。真机已识别原漏检会话的model_unavailable/400，未代用户重开或调用生产探测。版本号仍0.3.3（未发版候选），等待用户测试。

- G1/F46：用户明确选择「加入确认式重建（推荐）」；仅功能方案批准，未授权现在重建真实窗格。F47短按钮文案按用户追加反馈；F48不以配置快照代替实际模型证据。

- F47反馈车道：短标签与紧凑布局实施中，不改变后端动作权限；F48 T2.12 gate PASS，成功证据只用于模型提醒，保留渠道/认证未证实边界。

- T2.11 G3 PASS：独立rebuild-pane+yes+identity确认，busy拒绝不排队；先后核验会话/进程/pane身份。UI/后端按同spec纵切实施，不操作真实pane。
- F47短操作栏已15项定向测试绿、正常宽和320pt明暗截图通过；controller目检主按钮右对齐、仅弱次操作，无四按钮纵堆。等待与T2.11/T2.12集成后更新候选。
- F48忙闲刷新核查：普通列表路径未见busy漏更新；另有搜索索引保存旧Session而cache key漏provider/API/queue字段的独立缺陷，记录为后续修复，不假称是本次截图busy问题根因。

- RULING: T2.11 identity PID为正整数u32、start为非空字符串，正式reason confirmation-stale；T2.12 effective_reason由LS/Watcher/--stale共享，显式names不自动过滤。裁决已直接通知两端作者。

- REVIEW: T2.11独立复核发现P1退出后shell exec换程序仍被输入、P2重建竞态可能掉入普通队列；已直接派发作者修复与回归，未安装此轮新代码。

- REVIEW F46–F48：独立限定复核原问题全部fixed（shell exec/前台与pane映射、重建全部入队守卫、明确names的claim冲突队列保留）；第二轮最终tree62ac400e远端Rust验证中，UI865测试/签名包已通过，尚未覆盖本机候选。

- LOCAL-ACCEPTANCE ROUND2: 2026-10-21 F46–F48候选tree62ac400e完成远端Rust978通过/0失败/6既有ignored、fmt/clippy绿；Swift865通过/114 suites、签名包绿。原位更新本机App/CLI/daemon，单App，10普通会话PID全部未变；当前控制会话busy=true、provider_restart=null、api_failure=null，过期model提醒已由新响应证据消除。未执行任何真实窗格重建。目标旧会话现场已busy且无API故障，由用户决定是否还需操作，不为测试强重建。候选仍0.3.3，未提交/推送/发版。

- 真机反馈F49/F50：已告知用户暂停两个失败会话的重开测试；只读确认原进程仍存活/记录与pane不一致。尝试CLI取消返回in-progress（未成功）；随后只读复查两会话queue已空，未强改数据/未发终止信号。后端与UI先做统一状态/生命周期方案，不再局部叠tips交付。

- G3 T2.13 PASS：F49/F50纵切修复先验证旧PID退出门禁，不自动强杀/修真实错配记录；统一每slot操作阶段，移除重复loading/say+report。backend获restart/provider/registry最小CAS写权，UI作者负责Swift，API证据作者保持冻结。

- T2.13红绿进展：隔离PTY旧Claude忽略HUP/TERM，旧实现仍launch第二份的断言真实红；修复后quit-timeout、原pane/PID保留、零第二次启动绿。正常退出后dead pane无PID的真实语义已裁决用原拓扑+server身份与双Dead证明，未降低退出标准。

- T2.13第三轮候选：后端991/0/6ignored、fmt/clippy绿；Swift892/115 suites、Release签名绿；83项联合定向及限定独立复核通过。原位备份更新本机候选，单App/daemon/统一入口核验通过，10/10普通会话注册身份未变。T2.13进入Review待用户真机验收，F49/F50/F51历史阻断已修复并通过隔离验证；旧错配现场未清理，不宣称自动修复。未提交/推送/发版。详见reports/provider-delivery.md第三轮记录。

- E2E: 2026-10-21 用户对第三轮本机候选确认「测试了没问题」，T2.13验收通过。未获提交/推送/正式发版授权；不将此反馈解释为历史错配现场已清理。

- DISTILL: 2026-10-21 重开前后均核对进程/窗格身份；旧进程未确证退出时零第二启动。UI请求需绑定slot+session+token，排队不等于忙碌，待确认不等于成功；已固化为实现与回归测试，指南同步。
- REPORT: 2026-10-21 已完成T2.7–T2.13与用户验收；F44历史正文搜索为独立建议，搜索缓存字段补齐延后，旧错配进程手工清理不在本次授权；详见reports/provider-delivery.md。
- STAGE-CLEAN: 2026-10-21 开始提交及0.3.4准备。复用最终产品子树已绿验证，检查公开提交脱敏；正式发布需要另行授权。
- SELF-UPGRADE: 本轮复盘：旧版本冻结通知迟到不能充当最新结论，最终以磁盘子树与最新证据为准。现有spec冻结/独立复核/证据匹配纪律已覆盖，问题为执行未遵守而非缺少新流程；本次不扩写全局skill。重复借机包装可后续沉入宿主验证工具，不混入本次产品发版。

- RELEASE: 2026-10-21 v0.3.4已正式发布，PR40 squash至04292c0；最终CI、四平台预演、合并后CI、生产网站、Release及Homebrew实际通过。四包下载SHA256、双Mac App签名与公网smoke通过。详见reports/v0.3.4-release.md。用户设备未升级，P3/P4不在本次范围。

## F52 同进程恢复后的结束归档误拒绝（2026-10-22）

用户反馈结束归档失败，随后批准「按这个方案实施，要治根」。只读元数据证实启动A与恢复B共享PID/start/socket/pane，A明确End resume后B Start resume；B不包含A的会话历史是正确行为。旧F11只测登记状态，F41只测本slot历史及fork，未连操作守卫。T2.14统一archive/adopt/restart身份判断，先真实隔离红测，不放宽误杀保护。真实会话ID、名称和路径不入档案。

- G3: T2.14 spec门禁PASS；架构级按声明执行设计图及独立安全设计审查，不以脚本关键词arch=no替代人工判定。作者先写隔离红测，产品修复待设计证据可证明后实施。
- 后续安全债：归档退出路径忽略signal失败/Unknown及marker CAS，与当前前置ID误拒绝不同；独立记录，不在T2.14中悄悄扩大范围。

- AMEND T2.14 2026-10-22：用户明确「同意新增持久绑定表，按这个方案实施，确保治根」。旧event链/仅detail方案否决：无generation证明且7天裁剪。改独立持久process_bindings、事务转移与失效、共享resolver、兼容迁移/旧writer拒写；旧现场不回填、不操作。新合同gate PASS，作者获实施权，独立评审与设计图同步。真实F11 archive红测已核实rc101（非runner错误）。

- F53 / G3 T2.15：用户反馈恢复后MCP失效并明确「修复发版」。临时HOME真实Claude探针证明unset与explicit-default读取不同全局配置；settings路径归一化丢语义，恢复无条件赋值是直接根因。独立三态来源、env -u回放、共享预检；CLI安全来源标记不保存秘密、不静默丢限制。门禁PASS，T2.14+T2.15完整验证后发布0.3.5；不自动安装或改真实会话。

- 最新授权调整：2026-10-22 用户反馈当前恢复会话面板状态/模型重开提示滞留，明确「bug修复先不着急发版，都在本机验证测试通过了」。暂停0.3.5正式发布，先修复、隔离与完整验证，再本机备份安装候选供用户验收。只读现场hooks仍写最新working、App/daemon存活，UI缓存/刷新与模型提示独立排查，不据截图猜根因。

- T2.16 gate PASS，按用户本机反馈修两项已证问题：搜索缓存完整Session失效、正常渠道重开CTA误导。活动时间滞留尚无同一时点证据，不改watcher周期或伪造成功。Runner对子进程忽略TERM/后代持pipe的无界等待为独立待验证缺口，记录后续，不在当前UI补丁偷扩scope。

- CANDIDATE: 2026-10-22 T2.14/T2.15/T2.16最终后端1038/0/6ignored、Swift900/116 suites、独立复核与签名通过；本机备份后安装0.3.5候选/schema2，10/10普通会话身份未变，待用户验收。正式发版暂停，未提交/推送/tag；旧现场不自动改绑或改配置。

- 本机验收F55：旧会话Unknown来源在启动前被拒却误标tmux_failed，新增T2.17typed错误及单目标明确来源选择；不把--yes/provider-default当授权，不绕过不可回放参数。用户另明确选择仅23条已有默认settings路径记录批量补Unset，备份/CAS修复23条、其余58条未动，真实会话未启动。私有变更manifest不入库。T2.17 gate PASS，独立后端/App实施与安全复核；发版继续暂停。

- T2.18用户反馈：来源选择功能已安装，但完整会话行重复标题、双大灰按钮与远离取消造成视觉粗糙。按用户要求重做呈现，不变来源授权。门禁PASS；本轮必须验完整行+展开区明暗窄宽，不仅局部组件图。正式发布暂停。

- T2.18 ✅ T2.19 ✅ 2026-10-23：用户本机验收「测试了没问题」，与卡 008（工作目录门禁、独立编号新建、精确恢复）一起发 0.3.5（PR #42、#43，tag @3599dea），记录见 `reports/v0.3.5-release.md`。
- RELEASE: 2026-10-25 v0.3.6（PR #49 → ff5b324）：F56；另含网站 `/mcp` 请求体上限与依赖漏洞门禁（#45）、每个测试线程独立的目录检查名额（#46）。合并树与已验分支逐字节一致，Release / Homebrew / 官网核验通过。
- RELEASE: 2026-10-30 v0.3.7（#51 → 8e2d293、#52 → 426b1c4、#53 → ec0e307）：F57、F58；另含 #47 signal-hook 0.4.5、#48 站点构建工具、#50 测试不依赖区域设置。新增 9 个后台会话端到端用例，关键修复逐一回退均变红；Release / Homebrew / 官网核验通过；main CI 首跑 ubuntu `moss_status_json_activity` 偶发失败，重跑通过。
- SECURITY: 2026-10-25 与 2026-11-02 两次复扫（依赖 SCA、gitleaks 工作区与全历史、GitHub 告警、新增代码人工审阅）：第一次修了网站 undici 与 `/mcp` 请求体上限（#45）；第二次零命中，gitleaks 3 条均为脱敏测试的假数据；Semgrep 无已审规则未跑。
- RELEASE: 2026-11-06 v0.3.8（#61 → fa159da、#62 → cf5eaad、#63 → dcb6d57、#64 → 7a93832，tag v0.3.8）：F1–F3、F44；#63 发版途中查出的钩子竞态（终端先答完、后台 PermissionRequest 才起来时重新登记问题并等到超时，`answered_in_session_closes_ask` CI 偶发的根因）；另含 #58 启动时供应商与运行状态同事务、#59 App 测试偏好不落 `~/Library/Preferences`、#60 守护进程初筛认僵尸、#54 uuid、#55 rusqlite 0.41.1、#56 wrangler 4.154.0。每次合并树与已验分支逐字节一致；Release 预演四平台 + 正式 Release / Homebrew / 官网核验通过。设备升级不再由我们推：各设备在 App 里收到新版本提示后自己选择升级（用户 2026-11-06）。
- RELEASE: 2026-11-06 v0.3.9（#65 → 4a11402、#66 → f15c346，tag v0.3.9）：S6 收尾评审（安全 / 正确性 / 跨组件三路，后加两轮修补复核）查出的 F44 问题——守护进程写索引时 find 报 database is locked、并发补索引重复入库、`!` 命令输出入索引、脱敏覆盖窄、Moss 搜索开关快速开关后与配置不一致、片段写进日志、删除内容残留（FTS5 需 secure-delete）、异常路径卡住索引、片段平方级耗时。修补复核又抓到修法自身的回归：扩充脱敏遮住权限预览里可执行的部分（改为预览只按前缀、索引另用 `redact_kept`）、截断到 0 后不重读、未发布形状的索引让守护进程每次启动失败（schema 升到 3）。每条修复均有测试且回退变红；Release 预演 + 正式 Release / Homebrew / 官网核验通过；本机索引由守护进程按 schema 3 重建，`!` 记录 0 条。

## Round 0.3.4–0.3.7（里程碑，卡不归档）

- E2E: 2026-10-21～10-30 每版均为用户本机验收后发版：0.3.4「测试了没问题」（T2.7–T2.13）；0.3.5「测试了没问题」（T2.14–T2.19 + 卡 008）；0.3.6「测试了归档和恢复没问题」；0.3.7 装机后用真实登记表副本对照真 Claude Code 2.1.314，只有出问题的两行变化。0.3.7 合并树 Rust 1158、Swift 978、站点 70 全绿。
- DISTILL: (1) 进程身份按「pid + 启动时间 + 持久绑定」认，不按命令行里的会话编号认——`/resume`、`--fork-session`、后台接手都会让两者分开；(2) 配置来源「没设」和「设成默认值」是两件事，回放时原样保留，未知就在副作用前拒绝；(3) 外部程序（Claude Code、tmux）升级或换运行方式后的行为以真机实测为准，探针一律临时 HOME / 独立 socket；(4) 读 tmux 一律 `-u`，不依赖调用方的区域设置。
- REPORT: 完成 = T2.7–T2.19、卡 008、反馈 F42/F43/F45–F58、两次安全复扫；新独立 = 无；子任务 = 无；延后 = F1–F3（Moss 设置文案与引导）、F44 按做过的事找历史会话（未授权）、ubuntu `moss_status_json_activity` 偶发、App 测试不清临时偏好域（每次跑 Swift 测试会在 `~/Library/Preferences` 留下 plist）、P3 T3.1 派发、P4 T4.1 / T4.2、R1 收口评审。

## Round 0.3.8–0.3.9（里程碑，卡不归档）

- G1/F1–F3、F44：2026-11-05 用户批准方案（「Ship it」；F44 本地文字索引「同意建索引，开始做 F44」）。「允许 Moss 搜索对话内容」默认关。设计见 `notes/f44-history-search.md`。
- F1–F3 → PR #61，本机候选已装（备份 cc-moss.bak-20261105161609），待用户试用。

- F44 → PR #62（基于 #61）：本地文字索引 `search.db`、`cc-moss find`、守护进程索引线程、`moss act find`（`[moss] search_history` 默认关）、面板「在对话内容里找到」、设置 › Moss › 对话内容开关、指南与官网隐私说明。真实规模：121 个会话、2 GB 原始记录 → 首次索引约 6 秒（release）、索引 54 MB，热查询 40–370 ms。验证：Rust 1172、App 989、站点 70；本机候选已装（2026-11-05），守护进程约 2 秒建好真实索引，待用户试用。

- E2E: 2026-11-06 用户本机试用 F1–F3 与 F44 候选后「测试了没问题，合并发 0.3.8」；0.3.9 为收尾评审修补，用户「复核没问题就合并发 0.3.9」，装机后核对真实索引（schema 3、守护进程重建、`!` 记录 0、权限 600、find 正常）。设备升级交给各设备在 App 里自己选择（用户 2026-11-06）。
- DISTILL: (1) 给人批准看的预览和存下来供搜索的文字分开脱敏：预览只遮前缀后的令牌，让整条命令可见；宽规则只用在存档，而且只遮一个干净结尾的密钥字符串，不吞表达式。(2) 多进程写同一个 SQLite：写事务一律 IMMEDIATE，「读到哪」在事务里读，单次持锁有上限；读方等锁的时间不超过它的时限，等不到就如实报「没完成」。(3) 本地缓存类数据库带 schema 版本，变了就重建；跨版本升级期间可能有旧写入方，由新守护进程按标记再重建一次。(4) FTS5 外部内容表删除只写墓碑，要彻底删须开 `secure-delete`，测试查索引碎片而非原文串。(5) 测试夹具与被测进程共写一个文件时整行一次写入。(6) 性能测试：阶数问题用规模比例测，常数问题用宽余量固定上限，取多次最快。(7) 修补本身要再过一轮独立评审：本轮第二轮复核抓到 3 处修法引入的回归。
- REPORT: 完成 = F1–F3、F44（0.3.8）及其收尾修补（0.3.9）、#63 钩子竞态（`answered_in_session_closes_ask` 偶发根因）、#58 / #59 / #60、依赖 #54–#56；新独立 = 无；子任务 = 无；延后 = 面板已显示的会话占满 find 的 10 个名额（应多取再过滤）、超大索引上常用词冷查询报「没搜完」（应分组 SQL + FTS optimize）、原地改写且不变短的对话记录不重读（需文件指纹）、短查询 LIKE 对非 ASCII 不分大小写失效、`--render` 截图写真实偏好 `mossGuideSeen`、App 忽略 find 的 partial/indexing 提示、ubuntu `moss_status_json_activity` 偶发、P3 T3.1、P4 T4.1 / T4.2、R1 收口评审。

## Round 0.3.10（里程碑，卡不归档）

- 立项 2026-11-09：真机反馈 F59–F62（证据 `notes/round-0310-drivers.md`；F63 核实后并入 F60）。复发：F61 与 F41、F57 同族。
- G1：设计批准 approved-by=user date=2026-11-09（「批准，开工」；A1 一律写键、卡住只报告；动态 6 小时过期；Moss 页给打开窗口按钮）。设计 `notes/round-0310-design.md`。
- 实施分支 `feature/004-moss-stuck`（工作树 `../cc-moss-004r`，基于 main `3c239f3`）。
- G2：编排双写一致（`gen_kanban.py --check` OK，32 任务）2026-11-09。
- G3：T2.20–T2.24 spec 过 `sdd-gate.sh`，移入 `todo/`（2026-11-09）。
- S4 两线并行：A 线（本工作树）T2.20–T2.22，B 线（`../cc-moss-004r-b`，分支 `feature/004-moss-stuck-names`）T2.23–T2.24。
- A 线完成（0f60d15 / f4629ad / 0abc2d1 / 73a691d）：Rust 1199 通过 / 0 失败 / 7 ignored，Swift 1000 通过；探针（Claude Code 2.1.319）：键只在项目级时 20 秒内出警告，放本地级不出（`reports/moss-bypass-probe.md`）。controller 抽查：变异「去掉你的消息优先排序」→ `inbox_yours_first` 红；「卡住仍报 idle」→ `moss_status_reports_blocked` 红；还原后树干净。
- A 线偏离（controller 认可）：(1) `lay_out` 原先会删 `settings.local.json`，改为保留普通文件、链接照删（spec Scope 的「现有行为」前提有误）；(2) 新增 `cc-moss moss attach`（Moss 卡在启动时常不在登记表里，App 的「在终端打开」用不了）；(3) 动态时间写成「[动态]（3 小时前）…」，保留 Moss 认动态用的开头；(4) 登录界面匹配未在本机实抓。
- 新发现：Claude Code 2.1.319 的「信任此文件夹」默认选中「No, exit」，`reply::trust_prompt` 要求选中 Yes，新机器上 Moss 会停在这个框上且不报卡住（F59 同族），用户 2026-11-09 裁决「一起修，默认替它选 Yes」→ T2.25（G3 过 gate 后派给 A 线）。
- T2.25 完成（53df8fb）：探针实测 2.1.319 首屏选中 No、框刚出现时第一下 Down 被吞、第二下才到 Yes；只在核对选中 Yes 后按回车，最多 3 次，之后报 `blocked.kind: trust_folder`。Rust 1203 / 0 失败 / 8 ignored，Swift 1000。用户 2026-11-09：「全部做完后合并发 0.3.10，还有 site 一起更新完发版」（站点 PR #70）。
- A 线收尾：F65 用词与截图（9858084）、动态行与 Moss 模板（0453479，模板一版内兼容旧词）。Rust 1203 / 0 失败 / 8 ignored，Swift 1000。截图渲染命令记在 `notes/round-0310-design.md`。
- B 线并入（62b6a90 / 07606ef，拣选后与原提交只差 CHANGELOG 冲突合并），B 工作树已回收；合并树 Rust 1210 / 0 / 8。
- 独立评审两路（名字与静默会话 / 安全与 Moss）：无 Critical。名字去重范围过宽（用户 /rename 被编号）、无路径或读错被当没说过话等 → AMEND-1（c46f0b3：只给后台或出生带名的行编号、后台让名，新列 `yields_name` 默认 0；无记录路径、读错、斜杠与 `!` 命令、有名字都不关）；Moss 按会话而非窗格定位、attach 能开窗口、迟到的 Down 回绕到 No 等 → ee42fdb（标记在窗格、Moss 的 tmux 只留 Ctrl-b d、两次抓屏都是 Yes 才回车）。AMEND-1 测试先写代码后补，以逐项变异补证（全部变红）。
- 过程事故：A 线一次脚本编辑锚点颠倒把 moss.rs 写成 118 MB，约 2 分钟内恢复并与 HEAD 对齐；B 线变异脚本用 mv 还原导致 mtime 变旧、cargo 沿用变异构建，误报一次红，触碰源文件后重跑全绿。
- 公开仓：既有测试 `background_e2e` 用了私有项目名作会话标题，已换占位名（该测试 #52 起已在 main）。
- 最终分支 Rust 1224 / 0 / 8（B 线报告），进入发版（用户 2026-11-10：「B 线提交后直接走发版」）。
- 2026-11-11 真机：某会话「已排队」重开一天不执行；窗格空闲，对话记录末条是 `isCompactSummary` 的压缩摘要 → F66。经用户同意 `restart --cancel` 取消排队（窗口里 2 个后台子 agent 未受影响）。修复：`turn_state` 跳过压缩摘要，测试覆盖空闲压缩（变红后变绿）与一轮中途压缩（仍判进行中）。
- 2026-11-11 PR #71 CI 双平台失败、本机与 Linux 容器都过：加诊断后 CI 事件显示接手即「ended process-gone silent」→ 根因 `effective_status_since` 用 last_active（取对话记录写入时间）对比开机时间，runner 刚开机即判死；main 上同样误判只显示为「断了」、测试只查「1h」所以没暴露 → F67。
- 发版 2026-11-11：#70 站点 → `47d24c9`、#71 修复 → `b96e300`、#72 发版 → `ca566d2`（各自合并树与分支逐字节一致），tag `v0.3.10`；Release run 42975503603 四平台构建、归档检查、GitHub Release、Homebrew 公式全部成功；站点部署 `ca566d2`，线上冒烟全过。记录在根仓 `.sdd/releases/20261111-cc-moss-v0.3.10.md`。
- E2E: 本机装 0.3.10 正式产物（dev CLI、守护进程、~/Applications App），守护进程重启时 Moss 重新起来：没停在 bypass 警告框（本地级设置有跳过键、项目级没有），窗格带 role 标记、Moss 的 tmux 前缀表只剩 `d`、root 表为空，doctor 版本与 App 均 0.3.10。真机问题当场处理：Moss 卡三天（解卡）、收件箱积压（移走 167 条旧动态）、空会话 d4580604（关闭）、某会话排队重开一天不执行（F66，取消后按用户要求 `--now` 原地重开）。用户 2026-11-10 授权「B 线提交后直接走发版」，本轮未另做用户 human-feel 验收。
- DISTILL: (1) 外部程序对设置的作用域有自己的规则（Claude Code 只在 user/local/managed 认跳过警告的键）：写设置前查 `notes/claude-code-facts.md`，并用隔离环境的真程序探针做对照组。(2) 无人看守的窗格会卡在任何对话框上：守护进程要识别并如实报告「卡住」，只自动回答事先批准过的那一个（信任框），且按键前后都核对屏幕、两次一致才确认。(3) 往 tmux 发按键一律指向窗格 id，不指向会话；给人 attach 的专用 server 只留离开键。(4) 收件箱类队列：用户的输入优先于系统动态，动态按对象合并、带发生时间、过时就丢。(5) 「谁先到谁得名」会让继承者抢走原主的名字：按来源判（后台/出生带名的让名），不按到达顺序，也不按名字形状猜。(6) 关闭/隐藏类规则要保守：证据不足（无路径、读错、名字在、存活判定靠猜）一律不动。(7) 时间启发式（开机时间）只在没有更可靠证据（进程启动时间）时用；CI runner 刚开机正好暴露它。(8) 变异脚本还原文件要更新 mtime（`touch` 或 `git checkout`），否则 cargo 沿用变异构建；脚本式编辑先断言锚点非空且唯一。(9) 测试从开发机继承的环境（Claude Code 变量、真实 HOME、真机开机时长）会掩盖 CI 才有的失败：CI 失败本机不复现时，先让测试在失败时打印登记表与事件，再推一轮。
- REPORT: 完成 = F59（T2.20–T2.21）、F60/F63（T2.22）、F61（T2.23 + AMEND-1）、F62（T2.24 + AMEND-1）、F64（T2.25）、F65、F66、F67、站点三轮评审（#70），两路独立评审的发现全修；新独立 = 无；子任务 = 无；延后 = 工具 shell 里 doctor 报「Claude Code 没找到」（0.3.9 同样，`claude` 是 shell 函数时的识别，未查）、ubuntu `moss_status_json_activity` 偶发、P3 T3.1、P4 T4.1 / T4.2、R1 收口评审，以及 Round 0.3.8–0.3.9 延后项。

## Round 0.3.11（里程碑，卡不归档）

- 起因 2026-11-11～11-13：照看其他 Mac 的 Moss（两台 0.3.9 停在 bypass 警告框上，一台 12 天，即 F59，升到 0.3.10 后恢复）时，升级过程本身暴露三处问题；用户「修吧，先放着跟下一版一起发」，2026-11-14「把分支合并发 0.3.11」。
- F68 doctor 在 PATH 不含 `~/.local/bin` 的 shell（agent、launchd、ssh 命令）里报「Claude Code 没找到」，会话却能正常启动：doctor 只查 PATH，开会话用的 `launch::claude_bin` 还查 `CC_MOSS_CLAUDE_BIN` 与安装位置。上轮记的「shell 函数」猜测不对。修复 2c87b4b：doctor 改用 `claude_bin`，PATH 外找到时显示路径，`CC_MOSS_CLAUDE_BIN` 指错时说原因；测试夹具让 `install_cli` 走 PATH 上的 stub。
- F69 install 后守护进程没起来，却报「已更新」（两台 Mac 先后复现）：`launchctl bootout` 0.01 秒就返回，旧守护进程仍在 SIGTERMed；bootstrap 报 EIO，而 `launchctl print` 对退出中的服务仍成功 → `is_loaded()` 误判已加载，旧服务退完后 launchd 里什么都没有。用一次性 launchd 任务（收到 TERM 后慢 2 秒退出）在真机上复现。诱因：plist 的 PATH 抄自当前 shell，fnm 每个 shell 一个临时目录，从新 shell 安装 plist 必变，必走 bootout。修复 aad86ea：解析 `print` 的顶层 state，退出中不算已加载；bootstrap 重试覆盖 launchd 20 秒退出超时；install 确认守护进程在跑才报好；fnm 的 `fnm_multishells` 不进守护进程 PATH。
- F70 更新后状态栏 App 没起来，却报「已更新并重新打开」：旧进程刚消失时 LaunchServices 仍视其在退出，`open` 返回 -600（真机 3 次里 2 次）；`place` 启动失败只打印一句，返回值仍按「原先在跑」报重新打开。修复 6473688：`open` 失败每 0.5 秒重试至多 10 次，`Placed` 带真实启动结果，失败原因（stderr）照实显示。
- 每处修复有测试（共 11 个），逐项变异均变红；「装完确认守护进程在跑」依赖真 launchd，单测覆盖不到，靠真机。
- 发版 2026-11-14：#75 修复 → `cb1d6bc`、#77 发版 → `7a67311`（各自合并树与分支逐字节一致），tag `v0.3.11`；#75 首跑 ubuntu `moss_status_json_activity` 偶发失败（同 0.3.7，queued 2 / idle），重跑通过。Release run 43484238940 四平台构建、归档检查、GitHub Release、Homebrew 公式全部成功；站点部署 `7a67311`，线上冒烟全过。记录在根仓 `.sdd/releases/20261114-cc-moss-v0.3.11.md`。
- E2E: 本机装 0.3.11 正式产物（dev CLI、~/Applications App、守护进程 `kickstart -k`），App 第一次 open 就起来，守护进程 0.3.11、Moss 接着看；在当初误报的精简 shell 里 doctor 显示「已安装：~/.local/bin/claude」、一切正常。用户授权「把分支合并发 0.3.11」，未另做 human-feel 验收。
- DISTILL: (1) 同一件事（找 Claude Code、判断服务在不在）只留一种判断方式，诊断与执行用同一个函数，否则诊断会和事实不一致。(2) launchd / LaunchServices 的「调用成功」不等于「已生效」：bootout、quit 之后先等对象真正消失，状态判断要识别「正在退出」；最后以进程真的在跑为准再报告成功。(3) 写进持久配置的值（守护进程 PATH）不要抄会话级的临时东西，否则配置每次都变、还会积累失效路径。(4) 时好时坏的系统竞态：用一次性的同构对象（假 launchd 任务、反复 quit/open）在真机上复现，再按复现结果定修法与测试。
- REPORT: 完成 = F68、F69、F70；新独立 = 无；子任务 = 无；延后 = ubuntu `moss_status_json_activity` 偶发（本轮又出现一次）、P3 T3.1、P4 T4.1 / T4.2、R1 收口评审，以及 Round 0.3.8–0.3.10 延后项。

## Round 0.3.12（里程碑，卡不归档）

- 起因 2026-11-14：发 0.3.11 时 CI 两个偶发失败（ubuntu `moss_status_json_activity` 近 3 次挂 2 次，0.3.7 起的延后项；macOS `new_sessions_carry_their_own_name_for_the_tab_title` 一次），用户「把那两个偶发失败的测试查掉」，后「合并吧，钩子那处也一起修了」「发 0.3.12」。
- F71 `moss_status_json_activity`：假 Moss 先写 heard 再写对话记录，之间 status 读成 idle，测试在启动轮里说了慢消息，把启动轮的 thinking 当成慢消息的（CI：queued 2、只听到启动提示）。只改测试：等启动轮有回复、等 Moss 听到慢消息再看 thinking。
- F72 `/rename` 先改 tmux 会话名再改 `@cc-moss-name`，之间新名配旧标签。产品修复：先改标签名。
- F73 PR 内第三轮 CI 挂 `act_syncs_names`：只等 tmux 名（`cc-moss new` 就起好）、没等 SessionStart 登记成在跑。把假 claude 的 SessionStart 推迟 1 秒跑全量，又暴露 5 个同类：4 个 provider-default 重开测试（new 后立刻读会话）、picker 恢复测试（假 tmux 依赖恢复窗格里没有的环境变量，钩子查不到 tmux 会话 id，把 restore 写好的 id 覆盖成空）。均改测试等登记 / 写死真 tmux 路径。
- F74 由 F73 引出的产品问题：钩子的 tmux 查询是尽力而为，失败时 `set_tmux` 把同窗格已知的会话 id 和名覆盖成空，picker 恢复后接不上。修复：同 socket 同窗格且新值缺失时保留旧值；换窗格或清空照旧。用 F73 修复前的 picker 测试 + SessionStart 晚 1 秒：旧代码挂、新代码过。
- 每处竞态都放大复现：修复前挂、修复后过。#79 合并前 CI 连跑 3 轮全绿，合并后 main 一轮全绿。
- 未解：改完首次全量（本机 load≈9）`restored_process_outlives_the_pending_window` 挂一次，单跑 5 次、全量一次、4 路并发加压新旧代码各 12 次都没复现；输出未保留。
- 发版 2026-11-14：#79 → `dcbd08c`、#80 发版 → `3d2f478`（各自合并树与分支逐字节一致），tag `v0.3.12`；#80 CI 首跑全绿。Release run 43586379944 四平台构建、归档检查、GitHub Release、Homebrew 公式全部成功；站点部署 `3d2f478`，线上冒烟全过。记录在根仓 `.sdd/releases/20261114-cc-moss-v0.3.12.md`。
- E2E: 本机装 0.3.12 正式产物（dev CLI、~/Applications App、守护进程 `kickstart -k`），App 第一次 open 就起来，守护进程 0.3.12，doctor 一切正常，Moss 接着看。用户授权「发 0.3.12」，未另做 human-feel 验收。
- DISTILL: (1) 测试里的「等到 X」要等真正的完成条件（回复已入记录、SessionStart 已登记），不等先于它出现的旁证（heard、tmux 名）。(2) 查偶发的办法：把怀疑的那一步人为推迟（如 SessionStart 晚 1 秒）跑全量，一次暴露同类竞态。(3) 两步写入的顺序要让「后一步可见」蕴含「前一步已完成」（先改标签再改会话名）。(4) 尽力而为的查询失败时不要覆盖已知事实。(5) 测试替身（shim）不要依赖子进程不一定继承的环境变量。
- REPORT: 完成 = F71–F74；新独立 = 无；子任务 = 无；延后 = `restored_process_outlives_the_pending_window` 高负载偶发（一次，未复现）、P3 T3.1、P4 T4.1 / T4.2、R1 收口评审，以及 Round 0.3.8–0.3.11 延后项。

## Round record-target → 0.3.13（2026-11-18 发布）

- 起因 2026-11-16：同名且同对话 id 的两个停止记录无法通过 App 归档，Moss 使用完整记录 id 也报找不到。初版 `0b2ab02` 支持完整记录 id，并新增按最近活动自动关闭重复停止记录；本机试用，版本号仍为 0.3.12。
- 2026-11-17 用户要求 Git/历史脱敏审查和 stage-clean。两路独立评审发现：自动关闭忽略可恢复性、归档和并发身份；裸记录 id 与其他行名字可能碰撞；App 缺旧 CLI 能力门禁。报告 `reports/record-target-review.md`。
- AMEND: approved-by=user date=2026-11-17，撤掉新增的“两条都停止时自动关闭旧副本”；保留按记录定位，Registry 实现回到本轮基线。停止副本留给用户选择，不以最近活动证明可恢复性。
- 修补：`IdentityConflict` 防止名称/记录 id 误选；`capabilities.record_target=1` 与 App 统一能力门禁；指南中英同步；实机记录 id 和私有项目名替换为合成夹具。独立复核仍发现无唯一名称/tmux 的极端冲突无法定位，登记 T2.28，不冒称完全解决。
- 验证：修补树 Rust 1243/0/8（fmt、clippy 通过），Swift 1002，站点构建与测试通过；日志按 tree 存 `.git/sdd/`。初次 Rust 全量的一条新测试因未命名静默夹具被既有规则关闭而失败，修正夹具并重跑全量通过。旧 CLI 离屏负控 `launch-calls=0` 且提示升级；带 record_target 的样例按记录 id 调用一次。
- 历史补查：用户选择本轮也补查旧 Done；16 份 spec 共 97 条验收，81 条有原报告/源码/测试证据，16 条仍未勾选，逐份 Notes 记录来源；总账 `reports/historical-acceptance-review.md`。未批准跳过门禁，stage-clean 仍未通过。
- 隐私：Gitleaks 8.30.1 全 refs 118 commits/15.74 MB/11 个测试假凭据命中，逐项核实；公开 refs 103 commits。词表与历史 blobs 检查发现旧公开私有标签残留和本地未推送备份，当前源码已清理。本轮不重写 main/tags，不将 tip 修复冒充远端历史删除；私有扫描报告只在 `.git/stage-clean/`。
- E2E: 2026-11-17 本机试用版已换成撤回自动收拢后的修正版，CLI 产物哈希一致、App 签名通过、守护进程运行、Moss idle/queued=0；没有更新其他设备、没有发版。本轮离屏只验证 record-target 能力，不充当旧 spec 缺失的真机/视觉矩阵。
- DISTILL: 唯一记录与共享对话 id 是不同身份；自动关闭必须证明可替代性，不能只看时间；公开夹具须合成，禁词零命中不代表现场标识未泄漏；历史 Done 状态不能替代逐条验收证据。
- REPORT: 完成 = 精确定位主要路径、安全撤回、能力门禁、历史补查与脱敏审查；新独立 = 无；后续缺陷 = T2.26 批量回执、T2.27 既有清理 CAS、T2.28 显式定位；验收欠账 = T2.29 的 16 条；P3/P4/R1 与旧轮次延期项不变。
- 用户最终裁决 2026-11-17：先整理推送 feature，暂缓合并；main 不动，stage-clean 明确未通过，不开启新 feature。不因本轮代码测试通过改写旧验收状态。
- 聚合台账 2026-11-18：feature/004-twin-records，2→1（`0b2ab02` + `8b87fb4` → `fb70a1f`），备份 `refs/backup/pre-aggregate-20261118-record-target-review` 只在本地；dry-run 呈报后 apply，tree `ca5a0fb8f3e62ed5ad6d650ae1d37590ba3a1f77` 逐字节一致。另加一条独立收尾记录提交，不改 main/tags。
- 最终 L2：`twin-records-final`，上述 tree，rc=0/170.1 秒；Rust 1243/0/8，Swift 1002，site 70/0；fmt/clippy/build 通过。聚合后新提交差异 Gitleaks rc=0，无新增秘密命中。
- STAGE-CLEAN: 2026-11-18 status=blocked commits=[cc-moss:2→1+收尾记录] review=[自动收拢撤回,身份碰撞拒绝,CLI能力门禁,私有夹具修正; held:T2.26–T2.29] kanban=ok(37) acceptance=81/97。机制脚本 rc=1：真实阻塞为 16 项旧验收证据未齐；另将已跟踪的 `ScratchDefaults.swift` 与 `ScratchDefaultsTests.swift` 按 `/scratch` 名称误识为杂散文件，实读确认是偏好隔离测试及其回归保护，保留，不为了过门禁删测试。未加 SKIP-GATE、未改 gate。
- 用户裁决 2026-11-18：选 A——补齐 16 条证据并修正 gate 误报，完成后合并并发版，做好新 feature 的准备。
- T2.29 2026-11-18 完成：152 张离屏图 + 48 次离屏探针（临时 HOME、演示/测试夹具、全部 rc=0），按 spec 拼成对照图，证据与复现脚本在 `reports/acceptance-20261118/`。为取得 App 动作回执，`Render.swift` 加 `--archive-action unarchive|clean-all|restart-stale` 探针，演示替身补 `unarchive` 与 `restart --stale` 逐行回执；产品代码不变。真机三项由用户本机实测：T1.4 ⑦「T1.4 真机验收通过」、T2.4 ⑧「T2.4 也验证过了」、T2.4 ⑥ 发送简报关闭时的每日原文「安静，没弹通知」。T2.14 以本轮最终合并树本机 L2 代替借机核对。97/97。
- gate 修正 2026-11-18：larry-sdd `stage_clean_check.sh` 杂散规则 `/scratch` → `(^|/)scratch/`，新增 4 条单测（改前 2 红）；`ScratchDefaults*.swift` 不再被误报，仓根 `scratch/` 目录改为能抓到。
- REPORT（更新）: 完成 = 上述 + T2.29 验收补齐；后续缺陷 = T2.26、T2.27、T2.28；P3/P4/R1 与旧轮次延期项不变。
- 最终 L2 2026-11-18：`acceptance-final`，tree `22cca307`，rc=0/247 秒；Rust 1243/0/8，Swift 1002/135 suites，site 70/0；fmt/clippy/build 通过。Gitleaks 新提交无命中，私有词扫描零命中。
- STAGE-CLEAN: 2026-11-18 status=pass commits=[cc-moss:feature 4 提交 → #82 squash] review=[同上 + T2.29 证据] kanban=ok(37) acceptance=97/97。`stage_clean_check.sh` 全部 PASS；仅提示本地备份 ref `backup/main-before-p1-squash`（含发布前私有材料，永不推送，留待用户裁决）。证据日志改名为 `.txt` 后不再被当作杂散文件。
- 发版 2026-11-18：#82 → `f09e800`（合并树 = L2 树 `22cca307`）；#83 发版首跑被站点依赖审计拦下：picomatch GHSA-fc5q-39xc-vjpf 于 11-17 扩到 ≤4.0.7，上游无修复版，只经 Tailwind CLI 构建期文件监听引入。用户批准限期豁免：#84 → `db915d5`，按公告 id + 包名、2026-12-18 到期、出现修复版即失效，7 条单测，其他公告照常拦。#83 变基后全绿 → `e860a74`（合并树 = 分支树），tag `v0.3.13`；Release run 44268827946 四平台构建、归档检查、GitHub Release、Homebrew 公式全部成功；站点部署成功，中英 /changelog/ 已显示 0.3.13。
- E2E: 本机换 0.3.13 正式产物（校验和一致；dev CLI 备份 `cc-moss.bak-20261118174844-trial`，App 签名通过、旧 App 移入 backups/）；`kickstart -k` 后守护进程第一次没接上（last exit -9，日志无记录），再 kickstart 一次即运行 0.3.13，Moss idle/queued=0，doctor 无坏项。这是第二次见到（上次 11-17），未定位。真机验收见 T2.29。
- DISTILL: (1) 视觉验收要逐条对应 criterion 的维度（状态×宽度×明暗×语言），一张总数不算矩阵；对照图 + 探针回执 + 复现脚本一起入档。(2) 探针夹具要声明 CLI 能力，否则 App 的能力门禁会把动作挡掉——这是门禁生效的证据，不是失败。(3) 演示替身的批量回执要与真 CLI 同形（逐行带 session_id），否则探针报的「失败」是替身造成的。(4) 上游无修复版的公告用限期、限定范围、出修复即失效的豁免，不关掉审计。
- REPORT: 完成 = 记录定位、能力门禁、撤回自动收拢、97/97 历史验收、gate 误报修正、0.3.13 发布与本机升级；新独立 = 无；子任务 = 无；延后 = T2.26 批量回执、T2.27 既有清理 CAS、T2.28 显式定位、picomatch 豁免到期复查（2026-12-18 前）、`kickstart -k` 后守护进程偶发未接上、P3 T3.1、P4 T4.1/T4.2、R1。

- T2.30 2026-11-22 完成：用户「查一下 cc-moss 为什么空闲也占 30%」→「按 1 + 2 修」。根因是面板隐藏只 `orderOut`，工作中小环的 30 fps `TimelineView` 仍在跑且每帧重排整个面板。小环改由 Core Animation 转、面板隐藏或减少动态效果时移除动画（`WorkingSpin`，3 条单测）。真机 3 个会话工作中：面板关着 42%→0.1%，打开 0.6%。延后：`ls --json` 单次 1.8 秒 / 141 KB、守护进程每秒一次 `ps`。

- T2.33 2026-11-24 完成：tmux server 重启后会话编号重用（`$0` 等），旧死记录在库里仍为 `running`，导致 `label_tmux`/`mark_tmux` 误标无关会话、旧死记录还压住新活会话的标题同步。改为统一 `sync_tmux_marks`：核对进程存活且在对应会话窗格树内才认领；无活 Claude 归属时自动撤掉过期 `@managed-by cc-moss` 与 `@cc-moss-name`（不动其他工具的 `@managed-by`）；`sync_tmux_name_of` 仅在活会话间选主。新增 `tmux_runner` 与 server 重启重用 `$0`/`$1` 端到端测试。
- T2.32 2026-11-23 完成：用户批准独立 tmux 工具 ta 的标识方案「都按建议执行」。cc-moss 新建、恢复的 tmux 会话设会话级选项 `@managed-by cc-moss`；reconcile 给运行中缺标记的会话补上（每个 server 一次读）。ta 看到它只进入、不改名不关闭。Rust 全量 1253/0/8。
- T2.31 2026-11-22 完成：用户「把 ls --json 慢的问题也修了」。一次 `ls --json` 起 `ps` 186 次（107 次存活检查 + 79 次读已结束会话旧 pid 的启动参数）。`model_plan` 只读仍在运行的会话进程的参数（顺带修正 pid 被复用时读错进程）；macOS 存活检查改问内核（`proc_pidinfo`），启动时间按 `ps` 原样格式化。89 条会话 1.55 秒→0.05 秒；连带修好工作目录检查 200 ms 预算被拖光、59 条误报「无法检查」。Rust 全量 1248/0/8。

## Round 0.3.14–0.3.17 & 归档收口（2026-12-01）

- 发布汇总：v0.3.14（#89/#90，T2.30 工作小环隐藏零 CPU）、v0.3.15（#91/#92，T2.31 `ls --json` 单次内核判活提速 30×）、v0.3.16（#93/#94，T2.32 tmux 会话 `@managed-by cc-moss` 标记）、v0.3.17（#95/#96，T2.33 核实活进程归属再打标并清理过期标记）；四版均完成 Release、Homebrew 与站点部署。
- E2E: v0.3.14–v0.3.17 合并树 CI（Rust / Swift / site）与多机实机升级核验全绿；33/33 已落 spec 全在 `tasks/done/`，`draft`/`todo`/`in-progress` 均为空。
- DISTILL: (1) 面板隐藏时必须移除持续动画（Core Animation + 显式启停），不可留空转 `TimelineView`；(2) `ls --json` 热路径禁止按会话数线性拉起外部 `ps`，用内核 API + 仅查活进程；(3) 跨工具共享 tmux server 时，会话标记须基于当前活进程窗格归属实时核验并回收过期标记。
- REPORT: 完成 = P1（T1.1–T1.4）、P2（T2.1–T2.25、T2.29–T2.33）、反馈 F1–F74，交付至 v0.3.17；新独立 = `005-agy-support`（Google `agy` 支持、守护进程 Moss `claude`/`agy` 互斥切换、管家/主人双模式与诊断修复能力增强）；子任务 = `picomatch` 限时豁免复查（2026-12-18 前）；延后 = 原 P3/P4（T3.1 派发、T4.1 Slack、T4.2 在场路由，归入后续主机/Slack 渠道迭代）、T2.26–T2.28（记录定位边界技术债）、R1 随各后续迭代收口。
- ARCHIVE: 2026-12-01 经用户批准关闭滚动卡并迁入 `.sdd/archive/20261201-004-moss-agent/`。
