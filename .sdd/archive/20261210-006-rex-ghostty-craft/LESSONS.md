# LESSONS — 006-rex-ghostty-craft

> 格式遵循 `.sdd/config.md` `{LESSONS_TEMPLATE}`（三段式：**现象 → 根因 → 规避**），供后续迭代 `S0` 复发检查使用。

## 1. Opt-in 多路复用后端若无显式上下文门控，会误捕获宿主机日常终端会话

- **现象**：`Rex.app` 在每个普通终端窗格都会注入 `REX_BLOCK`；`hook.rs` 若仅凭 `REX_BLOCK` 存在就触发 `RexBackend::locate_from_env()`，会把默认 `tmux` 用户在 `Rex.app` 里裸开的会话标为 `backend = "rex"`，导致每次 hook 多花一次 `rex whoami`、`adopt` 被 `"in-rex"` 拒访，更严重的是 `cc-moss end` 执行 `rex kill -- <session_id>` 误杀整个多标签 Rex 会话。
- **根因**：把“终端模拟器的环境变量存在”等价于“用户已显式启用该多路复用后端”，未将 opt-in 开关（`[multiplexer] backend = "rex"` 或 `new --backend rex` 显式注入的 `CC_MOSS_HOST_BACKEND=rex`）前置为门控条件；同类问题也出现在 `doctor` 对默认 `tmux` 用户无条件探 `rex version`。
- **规避**：所有实验性/非默认后端的探测与归属必须由显式 opt-in 门控（配置命中或 `cc-moss new` 注入的非敏感上下文标记），且在已处于 `tmux` 内时直接跳过外层终端多路复用探针；`doctor` 在默认后端下做到字面级零外部探测。

## 2. 流式协议桥接与状态时间戳必须同步防 OOM、未来偏移钉死与陈旧复活

- **现象**：在 `host_rex.rs` 桥接 `rex events --json` / `program_status` 到 OSC 7501 状态层时，初版直接用 `BufRead::lines()`（无行长上限）并在 `MAX_OSC7501_DETAIL_BYTES` 检查前做 base64 编码，且未校验 `status::is_fresh_osc`（甚至在缺少 `updated_at` 时回退 `now_ms()`）。恶意或异常事件流既可触发无界内存分配，也可写入未来时间戳永久钉死单调守卫 `osc_updated_at <= ?`，或用旧状态覆盖更新的 Hook。
- **根因**：在核心解析器（`status.rs`）已做严密防御的情况下，上层适配器/桥接层误以为“转发给核心解析器就安全”，忽略了读流前的内存边界与写库前的时钟单调新鲜度语义。
- **规避**：任何外部 NDJSON/事件流适配器一律使用固定字节上限的有界读行器（超长行边读边丢弃至 `\n` 不扩容），在编码/反序列化前先卡大小上限；写库前必须同步校验时间戳存在、`is_fresh_osc(ts, now)`、严大于 `last_active_at_ms` 且单调递增，杜绝以 `now_ms()` 伪造缺失时间戳。

## 3. 跨端 JSON 协议增量演进时，macOS 客户端应优先消费结构化对象而非展示文案

- **现象**：① `doctor --json` 同时输出了结构化五态对象 `toolkit_skill` 和 `checks` 数组里的英文名 `"toolkit skill"`，但 `InstallPlan.swift` 初版只按 `"toolkit skill"` 匹配 `checks`，不仅耦合未本地化字符串，还将 `skills::status_for` 读盘报错的 `Mark::Warn` 误判为 `.needsUpdate`；② `ls --json` 新增 `backend` 与 `activity` 字段后，macOS `Snapshot.swift` 未同步解码导致 Rex 会话在面板里降级为 `.copyPath` 并弹出必定失败的「移进 tmux」按钮。
- **根因**：把 CLI 面向人类阅读的 `checks` 列表当成机器契约，并在后端新增字段时把客户端视为独立只读边界，未把跨端契约同步检查纳入同一验收门禁。
- **规避**：CLI 侧凡服务于 GUI/Web 的字段均提供稳定结构化对象与显式枚举；Swift/Web 侧始终优先解码结构化字段（仅在旧 CLI 缺字段时回退兼容路径），并在 R1 跨端评审清单中强制逐字段核对 `ls --json`、`doctor --json`、`events --follow --json` 与 `host check --json`。

## 4. macOS 异步子进程管道与 `DispatchQueue` 事件流存在跨线程生命周期竞态

- **现象**：① `BoundedSubprocess` 超时回调里直接关闭正被阻塞 `readDataToEndOfFile()` 持有的 `FileHandle`，存在竞态崩溃风险；② `EventFeed` 用独立 `Task { @MainActor in ... }` 转发每一行 NDJSON 时，Swift 并发不保证多 Task 的 FIFO 顺序，可能乱序丢失边界刷新；③ `FullDiskAccess.probeEffective` 吞掉 `CancellationError` 并覆盖已缓存有效授权状态；④ `WelcomeWindow` 全窗口可拖拽属性会劫持内嵌拖放授权卡片的拖拽手势。
- **根因**：在 `Foundation.Process` + `FileHandle` 阻塞 I/O 与 Swift Concurrency 混用时，未隔离句柄关闭所有权、未保证主线程消费保序、误把任务取消当作授权失败。
- **规避**：子进程超时先 `terminate()` 待进程退出排空后再关闭句柄；流式 NDJSON 回调使用 `DispatchQueue.main.async` 保证严格 FIFO 顺序，并在 `cliPath` 切换重连时同步 `cursor.reset()`；所有异步探测严格区分 `CancellationError` 早退不写回状态；包含拖拽源的窗口关闭 `isMovableByWindowBackground`。

## 5. 跨平台文件监听与安全策略门禁的隐蔽边界（Linux `inotify`、软链、`restore` 参数）

- **现象**：① Linux `inotify` 监听目录的 `IN_CLOSE_WRITE` 会在 SQLite `.lock` 文件频繁开关时触发 SSE 空转；② 复用 `proactive.rs` 子代理探测时，AGY 旧逻辑按 workspace 目录扫描会把同目录多会话互相误归，且进程树探测未排除工作区路径内含项目名的普通进程；③ `[restore]` 规则校验若只匹配小写长参数或在剥离控制字符后再跑 preflight，会被大写参数、聚簇短选项（`-cp`）或控制字符绕过；④ `skills` 目录支持根软链共享但叶软链/悬空软链若不分层检查会被符号链接越界写入。
- **根因**：对 Linux/macOS 文件系统事件粒度、同工作区多会话归属、命令行参数变形及符号链接穿透边界缺乏显式负向用例。
- **规避**：Linux `inotify` 严格按目标文件名过滤（仅放行 `registry.changed` 等目标文件）；AGY 子代理归属严格沿 `parent_id` 链（8 跳防环）而非目录匹配；`[restore]` 强制在过滤前 fail-closed 拦截控制字符、大小写不敏感长选项及聚簇短选项，并在 `adopt` 发 `SIGTERM` 前与开机恢复前双前置拦截；`skills` 对根软链与叶/悬空软链分层校验并统一 `O_NOFOLLOW | O_NONBLOCK` 读写。
