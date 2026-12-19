//! Chinese `--help`. Built only when help or a usage error is shown, so the
//! hooks never pay for choosing a language.

use clap::{Arg, ArgAction, Command};

/// The help layout, with our own full-width headings: clap's `{all-args}`
/// would add ASCII colons. Sections a command does not have are left out.
fn template(cmd: &Command) -> String {
    let mut t = String::from("{about-with-newline}\n用法：{usage}\n");
    if cmd.has_subcommands() {
        t.push_str("\n命令：\n{subcommands}\n");
    }
    if cmd.get_positionals().any(|a| !a.is_hide_set()) {
        t.push_str("\n参数：\n{positionals}\n");
    }
    t.push_str("\n选项：\n{options}{after-help}");
    t
}

const AFTER_HELP: &str = "不带命令直接运行 `cc-moss` 会打开会话选择器（就是 `t`）。";

/// (subcommand, argument id, help). An empty argument id is the command's own
/// description; an empty subcommand is `cc-moss` itself.
const TEXT: &[(&str, &str, &str)] = &[
    (
        "",
        "",
        "崩溃也不怕：可恢复的 Claude Code 会话，住在 tmux 里",
    ),
    ("ls", "", "列出会话：先列中断的，再列运行中的"),
    ("ls", "all", "也列出主动关闭的会话"),
    ("ls", "archived", "只列归档的会话（平时不列）"),
    ("ls", "json", "机器可读的输出（schema 1）；归档的会话也在里面"),
    ("check-directory", "", "只读检查会话工作目录；通过时静默，不启动会话"),
    ("check-directory", "json", "逐路径返回结构化结果，最多64个路径"),
    ("check-directory", "paths", "要检查的绝对工作目录"),
    (
        "events",
        "",
        "会话刚发生了什么，按先后列出（给 App 和脚本用）",
    ),
    ("events", "json", "机器可读的输出（schema 1）"),
    (
        "events",
        "since",
        "只要这个序号之后的事件；不给就是最近 50 条",
    ),
    ("events", "limit", "最多返回这么多条（至少 1）"),
    (
        "events",
        "follow",
        "持续流式输出新事件（配合 --json 按每行一条 NDJSON 实时刷新）",
    ),
    ("events", "slot", "只看指定会话的事件（名称、tmux 名或 id 前缀）"),
    (
        "wait",
        "",
        "阻塞等待指定会话进入空闲、停止或需要处理状态（命中返回 0，超时返回 124）",
    ),
    ("wait", "target", "会话名、tmux 名或 id 前缀"),
    (
        "wait",
        "until",
        "等待的目标状态：idle（默认）、stopped、attention 或 any",
    ),
    (
        "wait",
        "timeout",
        "最长等待时长（如 500ms、30s、2m、1h、60）；不给则一直等待",
    ),
    ("wait", "json", "机器可读的输出（schema 1）"),
    (
        "new",
        "",
        "新建一个命名的 Claude Code 会话，独占一个 tmux 会话",
    ),
    ("new", "name", "会话名，默认用目录名"),
    ("new", "dir", "工作目录（默认当前目录）"),
    ("new", "agent", "使用哪个代理：claude 或 agy（默认读取 config.toml 的 sessions.default_agent）"),
    ("new", "backend", "使用哪个终端复用后端：tmux（默认）或 rex（实验性，默认读取 config.toml 的 multiplexer.backend）"),
    ("new", "parent", "moss-team 组织架构下的直属上级会话（名称/slot_id）或 `moss`（主人模式）"),
    ("new", "role", "moss-team 组织角色标签（如 leader、worker、reviewer）"),
    ("new", "group", "moss-team 所属分组/项目标签（默认工作区目录名）"),
    ("new", "peer", "与已有会话建立平级协作连线（可重复传入）"),
    ("new", "prompt", "新会话 TUI 就绪后自动投递的初始提示词（自动启用 --wait-ready）"),
    ("new", "prompt_file", "从本地 UTF-8 文件读取初始提示词（上限 64 KiB，自动启用 --wait-ready）"),
    ("new", "wait_ready", "等待新会话 TUI 就绪并在 registry.db 完成注册"),
    ("new", "ready_timeout", "等待就绪/注册的最长时长（如 30s、2m；默认 45s）"),
    ("new", "detach", "建好后先不进入"),
    ("new", "yes", "兼容旧命令；新建不会恢复已有同名会话"),
    ("new", "json", "返回本次新会话的结构化回执（传入 --prompt/--prompt-file 时自动 --detach，否则需配合 --detach）"),
    ("new", "safe", "这一次按普通模式开，不用 bypass，连配置里 default_args 额外加的也不用"),
    ("new", "bypass", "这一次显式开启 bypass 权限模式（对 claude 与 agy 均注入 --dangerously-skip-permissions）"),
    (
        "new",
        "claude_args",
        "传给 claude 的额外参数，例如 `--model opus`；`--` 可写可不写",
    ),
    (
        "setup",
        "",
        "安装 Claude Code 钩子，让会话自动登记到 cc-moss",
    ),
    ("setup", "dry_run", "只看 diff，什么都不写"),
    ("setup", "yes", "不问直接应用（stdin 不是终端时必须加）"),
    (
        "setup",
        "uninstall",
        "移除 cc-moss 钩子和 `t` 别名，其余原样保留",
    ),
    ("setup", "agent", "要配置哪个代理的钩子：all（默认）、claude 或 agy"),
    (
        "setup",
        "settings",
        "要修改的设置文件 [默认：~/.claude/settings.json]",
    ),
    (
        "setup",
        "zshrc",
        "要移除旧版 `t` 函数的 zsh 启动文件 [默认：~/.zshrc]",
    ),
    ("setup", "no_skills", "跳过安装或移除内置的 `cc-moss-toolkit` skill"),
    (
        "setup",
        "skills_only",
        "只同步（或配合 --uninstall 移除）内置的 `cc-moss-toolkit` skill",
    ),
    (
        "setup",
        "reconcile",
        "升级后幂等对账：仅刷新已安装的过期钩子、托管 skill 与失效别名软链，不改 shell 配置",
    ),
    (
        "install",
        "",
        "一次装好终端：钩子、skill、tmux、starship、shell 区块，以及它们需要的工具（macOS 上还有状态栏 App）",
    ),
    ("install", "with", "额外安装可选部分：aliases"),
    (
        "install",
        "skip",
        "不装某一部分：hooks、skills、tmux、starship、shell、app 或 aliases",
    ),
    (
        "install",
        "replace_starship",
        "用 cc-moss 的 starship 配置替换你现有的",
    ),
    (
        "install",
        "uninstall",
        "撤销 install：移除它加的钩子、配置块和文件，以及状态栏 App（macOS）",
    ),
    ("install", "dry_run", "只看会改什么，不做任何改动"),
    ("install", "json", "配合 --dry-run：以 JSON 列出每一部分的状态（给状态栏 App 用）"),
    ("install", "yes", "不问直接应用"),
    (
        "doctor",
        "",
        "体检钩子、别名、tmux、starship、shell 区块和工具",
    ),
    ("doctor", "fix", "把缺失或失效的别名链接重新建好"),
    ("doctor", "sessions", "各会话和安装情况：一张简短的表（加 --json 是给 Moss 体检用的事实）"),
    ("doctor", "json", "机器可读的输出（schema 1）"),
    (
        "alias",
        "",
        "给 cc-moss 命令起你自己的名字，任何 shell 里都能用（`t` 就是一个）",
    ),
    ("alias ls", "", "列出你的别名，以及每个能不能用"),
    ("alias ls", "json", "机器可读的输出（schema 1）"),
    ("alias add", "", "添加别名，或者修改它要运行的命令"),
    ("alias add", "force", "名字已经是 PATH 上的命令时也照样用"),
    ("alias add", "json", "机器可读的输出（schema 1）"),
    ("alias add", "name", "别名：只能用 a-z、0-9、- 和 _"),
    ("alias add", "command", "它要运行的 cc-moss 命令和参数"),
    ("alias rm", "", "删除别名和它的链接"),
    ("alias rm", "json", "机器可读的输出（schema 1）"),
    ("alias rm", "name", "要删除的别名"),
    (
        "config",
        "",
        "查看或修改 config.toml 里的设置（`config set --help` 里列着都有哪些）",
    ),
    ("config get", "", "显示一项设置的值（没设置过就显示默认值）"),
    ("config get", "json", "机器可读的输出（schema 1）"),
    ("config get", "key", "设置项，比如 ui.language 或 moss.daily_checkup"),
    (
        "config set",
        "",
        "修改一项设置；文件里的注释和其他内容原样保留",
    ),
    ("config set", "json", "机器可读的输出（schema 1）"),
    ("config set", "key", "设置项，比如 ui.language 或 moss.daily_checkup"),
    (
        "config set",
        "value",
        "新的值；ui.language 可以是 auto、zh 或 en，开关是 true 或 false",
    ),
    (
        "send",
        "",
        "经由持久化收件箱向正在运行的会话发消息（或用 --raw-immediate 立即键入终端）",
    ),
    (
        "send",
        "target",
        "目标会话名（Claude 会话名、tmux 名、id 前缀或 `moss`）",
    ),
    (
        "send",
        "priority",
        "投递优先级（urgent 或 normal；urgent 优先出队）",
    ),
    (
        "send",
        "wait_delivered",
        "等待投递确认的最长秒数（仅传标志时不带值默认为 30 秒）",
    ),
    (
        "send",
        "raw_immediate",
        "跳过持久化收件箱，立即直接键入会话终端",
    ),
    ("send", "from", "可选的发送者显示名称覆盖"),
    (
        "send",
        "dedup_key",
        "可选去重/折叠键（离线 Outbox 自动按同键折叠并用于收件箱幂等去重）",
    ),
    (
        "send",
        "epoch",
        "可选单调递增 fencing epoch（用于跨设备/跨实例防脑裂校验）",
    ),
    (
        "send",
        "watchdog_id",
        "可选看门狗标识，配合 `--epoch` 绑定到指定看门狗作用域",
    ),
    (
        "send",
        "no_queue",
        "对端不可达时立即失败，不写入本地持久化 Outbox",
    ),
    ("send", "json", "机器可读的输出（schema 1）"),
    ("send", "text", "要发的话；多行会原样整段送达"),
    ("msg", "", "查询单会话持久化消息的投递状态"),
    ("msg status", "", "按消息 ID 查看持久化收件箱消息的投递状态"),
    ("msg status", "id", "消息 ID（由 `cc-moss send` 返回的 ULID）"),
    ("msg status", "json", "机器可读的输出（schema 1）"),
    ("inbox", "", "查看各会话的持久化收件箱"),
    ("inbox list", "", "列出待投递（或全部）单会话持久化收件箱消息"),
    (
        "inbox list",
        "target",
        "可选目标会话名或槽位 ID；省略则列出全部会话",
    ),
    ("inbox list", "all", "同时显示已送达、已过期与失败的历史记录"),
    ("inbox list", "json", "机器可读的输出（schema 1）"),
    (
        "inbox ingest",
        "",
        "经由内置零信任 IngressGuard 接收跨设备或跨实例消息信封",
    ),
    (
        "inbox ingest",
        "from_peer",
        "SSH 传输层声明的来源对端标识（必须与信封 from_device 一致）",
    ),
    (
        "inbox ingest",
        "local_instance",
        "按本机 `[instances.*]` 白名单（而非 `[peers.*]`）校验入站权限",
    ),
    (
        "inbox ingest",
        "envelope",
        "从常规文件读取信封 JSON（`O_NOFOLLOW` 打开）；省略则从标准输入读取",
    ),
    ("inbox ingest", "json", "机器可读的输出（schema 1）"),
    ("interrupt", "", "中断运行中的下级会话（发送 Escape 并可选追加新指令）"),
    (
        "interrupt",
        "target",
        "目标会话名（Claude 会话名、tmux 名或 id 前缀）",
    ),
    (
        "interrupt",
        "then",
        "可选的高优先级后续指令，待会话空闲后立即投递",
    ),
    (
        "interrupt",
        "abort_shell",
        "若会话仍在执行前台 shell 命令，额外发送一次 Ctrl-C",
    ),
    (
        "interrupt",
        "timeout",
        "等待目标会话转为空闲的最长秒数（默认 8 秒）",
    ),
    ("interrupt", "json", "机器可读的输出（schema 1）"),
    ("compact", "", "对空闲的下级会话触发 `/compact` 压缩上下文"),
    (
        "compact",
        "target",
        "目标会话名（Claude 会话名、tmux 名或 id 前缀）",
    ),
    ("compact", "focus", "可选的压缩保留重点说明，附加在 `/compact` 后"),
    ("compact", "json", "机器可读的输出（schema 1）"),
    ("update", "", "看看 cc-moss 有没有新版本，有就装上"),
    ("update", "check", "只看看，不做任何改动"),
    (
        "update",
        "schedule",
        "安排守护进程在排空当前回合后通过 restart-sentinel 安全升级重启",
    ),
    (
        "update",
        "channel",
        "配合 --schedule：升级后发送回执的 Slack 频道或 DM ID",
    ),
    (
        "update",
        "thread",
        "配合 --schedule：升级后发送回执的 Slack 父线程时间戳（thread_ts）",
    ),
    (
        "update",
        "reason",
        "配合 --schedule：记录在升级哨兵中的简短原因",
    ),
    (
        "update",
        "json",
        "配合 --check 或 --schedule：把结果按 JSON 输出",
    ),
    ("update", "yes", "不问直接升级"),
    ("pick", "", "选择会话、中断的会话或目录（就是 `t`）"),
    ("pick", "query", "打开时先搜这个，比如 `cc-moss pick api`"),
    (
        "restore",
        "",
        "把中断的会话恢复回来，每个独占一个 tmux 会话",
    ),
    ("restore", "yes", "不问直接恢复"),
    ("restore", "provider_default", "按当前渠道的模型设置恢复会话"),
    ("restore", "require_unknown_config", "仅在记录来源仍未知时接受本次选择，变化后需重新确认"),
    ("restore", "expected_source_revision", "仅在原来源计划版本未变化时接受替换配置"),
    ("restore", "exact_slot_id", "内部精确slot与完整会话UUID匹配，不按名称解析"),
    ("restore", "config_source", "仅本次恢复使用默认配置来源（取消 CLAUDE_CONFIG_DIR），只允许一个目标"),
    ("restore", "config_dir", "仅本次恢复使用指定的绝对、已存在配置目录，只允许一个目标"),
    ("restore", "dry_run", "只列出会恢复哪些，不做任何改动"),
    (
        "restore",
        "json",
        "配合 --yes：把每个会话的结果按 JSON 输出（给菜单栏 App 用）",
    ),
    (
        "restore",
        "names",
        "只恢复这些会话（Claude 名、tmux 名或 id 前缀）",
    ),
    ("attach", "", "跳到会话所在的 tmux 会话"),
    ("attach", "name", "会话名"),
    ("close", "", "不再提示恢复这些会话"),
    ("close", "names", "会话名"),
    ("end", "", "安全结束正在运行的会话，不触发误报中断且清理残留进程"),
    ("end", "names", "会话名（会话名、tmux 名或 id 前缀）"),
    ("end", "archive", "结束的同时收进归档"),
    ("end", "json", "机器可读的输出（schema 1）"),
    ("archive", "", "把没在运行的会话收进归档：不在列表里，随时能拿回来"),
    ("archive", "names", "会话名（Claude 名、tmux 名或 id 前缀）"),
    ("archive", "end", "还在运行的会话若闲着，先结束它再归档"),
    ("archive", "force", "配合 --end：即使会话正忙碌或卡在 /compact 也先强制安全结束再归档"),
    ("archive", "json", "机器可读的输出（schema 1）"),
    ("restart", "", "在原来的 tmux 窗格里重开，继续同一个会话"),
    ("restart", "names", "会话名（Claude 名、tmux 名或 id 前缀）"),
    ("restart", "stale", "所有还没用上新供应商、在运行的会话"),
    (
        "restart",
        "stale_binary",
        "所有正在运行旧版或已删除二进制（agy / claude）的会话",
    ),
    (
        "restart",
        "include_cron",
        "配合 --stale-binary：同时纳入含内存定时任务的会话（默认跳过以防丢失定时任务）",
    ),
    ("restart", "now", "忙着的会话也立刻重开；这一轮会丢"),
    ("restart", "yes", "配合 --now：不再问"),
    ("restart", "provider_default", "应用当前渠道的模型设置并重开"),
    ("restart", "cancel", "取消尚未开始的排队重开，不结束会话"),
    ("restart", "from_queue", "执行守护进程已领取的排队重开（内部使用）"),
    ("restart", "rebuild_pane", "确认重建此窗格，会结束其中的终端集成和其他任务"),
    ("restart", "rebuild_identity", "原样回传需要重建时返回的完整身份 JSON"),
    ("restart", "json", "机器可读的输出（schema 1）"),
    ("unarchive", "", "把归档的会话拿回列表"),
    ("unarchive", "names", "会话名（Claude 名、tmux 名或 id 前缀）"),
    ("unarchive", "json", "机器可读的输出（schema 1）"),
    ("note", "", "查看或设置会话备注：它在做什么、停在哪里"),
    ("note", "name", "会话名"),
    ("note", "goal", "这个会话是做什么的"),
    ("note", "state", "停在哪里 / 在等什么"),
    ("note", "text", "随手记的备注"),
    ("note", "clear", "清空全部备注"),
    ("daemon", "", "常驻的 cc-moss 守护进程，由 launchd 看着（macOS）"),
    ("daemon run", "", "在前台运行；launchd 启动的就是它"),
    ("daemon start", "", "让 launchd 启动守护进程，需要时先把它设置好"),
    (
        "daemon stop",
        "",
        "停掉守护进程；在你再次 start 之前一直不启动，重新登录也不会",
    ),
    (
        "daemon restart",
        "",
        "由 launchd 平滑重启守护进程（不中断正在运行的 Moss 与伴随会话）",
    ),
    ("daemon status", "", "守护进程在不在运行、跑了多久、是哪个版本"),
    ("daemon status", "json", "机器可读的输出（schema 1）"),
    ("moss", "", "Moss：cc-moss 替你一直开着的那个会话，在这里打开或关掉"),
    ("moss start", "", "打开 Moss；守护进程会把它拉起来并一直看着"),
    ("moss stop", "", "关掉 Moss 并结束它；在你再次 start 之前不会启动"),
    (
        "moss restart",
        "",
        "停掉正在运行的 Moss，按当前配置的助手重新布置家目录并重启",
    ),
    (
        "moss restart",
        "handoff",
        "通过 restart-sentinel 交由守护进程排空并只重启 Moss（不中断伴随会话）",
    ),
    (
        "moss restart",
        "channel",
        "配合 --handoff：重启完成后发送回执的 Slack 频道或 DM ID",
    ),
    (
        "moss restart",
        "thread",
        "配合 --handoff：重启完成后发送回执的 Slack 父线程时间戳（thread_ts）",
    ),
    (
        "moss restart",
        "reason",
        "配合 --handoff：记录在重启哨兵中的简短原因",
    ),
    (
        "moss restart",
        "drain_secs",
        "配合 --handoff：重启前等待在途回合排空的最大秒数",
    ),
    (
        "moss restart",
        "json",
        "配合 --handoff：机器可读的输出（schema 1）",
    ),
    (
        "moss attach",
        "",
        "在这个终端里打开 Moss 自己的窗口（它的 tmux 会话），看它显示什么、回答它问的",
    ),
    ("moss status", "", "Moss 开没开、在不在运行、跑了多久、重启过几次"),
    ("moss status", "json", "机器可读的输出（schema 1）"),
    (
        "moss inspect",
        "",
        "脱敏只读诊断一个会话（状态、近期事件、脱敏后的 tmux 屏显尾行与 hook 错误）",
    ),
    ("moss inspect", "session", "会话名、slot id 或 id 前缀"),
    ("moss inspect", "json", "机器可读的输出（schema 1）"),
    (
        "moss inspect",
        "lines",
        "附带多少行 tmux 屏显尾行（默认 30，范围 1..=80）",
    ),
    (
        "moss act",
        "",
        "Moss 请守护进程替它做的事（它的沙箱碰不到你的会话）；管家模式下受控动作要你点头",
    ),
    (
        "moss act",
        "action",
        "setup-fix | sync-names | sync-name | name | forget-gone | archive | archive-idle | unarchive | note | inspect | restart-cancel | restore | forget | end | restart | adopt | send | new | purge | purge-archived | find | team-enroll | team-unenroll | team-parent | team-role | team-group | team-link | team-unlink | team-handoff",
    ),
    ("moss act", "args", "会话或目录，以及该动作所需的参数"),
    ("moss act", "agent", "供 `new` 使用：指定代理（claude 或 agy）"),
    ("moss act", "name", "供 `new` 使用：新会话名"),
    ("moss act", "lines", "供 `inspect` 使用：tmux 屏显尾行数（1..=80）"),
    (
        "moss act",
        "origin_channel",
        "供 `new`/`send`/`restore` 使用：任务完成后回传通知的来源 Slack 频道 ID",
    ),
    (
        "moss act",
        "origin_thread",
        "供 `new`/`send`/`restore` 使用：来源 Slack 线程时间戳（thread_ts）",
    ),
    (
        "moss act",
        "summary",
        "供 `new`/`send`/`restore` 使用：委托任务的简短摘要",
    ),
    ("moss act", "because", "你那条点头的消息的 id"),
    ("moss act", "wait", "等结果回来，输出成 JSON"),
    ("adopt", "", "把在 tmux 外运行的会话移进 tmux（它先退出，再在 tmux 里接着来）"),
    ("adopt", "name", "会话名（Claude 名、tmux 名或 id 前缀）"),
    ("adopt", "json", "机器可读的输出（schema 1）"),
    ("adopt", "dry_run", "只说会做什么，什么都不改"),
    ("find", "", "按会话里说过的话找会话：你打的字和回复的正文，不含工具输出。只在本机、只读"),
    ("find", "words", "要找的字（不分大小写）"),
    ("find", "limit", "最多列出几个会话"),
    ("find", "json", "机器可读的输出（schema 1）"),
    ("suggest", "", "Claude Code 在会话输入框里给的下一句建议（那行淡色字）"),
    ("suggest", "name", "会话名（Claude 名、tmux 名或 id 前缀）"),
    ("suggest", "json", "机器可读的输出（schema 1）"),
    ("moss say", "", "跟 Moss 说句话；它的回复在 `moss chat` 和面板里"),
    ("moss say", "json", "把这条消息的 id 输出成 JSON（schema 1）"),
    ("moss say", "text", "要说的话；多行会整条送到"),
    (
        "moss progress",
        "",
        "更新 Slack 原生加载状态栏（--status）、结构化进度卡（--plan/--task）或当前线程真人中途进展（--say）",
    ),
    ("moss progress", "status", "展示在 Slack 原生加载状态栏里的简短进度文字（不发聊天气泡）"),
    ("moss progress", "say", "以自然口吻发到当前 Slack 线程的阶段性发现"),
    ("moss progress", "plan", "结构化任务进度卡的总标题（可搭配多个 --task，Slack 实时折叠展示）"),
    ("moss progress", "tasks", "进度卡中的单个步骤，格式 <id>:<pending|in_progress|complete|error>:<标题>，可重复传参"),
    ("moss progress", "channel", "显式指定目标 Slack 频道或 DM ID（默认自动匹配当前回合）"),
    ("moss progress", "thread", "显式指定目标 Slack 父线程时间戳 thread_ts（默认自动匹配当前回合）"),
    ("moss progress", "json", "机器可读的输出（schema 1）"),
    (
        "moss provider-key",
        "",
        "Moss 的 apiKeyHelper：从你的 Claude Code 设置里取出 API key，只给 Claude Code 用",
    ),
    ("moss chat", "", "到目前为止和 Moss 的对话"),
    ("moss chat", "json", "机器可读的输出（schema 1）"),
    ("moss chat", "limit", "只看最近的这么多条"),
    (
        "moss profile",
        "",
        "用新文字（标准输入或 --from 指定的文件）替换 Moss 的身份、性格或对你的了解，或从快照回滚（`rollback <user|soul|identity>`）",
    ),
    ("moss profile", "name", "identity | soul | user | rollback"),
    (
        "moss profile",
        "target",
        "当 name 为 rollback 时指定回滚目标（user | soul | identity）",
    ),
    ("moss profile", "from", "从这个文件读新文字，而不是标准输入"),
    ("moss profile", "json", "机器可读的输出（schema 1，用于 rollback）"),
    (
        "moss persona",
        "",
        "查看或调节 Moss 的 4 维性格与语气旋钮（坦诚 / 幽默 / 温度 / 精炼）",
    ),
    (
        "moss persona",
        "json",
        "不带子命令时输出机器可读 JSON（schema 1）",
    ),
    (
        "moss persona show",
        "",
        "显示当前 4 维性格旋钮、激活预设与可选预设列表",
    ),
    ("moss persona show", "json", "机器可读的输出（schema 1）"),
    (
        "moss persona set",
        "",
        "按预设、单个旋钮（0-100）或 --reset 更新性格参数并立即热同步 PERSONA_DIALS.md",
    ),
    (
        "moss persona set",
        "preset",
        "先应用内置预设：infj_a | tars | oncall | enfp_a",
    ),
    ("moss persona set", "honesty", "坦诚直给程度（0-100）"),
    (
        "moss persona set",
        "humor",
        "轻松幽默程度（0-100；P0 故障或不可逆操作自动归 0）",
    ),
    (
        "moss persona set",
        "warmth",
        "共情温度与真人情绪感（0-100）",
    ),
    ("moss persona set", "brevity", "精炼度与信息密度（0-100）"),
    (
        "moss persona set",
        "reset",
        "重置回默认 INFJ-A 校准参数（80/35/75/70）",
    ),
    ("moss persona set", "json", "机器可读的输出（schema 1）"),
    (
        "moss evolve",
        "",
        "提交、自动应用或撤回 `%learn` 自进化更新（evolve-proposals/）",
    ),
    (
        "moss evolve propose",
        "",
        "提交或直接生效进化更新（常规偏好/记忆自动生效并留底，高风险改动暂停等 Owner 确认）",
    ),
    (
        "moss evolve propose",
        "target",
        "目标类型：user | soul | memory | override:<builtin> | upgrade",
    ),
    ("moss evolve propose", "summary", "本次进化更新的简短摘要"),
    ("moss evolve propose", "from", "位于 drafts/ 下的提案草稿文件路径"),
    (
        "moss evolve propose",
        "memory_note",
        "可选：Owner 选择「仅记入记忆」时写入的精炼备注",
    ),
    (
        "moss evolve propose",
        "overlay_builtin",
        "可选：配合 --target upgrade 同时生效的内置技能临时热叠加名称",
    ),
    (
        "moss evolve propose",
        "overlay_from",
        "可选：配合 --overlay-builtin 使用的临时热叠加草稿文件",
    ),
    (
        "moss evolve propose",
        "dev_session",
        "可选：配合 --target upgrade 派发目标开发会话名称或槽位 ID",
    ),
    (
        "moss evolve propose",
        "require_approval",
        "强制暂停等待 Owner 在 Slack 确认，跳过低风险自动生效",
    ),
    ("moss evolve propose", "json", "机器可读的输出（schema 1）"),
    (
        "moss evolve rollback",
        "",
        "撤回最近一次生效的 `%learn` 进化更新并从快照恢复",
    ),
    (
        "moss evolve rollback",
        "target",
        "可选过滤目标：user | soul | memory | override:<builtin>",
    ),
    ("moss evolve rollback", "json", "机器可读的输出（schema 1）"),
    ("moss evolve list", "", "列出待处理的 `%learn` 进化提案"),
    ("moss evolve list", "json", "机器可读的输出（schema 1）"),
    (
        "moss evolve approve",
        "",
        "批准并应用一条待处理的进化提案（仅限 Owner 本地终端）",
    ),
    ("moss evolve approve", "proposal_id", "提案 ID"),
    (
        "moss evolve approve",
        "mode",
        "决策模式：apply | memory | upgrade_idea | dispatch_upgrade",
    ),
    ("moss evolve approve", "json", "机器可读的输出（schema 1）"),
    (
        "moss evolve discard",
        "",
        "放弃一条待处理的进化提案（仅限 Owner 本地终端）",
    ),
    ("moss evolve discard", "proposal_id", "提案 ID"),
    ("moss evolve discard", "json", "机器可读的输出（schema 1）"),
    (
        "moss brain",
        "",
        "Moss 四大支柱大脑：角色与决策档案、分层隔离 FTS5 记忆、知识库与通讯录",
    ),
    (
        "moss brain init",
        "",
        "初始化大脑目录、索引文件与 brain.db（永不覆盖已有修改）",
    ),
    ("moss brain init", "json", "机器可读的输出（schema 1）"),
    ("moss brain status", "", "查看大脑各支柱文档数与 brain.db 索引状态"),
    ("moss brain status", "json", "机器可读的输出（schema 1）"),
    ("moss brain reindex", "", "增量扫描 Markdown 文档并刷新 brain.db FTS5 索引"),
    ("moss brain reindex", "json", "机器可读的输出（schema 1）"),
    (
        "moss brain recall",
        "",
        "按作用域隔离检索大脑记忆（owner 或 channel:<id>）",
    ),
    ("moss brain recall", "query", "要检索的关键词"),
    (
        "moss brain recall",
        "scope",
        "调用方作用域：owner（默认）或 channel:<id>",
    ),
    ("moss brain recall", "limit", "最多返回多少条结果（1..=100）"),
    ("moss brain recall", "json", "机器可读的输出（schema 1）"),
    (
        "moss brain contact",
        "",
        "管理 Moss 通讯录（无损合并并在频道内自动剥离私有备注）",
    ),
    (
        "moss brain contact upsert",
        "",
        "创建或无损更新联系人档案（不覆盖已手工整理的字段）",
    ),
    ("moss brain contact upsert", "user_id", "Slack 用户 ID（如 U0123456789）"),
    ("moss brain contact upsert", "username", "Slack 用户名（可带或不带 @）"),
    ("moss brain contact upsert", "display_name", "显示名称"),
    ("moss brain contact upsert", "role", "角色或职位"),
    ("moss brain contact upsert", "language", "常用沟通语言（如 zh、en、ja）"),
    ("moss brain contact upsert", "timezone", "时区（如 Asia/Tokyo）"),
    ("moss brain contact upsert", "mbti", "可选 MBTI 性格画像（如 INFJ-A、INTJ、ENFP-T）"),
    (
        "moss brain contact upsert",
        "mbti_confidence",
        "MBTI 置信度：low、medium、high 或 confirmed",
    ),
    ("moss brain contact upsert", "mbti_notes", "支持 MBTI 观察的简短沟通线索"),
    (
        "moss brain contact upsert",
        "tags",
        "自定义标签（可重复传入；传入时替换已有标签）",
    ),
    ("moss brain contact upsert", "clear_mbti", "清除已保存的 MBTI 字段"),
    ("moss brain contact upsert", "preferences", "沟通偏好"),
    ("moss brain contact upsert", "last_seen_at", "最近活跃时间（RFC 3339，默认当前时间）"),
    ("moss brain contact upsert", "note", "公开备注（shared 作用域可见）"),
    ("moss brain contact upsert", "private_note", "仅 Owner 可见的私有备注（频道内自动剥离）"),
    ("moss brain contact upsert", "json", "机器可读的输出（schema 1）"),
    ("moss brain contact get", "", "按指定作用域查看单个联系人档案"),
    ("moss brain contact get", "user_id", "Slack 用户 ID（如 U0123456789）"),
    ("moss brain contact get", "scope", "调用方作用域：owner（默认）或 channel:<id>"),
    ("moss brain contact get", "json", "机器可读的输出（schema 1）"),
    ("moss brain contact list", "", "按指定作用域列出联系人"),
    ("moss brain contact list", "scope", "调用方作用域：owner（默认）或 channel:<id>"),
    ("moss brain contact list", "json", "机器可读的输出（schema 1）"),
    ("moss brain kb", "", "管理 knowledge/ 下的专属知识库文档"),
    ("moss brain kb add", "", "新增或更新知识库文档并刷新 knowledge/INDEX.md"),
    ("moss brain kb add", "slug", "文档 slug（如 deploy-guide）"),
    ("moss brain kb add", "title", "文档标题"),
    ("moss brain kb add", "scope", "可见作用域：shared（默认）、owner-private 或 channel:<id>"),
    ("moss brain kb add", "tags", "逗号分隔的标签"),
    ("moss brain kb add", "source", "可选来源说明"),
    ("moss brain kb add", "body", "Markdown 正文内容"),
    ("moss brain kb add", "json", "机器可读的输出（schema 1）"),
    ("moss brain kb get", "", "按指定作用域读取知识库文档"),
    ("moss brain kb get", "slug", "文档 slug"),
    ("moss brain kb get", "scope", "调用方作用域：owner（默认）或 channel:<id>"),
    ("moss brain kb get", "json", "机器可读的输出（schema 1）"),
    ("moss brain kb list", "", "按指定作用域列出知识库文档"),
    ("moss brain kb list", "scope", "调用方作用域：owner（默认）或 channel:<id>"),
    ("moss brain kb list", "json", "机器可读的输出（schema 1）"),
    ("moss brain record", "", "结构化写入记忆、决策、日志、线程记录或频道角色并增量入索引"),
    ("moss brain record", "kind", "记录类型：memory、decision、journal、thread 或 role"),
    ("moss brain record", "topic", "主题 slug（--kind memory 必填）"),
    ("moss brain record", "scope", "记忆作用域：owner-private（默认）、shared 或 channel:<id>"),
    ("moss brain record", "title", "可选标题（用于 memory）"),
    ("moss brain record", "tags", "可选逗号分隔标签（用于 memory）"),
    ("moss brain record", "month", "月份 YYYY-MM（用于 decision，默认当前 UTC 月）"),
    ("moss brain record", "date", "日期 YYYY-MM-DD（用于 journal，默认当前 UTC 日）"),
    ("moss brain record", "channel", "Slack 频道 ID（--kind thread 或 role 必填）"),
    ("moss brain record", "thread_ts", "Slack 线程根时间戳（--kind thread 必填）"),
    ("moss brain record", "author", "可选发言人 ID 或用户名（用于 thread）"),
    ("moss brain record", "body", "要记录的正文内容"),
    ("moss brain record", "json", "机器可读的输出（schema 1）"),
    (
        "moss brain snapshot",
        "",
        "按指定作用域生成三层缓存稳定的大脑上下文快照（Tier 1/2/3）",
    ),
    (
        "moss brain snapshot",
        "scope",
        "调用方作用域：owner（默认）或 channel:<id>",
    ),
    ("moss brain snapshot", "json", "机器可读的输出（schema 1）"),
    (
        "moss brain curated",
        "",
        "写入受字符预算约束的精选记忆文件（MEMORY.md 或 USER.md）供 Tier 1 缓存",
    ),
    (
        "moss brain curated",
        "target",
        "目标文件：memory（MEMORY.md）或 user（USER.md）",
    ),
    ("moss brain curated", "body", "要写入的 Markdown 正文"),
    ("moss brain curated", "json", "机器可读的输出（schema 1）"),
    (
        "moss deliver",
        "",
        "通过智能路由将文档、报告、图表或交互式 HTML 产物交付到 Slack",
    ),
    ("moss deliver", "file", "要交付的本地产物文件路径"),
    (
        "moss deliver",
        "channel",
        "目标 Slack 频道或 DM ID（C...、G...、D...）",
    ),
    ("moss deliver", "thread", "可选 Slack 父线程时间戳（thread_ts）"),
    (
        "moss deliver",
        "teaser",
        "可选 1–3 行简明摘要，随产物一起发到线程",
    ),
    ("moss deliver", "title", "可选 Canvas 或上传文件的显示标题"),
    (
        "moss deliver",
        "preview",
        "可选配对预览图（.png/.jpg/.webp），用于 .html 产物（省略时自动截图预览）",
    ),
    (
        "moss deliver",
        "canvas",
        "使用原生 Slack Canvas（失败自动回退 .md 文件）交付 Markdown，替代默认的视觉简报 PNG",
    ),
    (
        "moss deliver",
        "as_file",
        "跳过视觉简报 PNG 与 Slack Canvas，直接以普通 Slack 文件（files.uploadV2）上传（别名 --no-canvas）",
    ),
    (
        "moss deliver",
        "wait",
        "最多等待 30 秒，直到守护进程 Slack 桥接落盘交付回执",
    ),
    ("moss deliver", "json", "机器可读的输出（schema 1）"),
    (
        "moss skill",
        "",
        "管理 Moss 持久化用户技能库（skills-user/）的提案、安全扫描、审批与快照回滚（全局工具包技能请用 `cc-moss skill`）",
    ),
    (
        "moss skill propose",
        "",
        "提交新建或更新技能提案（经 skills_guard 与 linter 检查，等待 Owner 审批）",
    ),
    ("moss skill propose", "name", "技能标识 slug（[a-z0-9][a-z0-9-]{0,62}）"),
    ("moss skill propose", "summary", "简短说明该技能的用途与变更理由"),
    ("moss skill propose", "body", "内联 SKILL.md Markdown 正文（与 --from 二选一）"),
    ("moss skill propose", "from", "从本地文件读取 SKILL.md 正文（与 --body 二选一）"),
    ("moss skill propose", "json", "机器可读的输出（schema 1）"),
    (
        "moss skill patch",
        "",
        "为 skills-user/ 中已存在的技能提交修改提案（等待 Owner 审批）",
    ),
    ("moss skill patch", "name", "要更新的已有技能 slug"),
    ("moss skill patch", "summary", "简短说明本次修改的原因"),
    ("moss skill patch", "body", "替换用的内联 SKILL.md 正文（与 --from 二选一）"),
    ("moss skill patch", "from", "从本地文件读取替换正文（与 --body 二选一）"),
    ("moss skill patch", "json", "机器可读的输出（schema 1）"),
    (
        "moss skill list",
        "",
        "列出已生效技能与待审批提案（加 --index 输出紧凑 L0 索引）",
    ),
    ("moss skill list", "index", "输出每条一行的紧凑 L0 索引（供提示词注入）"),
    ("moss skill list", "json", "机器可读的输出（schema 1）"),
    (
        "moss skill show",
        "",
        "查看已生效技能的 L1 SKILL.md 正文或 L2 references/ 参考文件",
    ),
    ("moss skill show", "name", "技能 slug"),
    ("moss skill show", "reference", "可选：要读取的 references/ 下相对路径（L2）"),
    ("moss skill show", "json", "机器可读的输出（schema 1）"),
    (
        "moss skill approve",
        "",
        "批准待审批技能提案并写入生效（仅限 Owner 本地终端，代理会话禁止自批）",
    ),
    ("moss skill approve", "proposal_id", "提案 ID（见 `moss skill list` 或 Slack 审批卡）"),
    ("moss skill approve", "json", "机器可读的输出（schema 1）"),
    (
        "moss skill reject",
        "",
        "拒绝待审批技能提案，不改动已生效技能（仅限 Owner 本地终端）",
    ),
    ("moss skill reject", "proposal_id", "要拒绝的提案 ID"),
    ("moss skill reject", "json", "机器可读的输出（schema 1）"),
    (
        "moss skill rollback",
        "",
        "从 .snapshots/ 恢复指定技能的最新历史快照（仅限 Owner 本地终端）",
    ),
    ("moss skill rollback", "name", "要回滚的技能 slug"),
    ("moss skill rollback", "json", "机器可读的输出（schema 1）"),
    (
        "moss skill override",
        "",
        "管理内置技能的 L1 热叠加覆写（skill-overrides/<builtin>.md，仅限 Owner 本地终端）",
    ),
    (
        "moss skill override",
        "target",
        "内置技能名称，或传 reset 后接内置技能名称以恢复默认",
    ),
    (
        "moss skill override",
        "reset_target",
        "当 target 为 reset 时指定要恢复默认的内置技能名称",
    ),
    (
        "moss skill override",
        "from",
        "覆写 Markdown 草稿文件路径（非 reset 模式必填）",
    ),
    ("moss skill override", "json", "机器可读的输出（schema 1）"),
    (
        "moss cron",
        "",
        "管理隔离定时任务（cron/jobs.json），支持 0-Token 探针与隔离代理回合",
    ),
    ("moss cron list", "", "列出 cron/jobs.json 中已配置的定时任务"),
    ("moss cron list", "json", "机器可读的输出（schema 1）"),
    (
        "moss cron add",
        "",
        "新增一条隔离定时任务（--prompt 跑代理回合，--no-agent 跑 0-Token 命令探针）",
    ),
    ("moss cron add", "name", "任务名称"),
    ("moss cron add", "schedule", "标准 5 字段 Cron 表达式（分 时 日 月 周）"),
    ("moss cron add", "after", "相对延迟一次性触发时间（如 15m、2h、1h30m）"),
    (
        "moss cron add",
        "at",
        "绝对一次性触发时间（RFC 3339、`YYYY-MM-DD HH:MM` 或本地 `HH:MM`）",
    ),
    ("moss cron add", "prompt", "隔离代理回合提示词（与 --no-agent 二选一）"),
    (
        "moss cron add",
        "no_agent",
        "直接执行的 0-Token 命令参数列表（无 shell，仅限 Owner 本地终端）",
    ),
    (
        "moss cron add",
        "channel",
        "可选目标 Slack 频道 ID（C.../G.../D...）；默认回落到 home_channel_id",
    ),
    (
        "moss cron add",
        "target_session",
        "可选目标会话（`moss` 或已入编槽位 ID），通过单会话收件箱投递提示词",
    ),
    (
        "moss cron add",
        "silent_if_empty",
        "当 --no-agent 命令输出为空时静默跳过推送",
    ),
    (
        "moss cron add",
        "execution",
        "执行策略（isolated、two-stage、rolling-worker、session）",
    ),
    (
        "moss cron add",
        "isolated",
        "快捷开关，等价于 --execution isolated",
    ),
    (
        "moss cron add",
        "preflight",
        "0-Token 一阶段前置检查命令参数（未指定 --execution 时自动启用 two-stage）",
    ),
    ("moss cron add", "model", "无头 / 滚动 worker 回合的显式模型覆写"),
    ("moss cron add", "effort", "推理强度覆写（low、medium、high）"),
    ("moss cron add", "max_turns", "隔离回合轮数上限（1..=32）"),
    ("moss cron add", "timeout", "执行墙钟超时秒数（10..=600）"),
    (
        "moss cron add",
        "delivery",
        "非静默结果投递去向（slack、brain、escalate-moss）",
    ),
    (
        "moss cron add",
        "failure_delivery",
        "执行失败告警路由（local、owner-dm、channel）",
    ),
    (
        "moss cron add",
        "active_hours",
        "本地活跃时间窗（HH:MM-HH:MM），窗外跳过触发",
    ),
    ("moss cron add", "catch_up", "休眠漏触发补偿策略（skip、run-once）"),
    ("moss cron add", "workdir", "无头 CLI 或前置检查命令的工作目录"),
    ("moss cron add", "json", "机器可读的输出（schema 1）"),
    (
        "moss cron propose",
        "",
        "发起代理定时任务提案（Host 一次性 5m..24h 自动放行；周期或 Steward 模式发 Slack 一键审批卡）",
    ),
    ("moss cron propose", "name", "任务名称"),
    (
        "moss cron propose",
        "schedule",
        "标准 5 字段 Cron 表达式（分 时 日 月 周）",
    ),
    ("moss cron propose", "after", "相对延迟一次性触发时间（5m..24h，如 15m、2h）"),
    (
        "moss cron propose",
        "at",
        "绝对一次性触发时间（RFC 3339、`YYYY-MM-DD HH:MM` 或本地 `HH:MM`）",
    ),
    (
        "moss cron propose",
        "target_channel",
        "可选目标 Slack 频道 ID（C.../G.../D...）",
    ),
    (
        "moss cron propose",
        "target_session",
        "可选目标会话（`moss` 或直属下级槽位 ID）",
    ),
    (
        "moss cron propose",
        "prompt",
        "隔离代理提示词（严禁提案 NoAgent shell 命令）",
    ),
    (
        "moss cron propose",
        "execution",
        "执行策略（isolated、rolling-worker、session）",
    ),
    (
        "moss cron propose",
        "isolated",
        "快捷开关，等价于 --execution isolated",
    ),
    ("moss cron propose", "model", "无头 / 滚动 worker 回合的显式模型覆写"),
    ("moss cron propose", "effort", "推理强度覆写（low、medium、high）"),
    ("moss cron propose", "max_turns", "隔离回合轮数上限（1..=32）"),
    ("moss cron propose", "timeout", "执行墙钟超时秒数（10..=600）"),
    (
        "moss cron propose",
        "delivery",
        "非静默结果投递去向（slack、brain、escalate-moss）",
    ),
    (
        "moss cron propose",
        "failure_delivery",
        "执行失败告警路由（local、owner-dm、channel）",
    ),
    (
        "moss cron propose",
        "active_hours",
        "本地活跃时间窗（HH:MM-HH:MM），窗外跳过触发",
    ),
    ("moss cron propose", "catch_up", "休眠漏触发补偿策略（skip、run-once）"),
    ("moss cron propose", "json", "机器可读的输出（schema 1）"),
    ("moss cron remove", "", "按 ID 删除定时任务（仅限 Owner 本地终端）"),
    ("moss cron remove", "id", "定时任务 ID（见 `cc-moss moss cron list`）"),
    ("moss cron remove", "json", "机器可读的输出（schema 1）"),
    ("moss cron enable", "", "按 ID 启用定时任务（仅限 Owner 本地终端）"),
    ("moss cron enable", "id", "定时任务 ID（见 `cc-moss moss cron list`）"),
    ("moss cron enable", "json", "机器可读的输出（schema 1）"),
    ("moss cron disable", "", "按 ID 停用定时任务（仅限 Owner 本地终端）"),
    ("moss cron disable", "id", "定时任务 ID（见 `cc-moss moss cron list`）"),
    ("moss cron disable", "json", "机器可读的输出（schema 1）"),
    ("moss cron run", "", "立即手动执行一次指定定时任务用于验证"),
    ("moss cron run", "id", "定时任务 ID（见 `cc-moss moss cron list`）"),
    ("moss cron run", "json", "机器可读的输出（schema 1）"),
    (
        "moss patrol",
        "",
        "查看 0-Token 后台巡检引擎配置、待发通知与活跃委托任务状态",
    ),
    (
        "moss patrol status",
        "",
        "输出巡检阈值、专属汇报频道、安静时段、待发通知与委托/定时任务计数",
    ),
    ("moss patrol status", "json", "机器可读的输出（schema 1）"),
    (
        "moss grant",
        "",
        "查看与吊销会话级临时能力授权（仅限 Owner 本地终端）",
    ),
    ("moss grant list", "", "列出当前生效的会话临时能力授权（仅限 Owner 本地终端）"),
    ("moss grant list", "slot", "可选：只看指定会话 slot ID 的授权"),
    ("moss grant list", "json", "机器可读的输出（schema 1）"),
    (
        "moss grant revoke",
        "",
        "吊销指定会话的单条授权（--grant-id）或全部授权（--all）（仅限 Owner 本地终端）",
    ),
    ("moss grant revoke", "slot", "要吊销授权的会话 slot ID"),
    ("moss grant revoke", "grant_id", "要吊销的单条授权 ID（与 --all 二选一）"),
    ("moss grant revoke", "all", "吊销该会话的全部生效授权（与 --grant-id 二选一）"),
    ("moss grant revoke", "json", "机器可读的输出（schema 1）"),
    (
        "moss todo",
        "",
        "管理数字员工四列任务看板（backlog / doing / review / done）",
    ),
    ("moss todo list", "", "列出任务看板中的任务，可按列筛选"),
    ("moss todo list", "column", "按列筛选：backlog | doing | review | done"),
    ("moss todo list", "json", "机器可读的输出（schema 1）"),
    ("moss todo add", "", "向任务看板新增一条任务"),
    ("moss todo add", "title", "简明任务标题（最多 240 字）"),
    ("moss todo add", "desc", "可选任务详细说明"),
    ("moss todo add", "prio", "优先级：P0 | P1（默认）| P2"),
    ("moss todo add", "column", "初始所在列：backlog（默认）| doing | review | done"),
    ("moss todo add", "source", "任务来源标签（如 Owner DM、0-Token Patrol）"),
    ("moss todo add", "tag", "任务标签（可多次传入或用逗号分隔）"),
    ("moss todo add", "step", "任务检查项步骤（可多次传入）"),
    ("moss todo add", "json", "机器可读的输出（schema 1）"),
    ("moss todo move", "", "将任务移动到指定列（或调整同列排序）"),
    ("moss todo move", "id", "任务 ID（如 TD-001）"),
    ("moss todo move", "column", "目标列：backlog | doing | review | done"),
    ("moss todo move", "order", "可选：目标列中的 0 起始排序位置"),
    ("moss todo move", "json", "机器可读的输出（schema 1）"),
    ("moss todo edit", "", "编辑任务字段、关联代理/会话槽位或产物，或切换步骤完成状态"),
    ("moss todo edit", "id", "任务 ID（如 TD-001）"),
    ("moss todo edit", "title", "更新任务标题"),
    ("moss todo edit", "desc", "更新任务描述"),
    ("moss todo edit", "prio", "修改优先级：P0 | P1 | P2"),
    ("moss todo edit", "agent", "关联或清空代理引擎（agy、claude 或 none）"),
    ("moss todo edit", "slot", "关联或清空活跃会话槽位（槽位名或 none）"),
    ("moss todo edit", "artifact", "追加安全的 outbox/ 相对产物路径（可多次传入）"),
    ("moss todo edit", "toggle_step", "切换指定 0 起始索引步骤的完成状态"),
    ("moss todo edit", "json", "机器可读的输出（schema 1）"),
    ("moss todo done", "", "将任务标记为已完成（移入 done 列并记录完成时间）"),
    ("moss todo done", "id", "任务 ID（如 TD-001）"),
    ("moss todo done", "json", "机器可读的输出（schema 1）"),
    ("moss todo rm", "", "按 ID 永久删除一条任务"),
    ("moss todo rm", "id", "任务 ID（如 TD-001）"),
    ("moss todo rm", "json", "机器可读的输出（schema 1）"),
    ("ask", "", "会话在等你回答的问题：在这里看、在这里答"),
    ("ask list", "", "列出会话正在等你回答的问题"),
    ("ask list", "json", "机器可读的输出（schema 1）"),
    (
        "ask answer",
        "",
        "回答一道题；会话照常往下走，就像你在它的终端里答的一样",
    ),
    ("ask answer", "id", "`cc-moss ask list` 里题目的 id（写开头几位就行；权限请求至少 12 位）"),
    ("ask answer", "choice", "要选的选项；多选或多题就写多次，按题目顺序，或写成 题号:选项"),
    ("ask answer", "text", "不选选项，自己写答案；有好几题时写成 题号:答案，每题写一次"),
    ("ask answer", "allow", "同意，让它用这个工具"),
    ("ask answer", "deny", "不同意"),
    ("ask answer", "message", "配合 --deny：改为告诉 Claude 的话"),
    (
        "ask answer",
        "json",
        "用一行 JSON 说结果（schema 1）：answered、too-late 或 not-waiting",
    ),
    ("ask answer", "by", "谁在答（给 App、守护进程和 Slack 用）"),
    (
        "ask take",
        "",
        "告诉会话你在，可以替它接问题，它就会等你一会儿（每次管 90 秒）",
    ),
    ("ask take", "name", "你的名字：只能用 a-z、0-9、- 和 _"),
    (
        "slack",
        "",
        "通过 Socket Mode 将 cc-moss 接入 Slack 并管理凭据",
    ),
    (
        "slack status",
        "",
        "查看 Slack 连接状态、工作区、Owner 与钥匙串状态",
    ),
    ("slack status", "json", "机器可读的输出（schema 1）"),
    (
        "slack manifest",
        "",
        "输出预填好的 Slack App Manifest JSON，供粘贴到 api.slack.com/apps",
    ),
    (
        "slack connect",
        "",
        "校验并将 Slack Bot 与 App Token 写入钥匙串（仅从标准输入读取 JSON）",
    ),
    (
        "slack connect",
        "stdin_json",
        "从标准输入读取 {\"bot_token\",\"app_token\",\"owner_user_id\"} JSON",
    ),
    (
        "slack disconnect",
        "",
        "从钥匙串移除 Slack 凭据并关闭 Slack 桥接",
    ),
    (
        "slack test",
        "",
        "用已保存凭据验证 auth.test、apps.connections.open 与 Owner users.info",
    ),
    ("slack test", "json", "机器可读的输出（schema 1）"),
    (
        "slack history",
        "",
        "按需拉取受控的 Slack 群组或线程历史（Plane B 强制锁定在本频道，默认按不可信数据包装）",
    ),
    (
        "slack history",
        "channel",
        "Slack 群组 ID（C.../G...）；Plane B worker 默认并硬锁定在自身绑定频道",
    ),
    (
        "slack history",
        "thread",
        "可选线程根时间戳（thread_ts），用于查看单条线程内回复",
    ),
    (
        "slack history",
        "since",
        "回溯时间窗口（如 2h、24h、7d；默认 24h，最长 30d）",
    ),
    (
        "slack history",
        "before",
        "向上翻页截止时间戳（仅返回严格早于该 ts 的消息）",
    ),
    ("slack history", "limit", "最多返回条数（1..=30，默认 20）"),
    (
        "slack history",
        "query",
        "可选大小写不敏感关键词过滤（最多扫描 3 页 / 150 条原始消息）",
    ),
    (
        "slack history",
        "json",
        "机器可读的 JSON 输出（含 untrusted、has_more、next_before_ts）",
    ),
    (
        "slack directory",
        "",
        "列出本机缓存的 Slack 工作区成员、频道与头像路径",
    ),
    (
        "slack directory",
        "refresh",
        "从 Slack 实时拉取最新的成员、频道与头像缓存（离线时自动回退到本地缓存）",
    ),
    ("slack directory", "json", "机器可读的输出（schema 1）"),
    (
        "whoami",
        "",
        "识别当前进程所属的 cc-moss 托管会话（只读，不修改注册表）",
    ),
    ("whoami", "json", "机器可读的输出（schema 1）"),
    (
        "team",
        "",
        "管理主人模式下的组织架构树、会话隶属与平级协作连线（moss-team）",
    ),
    (
        "team tree",
        "",
        "展示组织架构树（Owner -> moss-kube -> 已入编会话、游离池与 Slack 摘要）",
    ),
    ("team tree", "json", "以 TeamTopologyResponse JSON 格式输出完整拓扑"),
    (
        "team whoami",
        "",
        "查看当前会话的组织身份、直属上级、平级协作者、下级会话与已授权 Slack 群组",
    ),
    ("team whoami", "json", "机器可读的 JSON 输出"),
    ("team enroll", "", "将指定会话收编到 moss-team 组织架构"),
    ("team enroll", "session", "会话名、tmux 名、slot_id 或 session_id"),
    ("team enroll", "parent", "直属上级会话或 `moss`（默认：moss）"),
    ("team enroll", "role", "组织角色标签（如 leader、worker、watchdog、reviewer）"),
    ("team enroll", "group", "所属分组/项目标签（默认目录名）"),
    ("team enroll", "notify", "若会话运行且空闲，发送一条简短的非打扰入编提醒"),
    ("team unenroll", "", "将会话移出组织编队（归入游离待收编池）"),
    ("team unenroll", "session", "会话名、tmux 名、slot_id 或 session_id"),
    ("team parent", "", "调整已入编会话的直属上级（其他会话或 `moss`）"),
    ("team parent", "session", "会话名、tmux 名、slot_id 或 session_id"),
    ("team parent", "parent", "新的直属上级会话或 `moss`"),
    ("team role", "", "设置或更新已入编会话的角色标签"),
    ("team role", "session", "会话名、tmux 名、slot_id 或 session_id"),
    ("team role", "role", "新的角色标签（空字符串可清空）"),
    ("team group", "", "设置或更新已入编会话的项目小组标签"),
    ("team group", "session", "会话名、tmux 名、slot_id 或 session_id"),
    ("team group", "group", "新的项目小组标签（空字符串可清空）"),
    ("team transfer", "", "转交一个或多个下级给其他上级（跨分支时合并为一条申请提交上级/主脑触发 Owner 审批）"),
    ("team transfer", "sessions", "一个或多个待转交的会话（名称、tmux 名、slot_id 或 session_id）"),
    ("team transfer", "to", "目标上级会话或 `moss`"),
    ("team transfer", "reason", "可选的转交原因说明"),
    ("team sync", "", "立即向运行且空闲的会话推送同步最新组织任命书"),
    ("team sync", "session", "会话名、tmux 名、slot_id 或 session_id"),
    ("team sync", "force", "即使版本已对齐也强制重推一次同步"),
    ("team link", "", "在两个会话之间建立对称平级协作连线"),
    ("team link", "session_a", "第一个会话（名称、slot_id 或 session_id）"),
    ("team link", "session_b", "第二个会话（名称、slot_id 或 session_id）"),
    ("team link", "note", "可选的简短协作备注"),
    ("team unlink", "", "移除两个会话之间的平级协作连线"),
    ("team unlink", "session_a", "第一个会话（名称、slot_id 或 session_id）"),
    ("team unlink", "session_b", "第二个会话（名称、slot_id 或 session_id）"),
    ("team handoff", "", "原子交接替换已有会话：自动继承工作目录、组织隶属、角色分组、活跃平级协作者与全部直属下级"),
    ("team handoff", "old", "待交接替换的旧会话（名称、tmux 名、slot_id 或 session_id）"),
    ("team handoff", "new_name", "新替换会话的名称"),
    ("team handoff", "agent", "目标代理：claude 或 agy（默认沿用旧会话代理）"),
    ("team handoff", "dir", "工作目录（默认沿用旧会话目录）"),
    ("team handoff", "prompt", "新会话就绪后投递的交接提示词文本（与 --prompt-file 互斥）"),
    ("team handoff", "prompt_file", "从 UTF-8 文件读取交接提示词（上限 64 KiB，与 --prompt 互斥）"),
    ("team handoff", "parent", "覆盖直属上级（默认继承旧会话的活跃已入编上级）"),
    ("team handoff", "role", "覆盖组织角色标签（默认继承旧会话角色）"),
    ("team handoff", "group", "覆盖所属分组/项目标签（默认继承旧会话分组）"),
    ("team handoff", "no_copy_peers", "不继承旧会话的活跃已入编平级协作连线"),
    ("team handoff", "no_transfer_subordinates", "不自动把旧会话的活跃直属下级转交给新会话"),
    ("team handoff", "archive_old", "新会话就绪且下级转交完成后，若旧会话空闲则安全结束并归档"),
    ("team handoff", "force_archive_old", "新会话就绪且下级转交完成后，强制安全结束（含忙碌/compact 卡死会话）并归档旧会话"),
    ("team handoff", "ready_timeout", "等待新会话就绪的最长时长（默认 45s）"),
    ("team handoff", "safe", "新会话关闭 bypass 权限模式"),
    ("team handoff", "bypass", "新会话显式开启 bypass 权限模式（注入 --dangerously-skip-permissions）"),
    ("team handoff", "request", "跨分支申请交接：向 moss-kube 提交带污点申请，由 Owner 在 Slack 一键 Step-Up 审批执行"),
    ("team handoff", "reason", "配合 --request 使用的简短交接原因说明"),
    ("team handoff", "json", "机器可读的交接回执 JSON（schema 1）"),
    (
        "skill",
        "",
        "管理内置全局代理技能（`cc-moss-toolkit`、`cc-moss-watchdog`、`cc-moss-device`，~/.claude 与 ~/.gemini）；Moss 自演化技能库请用 `cc-moss moss skill`",
    ),
    (
        "skill setup",
        "",
        "安装或更新内置全局技能（`cc-moss-toolkit`、`cc-moss-watchdog`、`cc-moss-device`，自动保留用户自定义的 foreign 文件）",
    ),
    (
        "skill setup",
        "agent",
        "要配置哪个代理的技能目录：all（默认）、claude 或 agy",
    ),
    ("skill setup", "dry_run", "只看会改什么，不写入任何文件"),
    (
        "skill setup",
        "yes",
        "不问直接应用（配合 --json 且未传 --dry-run 时必填）",
    ),
    (
        "skill setup",
        "json",
        "机器可读的输出（schema 1）；需配合 --yes 或 --dry-run",
    ),
    (
        "agy",
        "",
        "Antigravity（agy）各账号额度、状态栏额度探针，以及把会话切到新登录的账号",
    ),
    ("agy quota", "", "各 agy 账号还剩多少额度（邮箱打码），以及当前登录的是哪个"),
    ("agy quota", "json", "机器可读的输出（与控制台账号接口同一形状）"),
    ("agy quota", "refresh", "先在后台短暂启动一次 agy 读取最新额度"),
    ("agy statusline", "", "在 agy 的设置里安装、移除或检查状态栏额度探针"),
    (
        "agy statusline install",
        "",
        "把探针装进 agy 的 settings.json，原来的状态栏照常显示",
    ),
    ("agy statusline install", "json", "机器可读的输出（schema 1）"),
    ("agy statusline uninstall", "", "移除探针并恢复原来的状态栏"),
    ("agy statusline uninstall", "json", "机器可读的输出（schema 1）"),
    ("agy statusline status", "", "探针有没有装好"),
    ("agy statusline status", "json", "机器可读的输出（schema 1）"),
    (
        "agy migrate",
        "",
        "把还在旧 agy 账号上的会话切到当前登录的账号（只动空闲的，逐个进行）",
    ),
    ("agy migrate", "yes", "直接执行；不加只显示计划"),
    ("agy migrate", "only", "只处理这些会话（名字或 id 前缀，可重复或用逗号分隔）"),
    (
        "agy migrate",
        "include_cron",
        "含内存定时任务的会话也重启（重启后会请它按原样重建定时任务）",
    ),
    ("agy migrate", "json", "机器可读的输出（schema 1）"),
    ("agy statusline-tap", "", "agy 的状态栏命令：记录额度，再运行原来的状态栏"),
    ("agy statusline-tap", "probe", "供 `quota --refresh` 使用的一次性后台读取"),
    ("agy autopilot", "", "一轮额度感知、提醒、模型切换与排队迁移（守护进程调用）"),
    ("agy autopilot", "json", "机器可读的输出（schema 1）"),
    ("model", "", "通过 agy 自己的模型选择框切换会话模型"),
    (
        "model set",
        "",
        "把空闲的 agy 会话切到另一个模型（如 \"Claude Opus 5.5\"）",
    ),
    ("model set", "session", "会话名、tmux 名或 id 前缀"),
    ("model set", "model", "模型名，与 agy 选择框里显示的一致"),
    ("model set", "json", "机器可读的输出（schema 1）"),
    (
        "runtime",
        "",
        "检查并安全升级受托管代理运行时（claude、agy、tmux）及环境健康状态",
    ),
    (
        "runtime check",
        "",
        "检查运行时版本、会话漂移、磁盘空间与环境卫生状态",
    ),
    (
        "runtime check",
        "refresh",
        "同时查询上游仓库/Homebrew 获取最新可用版本",
    ),
    ("runtime check", "json", "机器可读的输出（schema 1）"),
    (
        "runtime upgrade",
        "",
        "安全升级 claude/agy、校验 codesign 并按需滚动重启空闲会话（自动跳过含内存 cron 会话）",
    ),
    (
        "runtime upgrade",
        "target",
        "要升级的目标运行时：all（默认）、claude 或 agy",
    ),
    (
        "runtime upgrade",
        "restart_idle",
        "验证升级通过后自动重启空闲旧版会话（跳过含内存 cron 会话）",
    ),
    ("runtime upgrade", "dry_run", "仅预演升级计划，不实际执行"),
    (
        "runtime upgrade",
        "yes",
        "不询问直接执行（配合 --json 且未指定 --dry-run 时必填）",
    ),
    ("runtime upgrade", "json", "机器可读的输出（schema 1）"),
    (
        "skill status",
        "",
        "查看各代理目标的 `cc-moss-toolkit` 技能五态（current|outdated|missing|foreign|unsupported）",
    ),
    (
        "skill status",
        "agent",
        "要检查哪个代理的目标：all（默认）、claude 或 agy",
    ),
    ("skill status", "json", "机器可读的输出（schema 1）"),
    (
        "skill show",
        "",
        "输出二进制内嵌的零漂移完整内置技能手册（默认 `toolkit`，可传 `watchdog` 或 `device`）",
    ),
    (
        "skill show",
        "name",
        "内置技能名或别名：`toolkit` / `cc-moss-toolkit`（默认）、`watchdog` / `cc-moss-watchdog` 或 `device` / `cc-moss-device`",
    ),
    ("skill show", "json", "机器可读的输出（schema 1）"),
    (
        "skill remove",
        "",
        "移除受托管的内置技能文件（绝不删除用户自定义的 foreign 文件）",
    ),
    (
        "skill remove",
        "agent",
        "要清理哪个代理的技能目录：all（默认）、claude 或 agy",
    ),
    ("skill remove", "dry_run", "只看会删什么，不删除任何文件"),
    (
        "skill remove",
        "yes",
        "不问直接移除（配合 --json 且未传 --dry-run 时必填）",
    ),
    (
        "skill remove",
        "json",
        "机器可读的输出（schema 1）；需配合 --yes 或 --dry-run",
    ),
    (
        "host",
        "",
        "24/7 常驻主人模式 Mac 的就绪度体检与电源建议（只读，不执行 sudo）",
    ),
    (
        "host check",
        "",
        "只读检查常驻主机就绪度（电源、防休眠、LaunchAgent、FileVault、TCC 与代理）",
    ),
    ("host check", "json", "机器可读的输出（schema 1）"),
    (
        "host tune",
        "",
        "输出推荐的 `sudo pmset` 电源配置命令与各参数说明（绝不自动执行 sudo）",
    ),
    (
        "host tune",
        "print",
        "仅打印推荐命令与各参数说明，不修改系统设置",
    ),
    (
        "moss web",
        "",
        "打开或运行小莫的本机 Web 控制台（仅监听 127.0.0.1）",
    ),
    (
        "moss web",
        "print_url",
        "仅打印带本机令牌的控制台地址，不打开浏览器",
    ),
    (
        "moss web",
        "no_open",
        "不自动打开浏览器，改为输出控制台地址",
    ),
    (
        "moss web",
        "rotate_token",
        "轮换本机访问令牌（web-token）后再打开或输出地址",
    ),
    (
        "moss web",
        "port",
        "覆盖本机监听端口（1024..=65535，配合 --serve 可填 0 分配临时端口）",
    ),
    (
        "moss web",
        "serve",
        "在前台运行内嵌 Web 控制台 HTTP/SSE 服务，直到收到退出信号",
    ),
    (
        "moss feedback",
        "",
        "查看主人私聊回复反馈汇总（只读；频道工作进程与只读子任务禁用）",
    ),
    (
        "moss feedback summary",
        "",
        "汇总近期主人私聊的点赞/点踩统计、原因标签与回复字数均值",
    ),
    (
        "moss feedback summary",
        "since",
        "回看天数（支持 `7` 或 `7d`，默认 `7`）",
    ),
    (
        "moss feedback summary",
        "json",
        "机器可读的输出（schema 1）",
    ),
    (
        "moss react",
        "",
        "向指定 Slack 消息时间戳添加或撤回表情回应",
    ),
    (
        "moss react",
        "channel",
        "目标 Slack 频道或私聊 ID（`C...`、`G...`、`D...`）",
    ),
    (
        "moss react",
        "ts",
        "目标 Slack 消息时间戳（`<digits>.<digits>`）",
    ),
    (
        "moss react",
        "emoji",
        "Slack 表情短名（如 `white_check_mark`、`eyes`、`thumbsup`）",
    ),
    (
        "moss react",
        "remove",
        "撤回该表情回应（默认是添加）",
    ),
    (
        "moss react",
        "json",
        "机器可读的输出（schema 1）",
    ),
    (
        "moss dream",
        "",
        "查看、配置或手动触发 Moss Dream 夜间空闲整理与自进化任务",
    ),
    (
        "moss dream status",
        "",
        "查看 Moss Dream 配置、累计状态、当前运行资格与最近一次报告",
    ),
    ("moss dream status", "json", "机器可读的输出（schema 1）"),
    (
        "moss dream run",
        "",
        "立即运行一次 Moss Dream 整理周期（阶段一确定性整理 + 可选隔离反思）",
    ),
    (
        "moss dream run",
        "force",
        "忽略忙碌或调度门禁，立即强制运行",
    ),
    (
        "moss dream run",
        "dry_run",
        "仅演练扫描与汇总，不改动任何文件、联系人或状态",
    ),
    (
        "moss dream run",
        "no_llm",
        "仅运行阶段一确定性整理，不启动隔离 LLM 反思子进程",
    ),
    (
        "moss dream run",
        "module",
        "仅运行单个模块：memory | voice | colleagues | ops",
    ),
    (
        "moss dream run",
        "no_digest",
        "本次不向 Slack Owner DM 投递晨报摘要",
    ),
    ("moss dream run", "json", "机器可读的输出（schema 1）"),
    (
        "moss dream history",
        "",
        "列出最近的 Moss Dream 运行历史（最新在前）",
    ),
    ("moss dream history", "limit", "最多列出最近多少条记录（默认 10）"),
    ("moss dream history", "json", "机器可读的输出（schema 1）"),
    (
        "moss dream config",
        "",
        "修改并保存 `[moss.dream]` 定时窗口、空闲阈值、晨报与各模块开关",
    ),
    ("moss dream config", "enable", "开启定时 Moss Dream 整理"),
    ("moss dream config", "disable", "关闭定时 Moss Dream 整理"),
    (
        "moss dream config",
        "window",
        "本地允许运行的小时窗口（如 `2-6` 或 `23-5`）",
    ),
    (
        "moss dream config",
        "min_idle",
        "距上次人工交互的最少空闲分钟数（5..=720）",
    ),
    (
        "moss dream config",
        "min_interval",
        "两次定时 Dream 之间的最短间隔小时数（1..=168）",
    ),
    (
        "moss dream config",
        "digest",
        "开关晨报推送到 Slack Owner DM（`on` 或 `off`）",
    ),
    (
        "moss dream config",
        "module_memory",
        "开关记忆与空间整理模块（`on` 或 `off`）",
    ),
    (
        "moss dream config",
        "module_voice",
        "开关 Slack 表达复盘模块（`on` 或 `off`）",
    ),
    (
        "moss dream config",
        "module_colleagues",
        "开关同事画像演进模块（`on` 或 `off`）",
    ),
    (
        "moss dream config",
        "module_ops",
        "开关机队与运维复盘模块（`on` 或 `off`）",
    ),
    ("moss dream config", "json", "机器可读的输出（schema 1）"),
    (
        "debug",
        "",
        "按需调试模式与结构化飞行记录器诊断（开关、实时追踪、报告、脱敏诊断包与多机汇总）",
    ),
    (
        "debug on",
        "",
        "开启调试模式（支持有效期 TTL 与模块过滤）",
    ),
    (
        "debug on",
        "ttl",
        "自动过期时长（如 1h、24h、7d，或 never/off/0 表示永不过期）",
    ),
    (
        "debug on",
        "modules",
        "逗号分隔的组件白名单（如 slack,courier,org）；省略则记录全部组件",
    ),
    (
        "debug on",
        "include_snippets",
        "允许在事件中保留脱敏且截断（≤240 字符）的文本片段字段",
    ),
    ("debug on", "json", "机器可读的输出（schema 1）"),
    (
        "debug off",
        "",
        "关闭调试模式（常驻 warn/error 异常捕获仍保持开启）",
    ),
    ("debug off", "json", "机器可读的输出（schema 1）"),
    (
        "debug status",
        "",
        "查看调试模式状态、剩余有效期、日志占用与近 24 小时异常统计",
    ),
    ("debug status", "json", "机器可读的输出（schema 1）"),
    ("debug tail", "", "查看或实时追踪飞行记录器事件"),
    (
        "debug tail",
        "component",
        "按组件过滤（如 slack、courier、org、guard、web）",
    ),
    (
        "debug tail",
        "level",
        "最低日志级别：debug、info、warn 或 error",
    ),
    ("debug tail", "trace", "按 ULID 链路追踪 ID 过滤"),
    ("debug tail", "slot", "按会话槽位 ID 过滤"),
    ("debug tail", "lines", "初始最多显示多少条最近事件（默认 50）"),
    ("debug tail", "follow", "持续监听并实时输出新写入的事件"),
    ("debug tail", "json", "每行输出一条 JSON 对象（JSONL）"),
    (
        "debug emit",
        "",
        "向飞行记录器写入一条结构化事件（供 macOS App、钩子和脚本使用）",
    ),
    ("debug emit", "component", "组件名称（如 app、slack、courier、hook）"),
    ("debug emit", "level", "日志级别：debug、info、warn 或 error"),
    ("debug emit", "event", "简短的 snake_case 事件名"),
    ("debug emit", "trace", "可选链路追踪 ID"),
    ("debug emit", "slot", "可选会话槽位 ID"),
    (
        "debug emit",
        "decision",
        "可选决策结果（如 allow、skip、defer、deny、route、deliver）",
    ),
    ("debug emit", "reason", "可选原因说明（写入时自动脱敏）"),
    ("debug emit", "duration_ms", "可选耗时（毫秒）"),
    ("debug emit", "data", "可选结构化 JSON 附加字段（写入时自动脱敏）"),
    ("debug emit", "json", "机器可读的输出（schema 1）"),
    ("debug report", "", "按时间窗汇总生成 Markdown/JSON 诊断报告"),
    ("debug report", "since", "回溯时间窗（如 1h、24h、7d；默认 24h）"),
    ("debug report", "save", "同时把 Markdown 报告保存到日志目录的 `reports/` 下"),
    ("debug report", "json", "机器可读的输出（schema 1）"),
    (
        "debug bundle",
        "",
        "打包脱敏后的诊断报告、状态快照、日志尾部与可选 macOS oslog（权限 0600）",
    ),
    ("debug bundle", "since", "包含飞行记录事件的回溯时间窗（默认 24h）"),
    ("debug bundle", "out", "输出归档路径（默认写入 `<log_dir>/bundles/`）"),
    (
        "debug bundle",
        "oslog",
        "可选 macOS `log show` 导出文本路径，经逐行脱敏后打包为 `macos-oslog.txt`（上限 2 MiB）",
    ),
    ("debug bundle", "json", "机器可读的输出（schema 1）"),
    (
        "debug collect",
        "",
        "并行通过 SSH 汇总多台主机的诊断报告（可选同步拉取诊断包）",
    ),
    ("debug collect", "hosts", "逗号分隔的 SSH 主机别名或 `user@host` 列表"),
    ("debug collect", "since", "回溯时间窗（如 1h、24h、7d；默认 24h）"),
    ("debug collect", "bundles", "同时在远端生成并通过 scp 拉取各主机诊断包"),
    ("debug collect", "out", "拉取的诊断包本地存放目录"),
    ("debug collect", "json", "机器可读的 JSON 数组输出"),
    ("debug clean", "", "清理过期的飞行记录日志（可选同时清理诊断包与报告）"),
    ("debug clean", "keep_days", "保留最近 N 天的日志（0 表示全部清理）"),
    ("debug clean", "include_bundles", "同时清理 `bundles/` 与 `reports/` 下的文件"),
    ("debug clean", "json", "机器可读的输出（schema 1）"),
    (
        "watch",
        "",
        "管理持久化看门狗（fencing epoch 租约、三次失败熔断与零 Token 失联看门狗）",
    ),
    ("watch register", "", "登记看门狗（同名重新登记会自动递增 epoch 并重置状态）"),
    ("watch register", "id", "看门狗唯一标识（1..=64 位 ASCII 字母/数字/._-，须以字母或数字开头）"),
    ("watch register", "mode", "运行模式：fleet（默认）、supervisor 或 audit"),
    ("watch register", "interval", "预期心跳周期（如 300s、10m、1h、300；最短 10s）"),
    ("watch register", "grace", "失联判定宽限倍数（deadline = interval × grace，限制在 1.2..=10.0）"),
    ("watch register", "max_strikes", "连续 `fail` 触发熔断的次数阈值（限制在 1..=20，默认 3）"),
    ("watch register", "slot", "归属会话名或 slot_id（省略时自动通过 whoami / CC_MOSS_SLOT_ID 识别）"),
    ("watch register", "probe", "可选记录的探针命令说明"),
    ("watch register", "note", "可选备注，说明监控对象或目标"),
    ("watch register", "json", "机器可读的输出（schema 1）"),
    ("watch heartbeat", "", "上报看门狗心跳并校验 fencing epoch、熔断器与静默告警门禁"),
    ("watch heartbeat", "id", "看门狗标识"),
    ("watch heartbeat", "verdict", "探针判定：ok（默认）、warn、fail 或 recovered"),
    ("watch heartbeat", "summary", "简短的一行探针摘要"),
    ("watch heartbeat", "fingerprint", "同类 `warn`/`fail` 告警的去重指纹键"),
    ("watch heartbeat", "cooldown", "同指纹告警静默冷却时间（默认 30m）"),
    ("watch heartbeat", "epoch", "期望的 fencing epoch；不匹配将拒绝过期的僵尸看门狗"),
    ("watch heartbeat", "json", "机器可读的输出（schema 1）"),
    ("watch status", "", "查看看门狗实时状态（含 age_secs、deadline_secs 与 is_overdue）"),
    ("watch status", "id", "可选看门狗标识（显式指定时也会显示已完成记录）"),
    ("watch status", "slot", "只看绑定到指定会话名或 slot_id 的看门狗"),
    ("watch status", "all", "列出全部记录，包含已完成的看门狗"),
    ("watch status", "json", "机器可读的输出（schema 1）"),
    ("watch handoff", "", "原子交接看门狗归属会话并递增 fencing epoch"),
    ("watch handoff", "id", "看门狗标识"),
    ("watch handoff", "to", "新的归属会话名或 slot_id"),
    ("watch handoff", "json", "机器可读的输出（schema 1）"),
    ("watch pause", "", "暂停看门狗，暂停期间后台失联检测会自动忽略"),
    ("watch pause", "id", "看门狗标识"),
    ("watch pause", "json", "机器可读的输出（schema 1）"),
    ("watch resume", "", "恢复已暂停、失联或熔断的看门狗（自动递增 epoch）"),
    ("watch resume", "id", "看门狗标识"),
    ("watch resume", "reset_breaker", "清零连续失败计数并复位已触发的熔断器（circuit_open）"),
    ("watch resume", "json", "机器可读的输出（schema 1）"),
    ("watch complete", "", "将看门狗标记为已完成并解除后台失联告警"),
    ("watch complete", "id", "看门狗标识"),
    ("watch complete", "summary", "可选的收尾摘要"),
    ("watch complete", "json", "机器可读的输出（schema 1）"),
    ("watch remove", "", "从登记表中永久移除看门狗记录"),
    ("watch remove", "id", "看门狗标识"),
    ("watch remove", "json", "机器可读的输出（schema 1）"),
    (
        "peer",
        "",
        "管理纯 SSH 跨设备对端、本机多实例、本地 Outbox 与唤醒拉取同步",
    ),
    ("peer list", "", "列出已配置的 SSH 对端、本机实例与待发 Outbox 数量"),
    ("peer list", "json", "机器可读的输出（schema 1）"),
    ("peer ping", "", "测量 SSH 往返时延并检查远端 `cc-moss --version` 可达性"),
    ("peer ping", "peer", "在 `[peers.<name>]` 中配置的对端标识"),
    ("peer ping", "json", "机器可读的输出（schema 1）"),
    ("peer ls", "", "通过 SSH 代理查询远端对端的会话列表（`ls --json`）"),
    ("peer ls", "peer", "在 `[peers.<name>]` 中配置的对端标识"),
    ("peer ls", "all", "同时列出远端已主动关闭的会话"),
    ("peer ls", "json", "机器可读的输出（schema 1）"),
    ("peer outbox", "", "查看暂存在本地 Outbox 中等待投递的跨设备信封"),
    ("peer outbox", "peer", "可选对端标识过滤；省略则列出全部对端"),
    ("peer outbox", "json", "机器可读的输出（schema 1）"),
    ("peer flush", "", "向可达对端投递本地 Outbox 积压消息，并丢弃永久拒绝的毒丸消息"),
    ("peer flush", "peer", "可选目标对端标识；省略则冲刷全部有积压的对端"),
    ("peer flush", "json", "机器可读的输出（schema 1）"),
    ("peer pull", "", "从远端对端拉取发往本机的待收 Outbox 消息并经本地 IngressGuard 入库"),
    ("peer pull", "peer", "在 `[peers.<name>]` 中配置的对端标识"),
    ("peer pull", "json", "机器可读的输出（schema 1）"),
    (
        "peer outbox-export",
        "",
        "导出本地 Outbox 中发往指定对端设备的待投递信封（供 `peer pull` 调用）",
    ),
    ("peer outbox-export", "for_device", "请求拉取的目标设备或对端标识"),
    ("peer outbox-export", "json", "机器可读的输出（schema 1）"),
    (
        "peer outbox-ack",
        "",
        "确认并移除已送达指定对端设备的 Outbox 信封 ID（供 `peer pull` 调用）",
    ),
    ("peer outbox-ack", "for_device", "确认消息的目标设备或对端标识"),
    ("peer outbox-ack", "ids", "逗号分隔的已处理 `msg_id` 列表"),
    ("peer outbox-ack", "json", "机器可读的输出（schema 1）"),
    (
        "peer status",
        "",
        "查看实时 P2P WebSocket Mesh 状态、隔离区配置、各对端时延与钥匙串 PSK 就绪度",
    ),
    ("peer status", "json", "机器可读的输出（schema 1）"),
    (
        "peer pair",
        "",
        "为对端生成或从 stdin 导入 32 字节 PSK 至系统钥匙串，并可选写入隔离区与 WS 地址",
    ),
    ("peer pair", "peer", "在 `[peers.<name>]` 中配置的对端标识"),
    ("peer pair", "zone", "可选隔离区标识（如 `home`、`office`）"),
    ("peer pair", "ws_url", "可选 P2P WebSocket 地址（如 `ws://100.64.0.2:17421/mesh`）"),
    ("peer pair", "psk_stdin", "从标准输入读取已有 PSK，而不是重新随机生成"),
    ("peer pair", "print_psk", "将已写入的 PSK 输出到标准输出以便管道传给对端"),
    ("peer pair", "json", "机器可读的输出（schema 1）"),
];

