# 007-moss-kube-agent — 档案导航中枢

> **定位**：将 `cc-moss` 的主人 Agent 模式（命名 **`moss-kube agent`**）从「单窗被动聊天桥」升级为驻扎在授权 Mac 上的**数字人员工**——双平面物理隔离、组织/频道/Topic/线程感知、有人味儿的人类沟通、Slack 富产物交付（Block Kit / Canvas / `.md` / `.html`+`.png`）、分层记忆与受控自进化、Rust 确定性 0-Token 巡检、纵深安全，以及 **Phase 5–8 内嵌式 Web 控制台（Warm Moss Studio 6 视角 + `ConsoleShell variant="inset"` 浮岛内嵌画布，`larry-design` & `larry-ui`）与数字员工标准 4 列 Todos 任务看板（`backlog/doing/review/done`）**。
>
> **状态**：📦 **已归档（`archive/20261209-007-moss-kube-agent` · 全 8 Phase × 21 Task，`T1.1`–`T8.2`，21/21 Done）**，先后通过 Phase 4、Phase 5–8、全分支安全审计与 Post-Merge Slack/macOS 三路深审四轮重型评审（均正式签发 **PASS，零残余 P0/P1**，见 [reports/phase4-r1-review.md](reports/phase4-r1-review.md)、[reports/phase5-8-r1-review.md](reports/phase5-8-r1-review.md)、[reports/full-branch-review-and-security-audit.md](reports/full-branch-review-and-security-audit.md) 与 [reports/slack-macos-review-20261209.md](reports/slack-macos-review-20261209.md)），并已合并至 `main` 通过 GitHub Actions **CI 7/7 全绿（`48265072403`）+ Site 全绿**。经验沉淀见 [LESSONS.md](LESSONS.md)。

## 档案索引

| 文件 | 角色 | 何时读 |
|---|---|---|
| [DESIGN-moss-kube-agent.md](DESIGN-moss-kube-agent.md) | 权威架构设计（M1–M8 数字员工底座 + §6 M9 内嵌 Web 控制台 4 域 × 10 模块 & Todos 看板） | 评审或写任何 Task Spec 前必读 |
| [DESIGN-console-ux.md](DESIGN-console-ux.md) | **Warm Moss Studio 未来数字人交互与可视化设计规范**（锁定 Direction B、10 大模块去表格化视觉组件与 `.sdd/design-voice.md` 拟人文案） | 写 `T5.3`–`T8.1` 前端 Spec 与实现前必读 |
| [PLAN.md](PLAN.md) | 全量任务拆解（**8 Phase × 21 Task，21/21 Done**）、依赖图、并行波次、Kanban 真相表与日志 | 冷启动接手、派发与验收必读 |
| [LESSONS.md](LESSONS.md) | 迭代经验沉淀（三段式：现象 → 根因 → 规避） | 后续迭代 S0 复发检查必读 |
| [playground.html](playground.html) | 交互式 TODO 编排看板与架构评审页（`#kanban` 泳道/分列视图 + Step TODO 抽屉） | 可视化评审、查进度与依赖 |
| [diagrams/console-digital-human-prototype.html](diagrams/console-digital-human-prototype.html) | **Warm Moss 未来数字人高保真交互原型**（7 大核心画面真实可视化与拟人操作可点体验） | 用户终审确认与前端 `## 对标卡` 基准 |
| [diagrams/console-direction-board.html](diagrams/console-direction-board.html) | 早期 3 套视觉方向比选板（已拍板锁定 Direction B） | 历史决策留痕 |
| [notes/benchmark-and-human-voice.md](notes/benchmark-and-human-voice.md) | OpenClaw / Hermes Agent / tmux 参考架构三家对标证据、`find-skills` 9 大沟通技能精粹与 Slack 2026 渲染实测事实 | 实施 P1–P8 查具体协议与陷阱 |

## 关键事实与铁律

- **宿主配置**：见 `../config.md`（公开开源仓，严禁出现主机名、内网 IP、真实邮箱/账号/工作区 ID 与凭据）。
- **双写校检**：任何修改 `PLAN.md` 任务后必跑 `python3 ~/.claude/skills/larry-sdd/scripts/gen_kanban.py PLAN.md --check playground.html`。
- **P1 零重授权红线**：P1（T1.1–T1.4）全部复用现有 14 项 Slack OAuth 权限，用户无需重新安装 App 即可获得双平面隔离、花名册/Topic/线程感知、人味沟通与 Block Kit 富排版；P2（T2.1–T2.2）增补 `files:write`、`files:read`（+ 可选 `canvases:write`）时必须带 `missing_scope` 优雅降级。
- **隔离测试红线**：所有 Rust 集成测试走临时 `HOME` / 隔离 tmux socket / 本地 loopback mock Slack API，绝不碰用户真实会话、Keychain 或生产 Slack。
