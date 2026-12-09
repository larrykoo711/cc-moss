# LESSONS — 007-moss-kube-agent

> 格式遵循 `.sdd/config.md` `{LESSONS_TEMPLATE}`（三段式：**现象 → 根因 → 规避**），供后续迭代 `S0` 复发检查使用。

## 1. 代理出口辅助队列绕过主出口策略与 Taint

- **现象**：新增 `progress-say/` 中途进展与委派回传通道后，若只做 `channel_id` 校验，Plane A 经 `--channel` 可向任意 Bot 可达频道/私信发消息，且跳过 `turn-taint.json` 与长文 Markdown 分片。
- **根因**：把新出口路径当成“轻量旁路”单独写了一套简化 `chat_post_message`，未复用主出口的 `authorize_outbox_target`、`post_to_owner_dm` 与渲染分片器。
- **规避**：任何新增 Slack/外部消息出口（无论主回复、主动通知、进度播报还是委托摘要）必须强制共用同一鉴权 + Taint 门禁 + 渲染分片器，发送成功或命中永久拒绝后再删除队列文件。

## 2. 带外终止（`TurnAbort`）不可早于回合闭合清空 Taint

- **现象**：用户点「先停掉」触发 `pane.key("Escape")` 后若立即清空 `turn-taint.json` 并调用 `courier.done()`，后端尚未 unwind 的工具调用会在无污点状态下继续执行并绕过 Step-Up 审批。
- **根因**：把“已发出中断按键”等价于“旧回合已真正停止”。
- **规避**：引入 `AbortingTurn` 状态机，保持 `turn-taint.json`、`active_turn_id` 与收件箱锁武装直到 `transcript::turn_open` 归零且终端空闲；超时未确认时宁可保留污点也不盲清。

## 3. Owner DM 活跃 Assistant 线程导致裸 `!approve` / `!deny` 失配

- **现象**：将审批卡发进 Owner 活跃 Assistant 线程 `T_root` 后，Slack 返回卡片消息 `ts = T_card != T_root`，导致在 `T_root` 内回复裸 `!approve` 匹配不到 Step-Up 卡或串批无关 Ask。
- **根因**：`StepUpRequest` 与 `PushedAsk` 只记录了用于 `chat.update` 的消息 `ts`，未区分所在父线程 `pushed_thread_ts`。
- **规避**：对发往线程内的交互卡片同时持久化 `pushed_message_ts`（更新用）与 `pushed_thread_ts`（线程回复匹配用），同线程多张待处理卡存在时对裸指令 fail-closed 报错并列出短 ID。

## 4. macOS 视图 `body` 主线程同步文件 I/O 与面板休眠竞态

- **现象**：① 在 `View.body` 直接用 `FileManager` + `NSImage(contentsOfFile:)` 读外部路径，既在 `@MainActor` 同步阻塞又缺 `O_NOFOLLOW`/大小/UTI 校验；② 启用面板休眠后，系统通知预置的 `selectedID` / `focusAsk` 在视图挂载时因 `.onChange` 缺 `initial: true` 不触发滚动；③ `try? await Task.sleep` 吞掉 `CancellationError` 导致关闭面板时反向触发未节流刷新。
- **根因**：把文件系统读取当成纯内存计算、把休眠前后视图生命周期当成常驻视图、误用 `try?` 吞掉结构化并发取消信号。
- **规避**：磁盘图像加载一律走后台 `actor` + `O_RDONLY | O_NOFOLLOW | O_NONBLOCK` + `fstat` 限长 + `CGImageSourceCreateThumbnailAtIndex` 降采样；可休眠列表的定位监听一律带 `initial: true`；所有 `Task.sleep` 取消必须 `guard !Task.isCancelled` 早退。

## 5. 测试占位令牌触达 GitHub Push Protection 与 Linux CI 跨平台差异

- **现象**：① 测试里直写模拟 `xoxb-...`/`xapp-...` 字面量在本地未拦截，推送时被 GitHub Push Protection 阻断；② `install.rs` 仅在 macOS 读取的字段在 Ubuntu CI 触发 `-D warnings`；③ `api.rs` 新增分页 mock 单次 `stream.read()` 在 Linux loopback 下截断 POST body；④ `agy_e2e` 多线程写临时脚本在 Linux 触发 `ETXTBSY`。
- **根因**：未在 push 前跑 `gitleaks git`；本地为 macOS 单平台，未覆盖 Linux 内核对 TCP 分段与 `fork()+execve()` 的差异。
- **规避**：测试占位令牌一律通过 `concat!`/`+` 拼接并在 push 前跑 `gitleaks git`；平台条件字段配 `cfg_attr`；HTTP mock 一律按 `Content-Length` 循环读完 body；多线程测试执行新写脚本统一走 `ExecutableFileBusy` 重试包装器。