const ALIAS_ADD_LONG: &str = "添加别名，或者修改它要运行的命令。\n\n\
`cc-moss alias add tn new` 之后，`tn 登录页` 就等于 `cc-moss new 登录页`，任何 shell 里马上能用。\
只给一个带引号的参数时，它会被当成整条命令来读：`cc-moss alias add tback \"restore --yes\"`。\
--force 和 --json 要写在名字前面。";

const CONFIG_SET_LONG: &str = "修改一项设置；文件里的注释和其他内容原样保留。\n\n\
`cc-moss config set ui.language zh` 把 cc-moss 换成中文；设回 `auto` 就重新跟随系统。\
能用的键：ui.language（auto、zh、en）、claude.permission_mode（bypass、default）、multiplexer.backend（tmux、rex）、\
恢复策略（restore.allowed_dirs、restore.denied_dirs、restore.bypass_policy：allow/strip/only_in_sandbox、\
restore.extra_keep_flags、restore.drop_flags），\
以及 true/false 开关：ask.enabled、moss.enabled、moss.digest、moss.actions、moss.daily_checkup、moss.daily_brief、moss.search_history。";

const SETUP_LONG: &str = "安装 Claude Code 钩子，让会话自动登记到 cc-moss。\n\n\
写入前会用 diff 展示对 settings.json 的改动并征求同意；原文件旁会留一份带时间戳的备份。";

