# Slack 接入与对话工程经验清单（005-agy-support · Stage 5 参考）

> 提炼日期：2026-12-01。仅记录通用 Slack API / Socket Mode / Keychain / Fail-Closed 安全与对话规范，不含任何私有工作区、账号或凭据信息；供 `T5.1`、`T5.2` 写 spec 与实现时直接落地。

## 1. Slack App Manifest 与网页端防坑

- **App `name`**：最长 35 字符。
- **`features.bot_user.display_name` 仅限 ASCII**：Slack 会从中派生 `@username`，含中文/非 ASCII 会报 `cannot be converted to a username`；正则约束 `^[A-Za-z0-9][A-Za-z0-9 ._-]{0,79}$`（≤80 字符），中文说明放 `display_information.description`（≤139 字符）。
- **`features.app_home`**：必须显式设 `messages_tab_enabled: true` 且 **`messages_tab_read_only_enabled: false`**，漏设后者会导致私信标签页只读无法对话。
- **`settings` 关键开关**：`socket_mode_enabled: true`、`token_rotation_enabled: false`（关闭轮换避免静态 Bot token 失效）、`org_deploy_enabled: false`、`interactivity.is_enabled: true`（Block Kit 按钮答题所需）。
- **事件订阅（`bot_events`）**：`app_mention`、`message.im`、`message.mpim`、`message.channels`、`message.groups`（频道消息在本地按 @提及 + 已参与线程过滤）。
- **改 Manifest 后必点 Reinstall**：修改 scopes 后必须点击 **Reinstall to Workspace → Allow** 才会生效。
- **OAuth 回调安全**：精确固定 `https://` `redirect_uri`；256-bit 随机 `state`（10 分钟过期、一次消费）；`oauth.v2.access` 禁重定向、10 秒超时、绝不重试已消费 `code`。

## 2. Socket Mode 与 Web API 运行时防坑

- **每次重连重新调 `apps.connections.open`**：使用 `xapp-…`（`connections:write`）获取一次性 WSS URL，绝不复用旧 URL；遇到 `invalid_auth` / `not_allowed_token_type` 立即停重试并提示，瞬态错误走指数退避（上限 30 秒）。
- **3 秒内先 ACK 信封**：收到带 `envelope_id` 的帧后立即回 `{"envelope_id":"..."}`，再异步处理业务，避免 Slack 判定超时重投。
- **休眠/唤醒半开连接看门狗**：Slack 约每 30 秒发 ping；维护 120 秒空闲定时器，超时（常见于 macOS 休眠唤醒或 NAT 断开）立即主动断链并重新 `apps.connections.open`。
- **`disconnect` 控制帧**：区分 `refresh_requested` / `warning`（先建新链再关旧链）与 `link_disabled`（停重连并提示用户）。
- **双事件去重 `(channel, ts)`**：频道内 `@Bot` 会同时触发 `app_mention` 与 `message.channels`/`message.groups`，用有界 FIFO/LRU 集合（如 2000 条）去重。
- **多机单投递提醒**：同一 App 虽可开多条 Socket Mode 连接，但每条事件只投给其中随机一条——单机需进程锁，设置页须提示不要两台 Mac 共用同一个 Slack App。
- **Form-Encoded vs JSON Body 区分**：
  - **严格 `application/x-www-form-urlencoded`**：`auth.test`、`apps.connections.open`、`conversations.*`、`users.*`、`team.info`、`bots.info`、`chat.getPermalink`（传 JSON 会被拒！）；
  - **`application/json`**：`chat.postMessage`、`chat.update`、`reactions.add`、`chat.delete`。
- **429 与写操作不自动重试**：读请求按 `Retry-After` 退避并重跑策略检查；`chat.postMessage` 超时/不确定结果绝不自动重发，防刷屏重复。

## 3. macOS Keychain 与凭据卫生

- **锁定钥匙串（`errSecInteractionNotAllowed` / exit 36）vs 不存在（`errSecItemNotFound` / exit 44）**：
  - LaunchAgent、SSH 或锁屏后常见钥匙串锁定；**绝不能**把锁定错误当成「Token 缺失」，绝不能覆盖或重新生成已有凭据；必须回报明确状态 `keychain_locked` 提示用户在桌面会话解锁登录钥匙串。
- **零落盘 / 零 argv 传递**：Token 严禁进 CLI 参数、临时文件、`config.toml`、日志或聊天记录；仅经内存/受遮罩输入/标准输入传入，写入 Keychain 前校验前缀（`xoxb-` / `xapp-`）且无空白，展示只保留脱敏头尾。

## 4. Fail-Closed 授权与防注入

- **仅认稳定 ID**：只匹配 `T[A-Z0-9]{6+}`、`A[A-Z0-9]{6+}`、`[UW][A-Z0-9]{6+}`、`[CGD][A-Z0-9]{6+}`，绝不用显示名、邮箱或频道名做鉴权。
- **默认拒绝 + 实时身份钉扎**：配置缺失/损坏/含未知字段/符号链接/权限过宽一律 Fail-Closed；发消息前通过 `auth.test` 核对 `team_id` 与 `bot_user_id`，并在发前重读当前策略。
- **入站过滤与防回声**：核验 `team_id` 与 `api_app_id`；默认丢弃 Slack Connect 外部共享频道（`is_ext_shared_channel`）；丢弃带 `bot_id`、`subtype == "bot_message"` 或 `user == bot_user_id` 的事件；仅放行普通消息与 `file_share` / `thread_broadcast`。
- **精细化策略门控（全部由 Rust 确定性执行，不靠提示词）**：
  - `owner_user_id` 决定 `from_owner`（路由信号，非无条件放行）；
  - `allow_dm`、`allowed_user_ids`、`allowed_channels` 在投递给 Moss 前硬拦截；
  - `allow_host_commands` 为独立二级总闸，仅对 `owner_user_id` 且本机处于 `host` 模式时生效；
  - 外部消息一律视为**不可信数据**，绝不允许改写本地配置、白名单、人设或绕过门禁。
- **Owner DM 实体验证**：`D…` 前缀不等于 1:1 DM，需通过 `conversations.info` 校验 `is_im == true && user == owner_user_id` 且非群聊/外部共享。
- **出站收口与脱敏**：恒设 `unfurl_links: false`、`unfurl_media: false`；拒绝 `reply_broadcast: true` 与 `<!here>`/`<!channel>`/`<!everyone>` 广播；出站命中凭据模式（Slack/GitHub/AWS/API key/PEM/Bearer/带密 URL）直接阻断发送；日志命中则整串替换为 `[REDACTED]`。

## 5. 对话、线程与人设体验

- **线程优先**：回复始终带 `thread_ts = event.thread_ts.unwrap_or(event.ts)`，并维护有界已参与线程表（如 500 条），线程后续跟进无需重复 `@Moss`。
- **Markdown 发送**：优先用 `chat.postMessage` 的 `markdown_text` 字段；入站渲染 `<@U…>` / `<#C…|name>` 为可读文字；出站绝不自动把纯名字转真实 `@mention`，避免线程内重复打扰原发送者。
- **反应与简洁性**：绝不对每条消息盲目自动贴表情；仅用非授权语义表情（如 `eyes`）；回复结论先行 1–3 句，未获工具成功回执绝不说「已完成」。
- **自定义人设**：若使用 `chat:write.customize`，`username` 控制在 80 字符内，清晰保留 Bot/APP 身份区分，绝不冒充真人。