fn localize_recursive(cmd: Command, prefix: &str) -> Command {
    let names: Vec<String> = cmd
        .get_subcommands()
        .map(|c| c.get_name().to_string())
        .collect();
    let mut cmd = translate(cmd, prefix);
    for name in names {
        let key = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix} {name}")
        };
        cmd = cmd.mut_subcommand(&name, |sub| localize_recursive(sub, &key));
    }
    cmd
}

fn translate_help_subcommands(mut cmd: Command) -> Command {
    const HELP: &str = "显示这份帮助，或某个命令的帮助";
    let names: Vec<String> = cmd
        .get_subcommands()
        .map(|c| c.get_name().to_string())
        .collect();
    for name in names {
        if name == "help" {
            cmd = cmd.mut_subcommand("help", |h| h.about(HELP));
        } else {
            cmd = cmd.mut_subcommand(&name, translate_help_subcommands);
        }
    }
    cmd
}

pub fn localize(cmd: Command) -> Command {
    let cmd = localize_recursive(cmd, "")
        .after_help(AFTER_HELP)
        .mut_arg("version", |a| a.help("显示版本"));
    let mut cmd = cmd
        .mut_subcommand("setup", |c| c.long_about(SETUP_LONG))
        .mut_subcommand("alias", |c| {
            c.mut_subcommand("add", |s| s.long_about(ALIAS_ADD_LONG))
        })
        .mut_subcommand("config", |c| {
            c.mut_subcommand("set", |s| s.long_about(CONFIG_SET_LONG))
        });
    // clap adds its `help` command while building; translate it afterwards.
    cmd.build();
    translate_help_subcommands(cmd)
}

/// One command's description, argument help, headings and help flag.
fn translate(cmd: Command, name: &str) -> Command {
    let template = template(&cmd);
    let mut cmd = cmd.help_template(template).disable_help_flag(true).arg(
        Arg::new("help")
            .short('h')
            .long("help")
            .action(ArgAction::Help)
            .help("显示帮助"),
    );
    for (command, arg, help) in TEXT.iter().filter(|(c, _, _)| *c == name) {
        debug_assert_eq!(*command, name);
        cmd = if arg.is_empty() {
            cmd.about(*help).long_about(None::<&str>)
        } else {
            cmd.mut_arg(*arg, |a| a.help(*help))
        };
    }
    cmd
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    #[test]
    fn every_translated_argument_exists() {
        // Run with an 8 MiB stack (matching main thread) because debug `Cli::command()`
        // materializes all subcommand builders on the stack.
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                // mut_arg panics on an unknown id; debug_assert checks the rest.
                super::localize(crate::Cli::command()).debug_assert();
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn every_command_and_argument_is_translated() {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                fn collect<'a>(
                    cmd: &'a clap::Command,
                    prefix: &str,
                    out: &mut Vec<(String, &'a clap::Command)>,
                ) {
                    for sub in cmd.get_subcommands() {
                        if prefix.is_empty() && sub.is_hide_set() {
                            continue;
                        }
                        let name = if prefix.is_empty() {
                            sub.get_name().to_string()
                        } else {
                            format!("{prefix} {}", sub.get_name())
                        };
                        out.push((name.clone(), sub));
                        collect(sub, &name, out);
                    }
                }
                let cmd = crate::Cli::command();
                let mut commands: Vec<(String, &clap::Command)> = Vec::new();
                collect(&cmd, "", &mut commands);
                for (name, sub) in commands {
                    assert!(
                        super::TEXT
                            .iter()
                            .any(|(c, a, _)| *c == name && a.is_empty()),
                        "{name}"
                    );
                    for arg in sub.get_arguments() {
                        let id = arg.get_id().as_str();
                        assert!(
                            super::TEXT.iter().any(|(c, a, _)| *c == name && *a == id),
                            "{name} {id}"
                        );
                    }
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
