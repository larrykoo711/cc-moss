# cc-moss 使用手册

[English](guide.en.md) · **简体中文** · [回到首页](../README.md)

## 安装

**需要：** macOS 或 Linux、[Claude Code](https://code.claude.com/docs) 或 Google Antigravity（`agy`）（也可同时使用）、[tmux](https://github.com/tmux/tmux)
（弹出式选择器需要 3.2 及以上），shell 区块需要 zsh（bash、fish 用户其余功能照常可用，`t` 也能用，见[常见问题](#常见问题)）。自带的 starship 提示符配合 [Nerd Font](https://www.nerdfonts.com) 显示效果最好。

```sh
brew install larrykoo711/tap/cc-moss     # macOS 与 x86_64 Linux
cc-moss install                          # 先把每处改动给你看，问过再改
cc-moss doctor                           # 检查是否都装好了
```

<details>
<summary>其他安装方式</summary>

- **预编译二进制**：macOS（Apple 芯片、Intel）与 Linux（x86_64、arm64，静态链接）见[Releases 页面](https://github.com/larrykoo711/cc-moss/releases)，解压后把 `cc-moss` 放进 `PATH` 即可。arm64 的 Linux 上 Homebrew 跑不起来，请用这种方式。macOS 的下载包里，状态栏 App（`cc-moss.app`）就放在程序旁边：在解压出的文件夹里运行 `./cc-moss install`，它会把 App 一起放进 `~/Applications`；也可以直接把 `cc-moss.app` 拖进「应用程序」。
- **从源码构建**（Rust 1.89 及以上，另需 C 编译器来编译内置的 SQLite）：`cargo install --locked --git https://github.com/larrykoo711/cc-moss cc-moss`

</details>

`cc-moss install` 会把整套终端配置装好，只往你的文件里追加，不覆盖：

| 部分 | 做什么 |
|---|---|
| `hooks` | 在 `~/.claude/settings.json` 写入八个钩子（Claude Code），并在检测到 Antigravity（`agy`）时往 `~/.gemini/config/hooks.json` 写入 `"cc-moss"` 钩子组（六个钩子，不动其他条目），让助手上报会话事件、让别处能替会话答题（见[多助手支持](#多助手支持claude-code-与-antigravity)和[替会话接住问题](#替会话接住问题)）；你没设过 `skipDangerousModePermissionPrompt` 时把它设为 `true`，新会话就不会卡在 bypass 警告上（见[新会话的权限](#新会话的权限)）；加上 `t` 别名（`~/.local/bin/t`，见[别名](#别名)） |
| `skills` | 为检测到的 Claude Code（`~/.claude/skills/`）与 Antigravity（`~/.gemini/skills/`）安装或更新内置的 `cc-moss-toolkit` 助手技能（不会覆盖你自定义的版本；也可通过 `cc-moss skill` 单独管理，见[Agent 编排原语与内置技能](#agent-编排原语与内置技能)） |
| `tmux` | 一份调好的配置 `~/.config/cc-moss/tmux.conf`，由 `~/.tmux.conf` 顶部的一行引入；写在那行之后的设置都以你的为准 |
| `starship` | starship 提示符，只在你还没有 starship 配置时写入（加 `--replace-starship` 替换你的） |
| `shell` | ssh 断线后自动复位终端；让非交互 shell（`ssh host cmd`、cron）也能用到 Homebrew 的 PATH |
| `app` | 仅 macOS：状态栏 App 随 cc-moss 一起来（Homebrew 和 macOS 的 Releases 下载包里都有），问过你之后复制到 `~/Applications/cc-moss.app` 并启动；你自己放进 `/Applications` 的，就在那里原地更新。两个地方都有时，留下 `~/Applications` 那份，另一份先退出再移到废纸篓（不会永久删除），免得菜单栏出现两个 cc-moss，`doctor` 也会提醒。必须放在「应用程序」目录里，macOS 才会给它发通知；已经是同一版本、更新的版本或开发版就不动，用 sudo 运行时也不动（见[状态栏 App](#状态栏-app)） |
| `aliases` | 可选（`--with aliases`）：`ll`、`lla`、`psg`、`gl`，装了对应工具时再加 `lg`/`lt`（eza）、`catp`/`catn`（bat）、`ff`（fd）、`psp`（procs）。`ls`、`cat`、`grep`、`cd` 保持原样 |

用 `--skip <部分>` 跳过某一项。shell 里的改动都放在醒目的 `# >>> cc-moss: … >>>` 区块中，每个被改动的文件都会留一份带时间戳、权限不变的备份。缺少的工具会连同安装命令一起列出来，你同意才执行：macOS 用 Homebrew；Debian 与 Ubuntu 用 apt，starship 则用官方安装脚本（先经 HTTPS 下载，再执行）装到 `~/.local/bin`。其他系统只列出工具名，由你自己安装。

<details>
<summary>tmux 配置改了什么</summary>

前缀键仍是 `Ctrl-b`。在 tmux 默认值之上打开了鼠标、复制模式的 vi 按键、5 万行历史、窗口从 1 开始编号，以及一条状态栏。前缀键之后新绑定的按键：`t` 打开选择器（原来是时钟），`r` 重载配置，`|` 和 `-` 分屏，`c` 在当前目录开新窗口，`h` `j` `k` `l` 在面板间移动（所以 `l` 不再跳回上一个窗口），`H` `J` `K` `L` 调整面板大小。想换回哪个，就在 `~/.tmux.conf` 里 cc-moss 区块之后写上你自己的 `bind`。

</details>

只想要会话登记？`cc-moss setup`（或 `cc-moss setup --agent claude|agy|all`）只装钩子、内置助手技能和 `t`（加 `--no-skills` 跳过技能，加 `--skills-only` 只同步技能）。

### 升级

```sh
cc-moss update                   # 检查新版本，告诉你更新了什么，问过再升级
```

它会按你当初的安装方式升级：Homebrew 装的用 `brew upgrade`，源码装的用 `cargo install`；从 Releases 下载的，则下载新的二进制，对照发布的 SHA-256 校验无误后替换。macOS 上 `~/Applications` 里的状态栏 App 会一起换成同一版本，原本开着的会先退出、换好后重新打开（源码安装不带 App，会提示你它还停在旧版本）。App 不会被换成更旧的版本，开发版也不动；用 sudo 运行时完全不碰 App。Homebrew 用户直接 `brew upgrade cc-moss` 也能升级 CLI，之后再运行一次 `cc-moss install` 把 App 也换上。选择器和 `doctor` 每天最多检查一次新版本，有就提醒你；它发送了什么、怎么关掉，见[隐私](#隐私)。

### 卸载

```sh
cc-moss install --uninstall      # 移除钩子、所有 cc-moss 区块和它创建的文件；先给你看，问过再改
brew uninstall cc-moss           # 或删掉二进制；放在第二步，确保钩子已经先撤掉
rm -rf ~/.local/state/cc-moss    # 可选：登记表和它的日志
```

macOS 上，`cc-moss install --uninstall` 也会先退出、再删掉 App（在 `~/Applications` 或 `/Applications`，只删 cc-moss 自己的 App），以及它为「登录时打开」写的 `~/Library/LaunchAgents/io.github.larrykoo711.cc-moss.login.plist`。这一步会单独问你，想留着 App 就答「否」。

## 用法

```sh
t                                    # 打开选择器（等同于直接运行 `cc-moss`）
t api                                # 打开时已经在搜「api」
cc-moss new api-gateway              # 独立新建；名字占用时自动编号 api-gateway-2
cc-moss new -C ~/code/acme --model opus   # 指定目录；Claude Code 自己的参数直接写，cc-moss 会转交给它
cc-moss note api-gateway --state "在等预发环境的配置"
cc-moss ls                           # 先列中断的会话，再列运行中的
cc-moss restore                      # 崩溃之后：全部找回来
```

**同名或同一段对话出现多条记录时**，可以用 `cc-moss ls --all --json` 的完整 `id` 指定其中一条，例如 `cc-moss archive <完整记录id>`；它不同于对话的 `session_id`，不能缩写。名字或对话 id 无法区分时，歧义提示会列出各自的记录 id。若某个记录 id 恰好也是另一条会话的名字，命令会拒绝猜测，请改用唯一的 tmux 名字。App 按记录定位，先检查 `capabilities.record_target=1`，旧 CLI 不支持时提示更新。两个副本都停止后，不会仅按最近使用时间自动关闭其中一条，避免丢掉仍可恢复的目录或设置来源。

选择器里的标记：

| 标记 | 含义 |
|:---:|---|
| ⣤ | Claude 正在干活（点沿着 8 字跑） |
| ● | 在等你 |
| ↺ | 中断了：按回车恢复 |
| ○ | 普通 tmux 会话，没有 Claude Code |

<table>
  <tr>
    <td width="50%"><img src="assets/picker-restore.zh-CN.svg" alt="选择器中的中断会话"></td>
    <td width="50%"><img src="assets/picker-menu.zh-CN.svg" alt="会话菜单"></td>
  </tr>
  <tr>
    <td align="center"><sub>中断的会话保留着备注和最后一句话</sub></td>
    <td align="center"><sub>按 → 打开菜单：进入、写备注、结束会话</sub></td>
  </tr>
</table>

### 新建与继续已有会话

`cc-moss new`、普通 `jarvis` 与 App 新建总是创建独立会话。同名占用时分配 `project`、`project-2`、`project-3` 等当前可用名称；不会自动进入、重命名、结束、恢复或关闭同名的运行中、中断或空旧会话。只有 tmux 明确报告名称冲突才尝试下一个编号，最多竞争 32 次；超时或响应丢失返回 `unconfirmed`，保留本次 UUID，不能自动再建一份。显式 `attach`、`restore` 和原生 `--resume/--continue` 维持各自语义。

`new --detach --json` 返回 `schema=1`、`result=starting|unconfirmed`、完整 `session_id`、实际 `name` 与 canonical `cwd`。`slot_id` 在尚无登记证据时为 null；`tmux` 仅在创建回执明确时包含 session/pane/socket 身份。`starting` 不是 hook 已确认，更不代表模型请求成功。`unconfirmed` 的退出码 0 仅表示请求已处理、启动结果未知；只读跟踪同一个 UUID，不自动再 new、attach 或按名字兜底，明确失败仍非零退出。App 先检查 `ls --json` 的 `capabilities.new_receipt=1`，缺能力时要求更新，不向旧 CLI 试发 `new --json` 后再回退；收到回执后按 UUID/精确 tmux 身份跟踪，不按旧请求名称找别人的会话。

仓库提供的 zsh 入口中，`claude` 保持原生，不包进 tmux、不追加权限参数、不吞 stdin/TTY 或退出码；启动会话前只做同一 cwd 门禁。精确 help/version 等非会话命令免于 cwd 门禁；无法证明目标目录的后台 attach/respawn/交互 agents 或未知参数结构拒绝，不猜测运行位置。普通 `jarvis --model …` 和兼容的 `jarvis -n 名字` 仍走独立新建；print/resume/continue 保持原生路线并检查实际 PWD。`-C` 是 `jarvis`/`cc-moss new` 的目录参数，不擅自给原生 Claude 增加非原生目录语义。

已有同名 alias/function 不会静默覆盖。`CC_MOSS_LAUNCH_CLI` 可显式绑定已验 CLI 的绝对可执行路径，绑定无效则拒绝，不偷偷回退 PATH；未绑定时使用 PATH 上的 cc-moss。`command claude`、绝对路径执行、IDE 等可绕过 shell 函数，这不是 OS 执行沙箱。原生 Claude 的权限模式不被包装器改变，cc-moss 新建的默认 bypass 与 `--safe` 仍按既有设置生效；cwd 政策不因 bypass 而跳过。

### 工作目录保护

受管的新建、恢复、重开、移入 tmux 和 Moss 常驻启动共用同一工作目录政策，在入队、claim 或停止旧进程之前检查，启动前再次核对。根目录、可信系统账户 HOME 与本次目标 HOME 本身、明确系统树和用户配置/凭据树不能作为会话工作目录；`~/Documents`、`~/Desktop`、`~/Downloads` 本身以及正常项目目录仍允许。工作目录与设置文件夹不同：默认 `~/.claude` 可以读取配置，但不能用作会话工作目录。项目中有 `.claude` 子目录不影响项目父目录合法性。cc-moss 实际配置文件的父目录也属于配置禁区，包括自定义 `CC_MOSS_CONFIG` / `XDG_CONFIG_HOME`，即使配置为空或文件尚未创建；配置文件或父目录的符号链接会同时检查原位置与真实位置。请把配置放在专用配置目录，不与项目工作目录共用父目录。恢复与移入 tmux 均明确绑定工作目录检查确认的 HOME，不继承旧 tmux 服务里的另一份 HOME；恢复若另有设置来源检查，其 HOME 必须与工作目录检查一致。

系统树包括系统二进制/库/共享资源、`/etc`、设备/内核目录、`/var/db`、`/var/root`、`/var/run`、`/var/log`；macOS 还包括 `/System`、`/Library`、`/Applications`、`/opt/homebrew`。`/usr/local` 只禁止明确的系统子树，不误伤 `/usr/local/projects`；`/opt/projects`、挂载项目和专用临时工作区也不因父容器被一刀切禁止。政策同时检查原路径和 canonical 真实路径，处理符号链接与 macOS Data 卷别名。

`cc-moss check-directory --json -- /项目/目录 ...` 是只读批量查询（最多 64 个路径），结果含 `ok/canonical/reason/message/source_resolved`；不加 `--json` 时只接受一个路径，通过静默退出 0，拒绝写 stderr 并非零退出，不消费 stdin。`ls --json` 的 `capabilities.working_directory=1` 表示可用，每条历史记录附 `working_directory`。旧 Unknown 来源即使基础目录检查通过，`source_resolved=false` 仍不代表配置来源获授权。App 无安全候选时要求选择，不回退 HOME。

`ls --json` 的 `capabilities.exact_restore=1` 表示 CLI 支持按 slot 与完整会话 UUID 精确恢复：picker 与 App 恢复只在两者同时匹配当前记录时启动，换代、错配或另一会话恰好以该 UUID 为显示名都不会改恢复别的会话；缺此能力时 App 要求更新 CLI，不回退按名称恢复。普通 `cc-moss restore <名字>` 的名称解析规则不变。

目录错误分为 `cwd_forbidden`、`cwd_missing`、`cwd_not_directory`、`cwd_unreadable`、`cwd_unavailable`、`cwd_invalid`、`cwd_changed`。旧 CLI 的 `missing_dir` 对应目录缺失；新 CLI 用 `cwd_missing`，权限错误不再冒充缺失。检查有界，批量共享 200ms，总量最多 64 个不同探测；独立执行检查/重核各最多 2 秒，进程最多两个 cwd worker，超时不等待其退出、不无限新建线程。目录失效不偷偷改历史 cwd，不自动重试或终止已经运行的会话；attach/view 保留救援能力。门禁不是 OS 沙箱，绕过 shell 函数直接执行原生二进制、IDE 或第三方 exec 不受此包装层控制。

### 命令

| 命令 | 做什么 |
|---|---|
| `cc-moss` / `cc-moss pick [关键词]` | 选择会话、中断的会话或目录 |
| `cc-moss new [名字] [-C 目录] [-a\|--agent claude\|agy] [--backend tmux\|rex] [--detach [--json]] [--yes] [--safe] [-- 参数]` | 总是独立新建，同名占用时编号；不进入或恢复旧会话。`--agent` 指定启动 Claude Code 或 Antigravity（默认取 `sessions.default_agent`）；`--backend` 可单次指定复用后端（默认取 `[multiplexer] backend`，即 `tmux`；`rex` 为实验性 opt-in）。`--yes` 只保留参数兼容。默认 bypass，`--safe` 这一次按普通模式开（见[新会话的权限](#新会话的权限)） |
| `cc-moss ls [--all] [--archived] [--json]` | 列出会话（`--archived` 只列归档的；`--json` 给脚本用，含 `activity`、`active_tasks` 与 `backend` 字段；1.0 之前格式仍可能调整） |
| `cc-moss events [--json] [--since 序号] [--limit 条数] [--follow] [--slot 会话]` | 会话刚发生了什么，按先后列出（给 App 和脚本用）；加 `--follow` 通过原生 `kqueue`/`inotify` 零轮询实时流式输出（配 `--json` 为逐行 NDJSON），`--slot` 仅看指定会话 |
| `cc-moss wait 名字 [--until idle\|stopped\|attention\|any] [--timeout 30s] [--json]` | 阻塞等待指定会话进入目标状态（默认 `idle`）；先检后等防竞态，退出码：`0` 命中、`124` 超时、`1` 参数错误/槽位不存在/信号中断/worker 上下文被拒绝（见[Agent 编排原语与内置技能](#agent-编排原语与内置技能)） |
| `cc-moss whoami [--json]` | 严格只读识别当前所处的受管会话（`env` → 终端窗格/块 → 祖先 PID 三级校验；非受管时退出 `0` 且 `managed: false`） |
| `cc-moss skill status\|setup\|show\|remove [--agent all\|claude\|agy] [--dry-run] [--yes] [--json]` | 管理随二进制内嵌的全局助手技能 `cc-moss-toolkit`（精确五态与零漂移完整手册；区分于管理 Moss 自演化技能的 `cc-moss moss skill`） |
| `cc-moss restore [名字…] [--dry-run] [--yes [--json]]` | 把中断的会话恢复回来，并执行 `[restore]` 零信任规则（`--json` 逐个报告结果，失败带稳定的原因代码：`empty`、`cwd_missing`、`restore_dir_denied`、其他 `cwd_*`、`exited_at_once`、`tmux_failed`、`already_running`） |
| `cc-moss attach 名字` | 跳到会话所在的复用后端（tmux 会话，或实验性 Rex 块） |
| `cc-moss note 名字 [文字] [--goal 目标] [--state 进度] [--clear]` | 查看或设置会话备注（给某一项空字符串就只清掉那一项；文字以 `-` 开头时写在 `--` 后面） |
| `cc-moss ask list [--json]` / `ask answer id (--choice 选项… \| --text 文字… \| --allow \| --deny [--message 理由]) [--json]` / `ask take --name 名字` | 看、答会话正在等你回答的问题（见[替会话接住问题](#替会话接住问题)） |
| `cc-moss send 名字 -- 文字` | 替你在一个正在运行的会话里输入一段话，就像在它的终端里打字；多行会原样整段送达 |
| `cc-moss find 文字… [--limit N] [--json]` | 按会话里说过的话找会话，见[按说过的话找会话](#按说过的话找会话) |
| `cc-moss suggest 名字 [--json]` | Claude Code 在这个会话输入框里给的下一句建议（那行灰字）；会话在忙或没有建议时什么都不输出（`--json` 输出 `{"schema":1,"suggestion":…}`，没有时是 `null`） |
| `cc-moss adopt 名字 [--dry-run] [--json]` | 把一个不在 tmux 里跑的会话移进 tmux，对话接着（见[移进 tmux](#移进-tmux)） |
| `cc-moss end 名字… [--archive] [--json]` | 安全结束正在运行的会话，先记 `closed-by-user` 再清理终端与子进程，避免误报「会话断了」（加 `--archive` 同步归档） |
| `cc-moss close 名字…` | 不再提示恢复已中断的会话（拒绝仍在运行的会话） |
| `cc-moss archive 名字… [--end] [--json]` / `unarchive 名字… [--json]` | 归档会话、从归档拿回来（见[归档](#归档)） |
| `cc-moss restart 名字… [--now] [--yes] [--json]` / `restart --stale` | 换了 API 供应商后在原窗格里重开会话（见[换 API 供应商](#换-api-供应商)） |
| `cc-moss install [--with aliases] [--skip 部分] [--replace-starship] [--uninstall] [--dry-run [--json]] [--yes]` | 安装（或移除）钩子、内置技能、tmux、starship 与 shell 区块，以及它们需要的工具（`--dry-run --json` 列出每一部分是 `ready`、`changes`、`skipped` 还是 `unsupported`，不做任何改动） |
| `cc-moss alias ls [--json]` / `alias add 名字 命令…` / `alias rm 名字` | 管理别名（见[别名](#别名)） |
| `cc-moss config get 键 [--json]` / `config set 键 值 [--json]` | 查看或修改设置：`ui.language`（`auto`、`zh`、`en`）、`claude.permission_mode` / `agy.permission_mode`（`bypass`、`default`）、`sessions.default_agent` / `moss.backend`（`claude`、`agy`）、`moss.mode`（`steward`、`host`）、`sessions.archive_after_days`（`0`–`3650`）、`ask.enabled` / `moss.*` 布尔项、`multiplexer.backend`（`tmux`、`rex`），以及 `restore.*`、`slack.*`、`host.*`、`web.*` 全部配置项；`update.check` 只能查看（改它请编辑配置文件）；`set` 只改这一项，注释和其他内容原样保留（见[配置](#配置)） |
| `cc-moss daemon status [--json]` / `daemon start` / `daemon stop` | 常驻后台的守护进程：看状态、启动、停掉（macOS，见[守护进程](#守护进程)） |
| `cc-moss host check [--json]` / `host tune [--print]` | 常开主人模式 Mac 只读就绪检查（电源、防休眠、LaunchAgent、FileVault、TCC、助手）与推荐 `pmset` 命令打印（绝不自动运行 `sudo`） |
| `cc-moss moss status [--json]` / `moss start` / `moss stop` / `moss restart` / `moss attach` / `moss inspect 会话 [--lines N] [--json]` / `moss say [--json] -- 文字` / `moss chat [--limit N] [--json]` / `moss progress [--status 文字] [--say 文字] [--channel ID] [--thread TS] [--json]` / `moss brain …` | Moss 的开关、重启、只读排查、对话、Slack 长任务进度与大脑管理（macOS，见 [Moss](#moss)、[Moss 大脑](#moss-大脑)与[长任务进度与卡顿恢复](#长任务进度与卡顿恢复)） |
| `cc-moss moss web [--print-url] [--rotate-token] [--port 端口] [--serve]` / `moss todo list\|add\|move\|edit\|done\|rm …` | 打开或前台托管本机内嵌 Web 控制台（`127.0.0.1`），管理四列 Todos 任务看板（见[本机内嵌 Web 控制台与 Todos 看板](#本机内嵌-web-控制台与-todos-看板)） |
| `cc-moss moss cron list\|add\|remove\|enable\|disable\|run …` / `moss patrol status [--json]` / `moss skill propose\|patch\|list\|show\|approve\|reject\|rollback …` / `moss grant list\|revoke …` | 定时 Cron 任务、0-Token 后台巡检状态、Owner 技能提案/审批/回滚，以及临时会话能力授权管理 |
| `cc-moss slack status [--json]` / `slack manifest` / `slack connect --stdin-json` / `slack disconnect` / `slack test [--json]` | Slack Socket Mode 本机直连：导出预填 Manifest、连接/断开钥匙串凭据、查看与测试连接（macOS，见[Slack 本机直连](#slack-本机直连)） |
| `cc-moss doctor [--fix]` / `doctor --sessions --json` / `doctor --json` | 逐项体检，并告诉你怎么修（`--fix` 重建失效的别名链接）；`--json` 含外部沙箱探针 `"sandbox"`、内置技能五态 `"toolkit_skill"` 与 `"multiplexer"` 信息；`--sessions --json` 列出每个会话的事实，给 Moss 体检用（见[体检](#体检)） |
| `cc-moss update [--check] [--yes]` | 检查新版本并升级（`--check` 只看不装） |
| `cc-moss setup [--agent all\|claude\|agy] [--skills-only\|--no-skills] [--uninstall] [--dry-run] [--yes]` | 只安装或移除指定助手（默认 `all`）的钩子、内置技能和 `t` 别名 |

`名字` 可以是会话名、tmux 会话名，或会话 id 的开头几位。

### 多助手支持（Claude Code 与 Antigravity）

cc-moss 同时照看 **Claude Code（`claude`）** 和 **Google Antigravity（`agy`）** 两种助手的会话。它们共用同一个会话列表、状态标记、备注、归档和恢复流程，在面板与选择器里带有各自的品牌图标便于区分。

```sh
cc-moss setup --agent all             # 同时装好 Claude Code 和 agy 的钩子（默认）
cc-moss setup --agent agy             # 只安装或更新 agy 的钩子
cc-moss new 登录页 --agent agy        # 用 Antigravity 启动新会话（短参数 -a agy）
cc-moss config set sessions.default_agent agy   # 把新建会话的默认助手改成 Antigravity
```

- **默认助手**：未传 `--agent` 时，`cc-moss new` 和面板里的「新会话」按 `[sessions] default_agent` 启动（默认 `claude`）。在状态栏 App 的 设置 ›「通用」›「新会话」›「新会话默认用」里也能一键切换。
- **Antigravity 钩子**：`cc-moss setup` 在 `~/.gemini/config/hooks.json`（或 `$GEMINI_CONFIG_DIR/config/hooks.json`）里只管理顶层的 `"cc-moss"` 一组六个钩子（`SessionStart`、`PreInvocation`、`PostInvocation`、`PreToolUse`、`PostToolUse`、`Stop`），保留其他条目与顺序不动。为遵守 `agy` 的钩子契约，`PreToolUse` 观察路径严格输出 0 字节透传，不绕过或误拦任何权限规则。
- **恢复与权限**：`agy` 会话使用 `agy --conversation <id>` 恢复；新会话权限独立配置在 `[agy] permission_mode`（`bypass` / `default`，对应 `--dangerously-skip-permissions`）和 `[agy] default_args`。`cc-moss new --agent agy` 拒绝传入 `--conversation`/`--resume`，恢复旧会话请用 `cc-moss restore` 或直接运行 `agy --conversation`。

#### agy 额度、模型兜底与换账号

- **额度探针**：`cc-moss setup`（或 `cc-moss agy statusline install`）把 agy 的 `statusLine.command` 换成 `cc-moss agy statusline-tap`，原来的状态栏命令记在 `~/.local/state/cc-moss/agy/statusline-chain.json`，探针照常把它的输出转回来（2 秒超时，任何错误都静默、退出码恒为 0），改前会在 `settings.json` 旁留一份 `settings.json.cc-moss-bak-<时间戳>` 备份；`cc-moss agy statusline uninstall` 恢复原命令。探针只把 agy 自己传给状态栏的额度、套餐、模型与账号记到本机 `0600` 文件里，不调用 agy 的私有接口、不碰登录凭据。
- **看额度**：`cc-moss agy quota [--json] [--refresh]` 按账号列出 Gemini / Claude 的 5 小时与本周额度、重置倒计时、会话数和仍在旧账号上的会话（邮箱一律打码）；`--refresh` 会在后台临时启动一次 agy 读额度再退出，不发任何提示词。当前登录账号取自 agy 日志里最新的 `applyAuthResult`。
- **自动兜底**（`[agy] auto_model_failover = true`，默认开）：会话所用模型的额度用完时，空闲的会话先重启到仍有 Gemini 额度的新登录账号（对话上下文保留）；没有这样的账号才临时切到 `Claude Opus 5.5`（Claude 额度很小，会提醒你），额度重置后切回原模型（`[agy] auto_switch_back = true`）。两类额度都用完时，暂停往该账号的会话派活。忙碌的会话等空闲后再处理。
- **手动切模型**：`cc-moss model set <会话> "<模型名>"`，只对空闲、输入框为空的 agy 会话生效；手动切换会清掉自动兜底记录，不会被自动切回。
- **换账号**：在普通终端登录新账号后，新起的 agy 进程用新账号，已在跑的会话仍在旧账号。cc-moss 发现后只问你一次；`cc-moss agy migrate` 先给计划，加 `--yes` 才逐个重启空闲会话（Moss 最后），含内存定时任务的会话需你明确同意再加 `--include-cron`，重启后会请它们按原样重建定时任务。

### 新会话的权限

`cc-moss new` 和 App 里开的新会话默认是 bypass 模式（带上 `--dangerously-skip-permissions`）：Claude 不再逐条问你权限，直接动手。你写的 deny 规则和 Claude Code 自带的关键路径保护照样生效。已经在跑的会话、找回的会话不受影响，它们沿用当初的启动参数。

想要普通模式（每一步都先问你）：

- 只这一次：`cc-moss new 名字 --safe`。这一次不用 bypass，连配置里 `default_args` 额外加的（`--dangerously-skip-permissions`、`--permission-mode`）也不用；配置本身不改
- 以后都这样：`cc-moss config set claude.permission_mode default`，或者在 App 的 设置 ›「通用」›「新会话」关掉「直接放手干」。改回来就设成 `bypass`

`default_args` 或命令行里已经带了 `--dangerously-skip-permissions` 或 `--permission-mode` 时，cc-moss 不再重复加。`~/.claude/settings.json` 或管理员下发的设置（macOS 上是 `/Library/Application Support/ClaudeCode/managed-settings.json`）里 `permissions.disableBypassPermissionsMode` 是 `"disable"` 时，新会话按普通模式开，`cc-moss doctor` 会说明原因。

Claude Code 第一次用 bypass 时会弹一个警告，在后台的 tmux 窗格里没人看得见，会话就卡在那里。所以 `cc-moss install` 会在你没设过的情况下把 `~/.claude/settings.json` 的 `skipDangerousModePermissionPrompt` 设为 `true`，并在 `~/.local/state/cc-moss/claude-settings-owned.json` 记下这是 cc-moss 写的。你自己设过（不管 `true` 还是 `false`）就不动；`cc-moss install --uninstall` 只撤掉 cc-moss 写的那一项。

### 会话名

cc-moss 用会话自己的名字（`cc-moss new` 时起的，或者在 Claude Code 里 `/rename` 改的）给它的 tmux 会话起名，中文、大小写、emoji 都原样保留。只有 tmux 和 shell 用不了的字符会换成 `-`：空白、`.`、`:`，以及 `` ' " $ ` \ ! # ; & | < > ( ) { } [ ] * ? ~ ^ , = / ``；连着的 `-` 并成一个，最长 40 个字符。`[naming] host_prefix` 开着（默认）时前面再加 `<主机名>_`。比如「接口 评审 v1.2」在 tmux 里叫 `<主机名>_接口-评审-v1-2`。

一个会话开始时带的名字如果已经被另一个还开着（没关、没归档）的会话用着，比如 Claude Code 在后台分出来的会话带着原会话的名字，cc-moss 给它记成 `原名-2`、`原名-3`，和 `cc-moss new` 一样；之后对话记录里再出现原名也不会改回去，原会话不动。后台会话会让名：你正在用的会话后来要用这个名字时，加编号的是后台那个。你用 `/rename` 起的名字总是照你写的记下；已被占用时 cc-moss 只提醒你换一个。

终端标签页显示的是会话自己的名字，不是 tmux 名：cc-moss 的 tmux 配置打开了 `set-titles`，标题取 tmux 选项 `@cc-moss-name`（cc-moss 在新建、找回、改名时写进去），没有就用 tmux 会话名。从旧版本升级上来，运行一次 `cc-moss install` 换上新的 tmux 配置。

cc-moss 的每个 tmux 会话还带一个会话级选项 `@managed-by cc-moss`（新建、找回时写入；升级前就在运行的会话，下次列会话时补上），告诉同一个 tmux server 上的别的工具「这个会话由 cc-moss 管理」。比如 [ta](https://github.com/larrykoo711/tmux-haha) 看到它，就只会进入这个会话，不会改名或关闭。这个选项只设在会话上，不改全局 tmux 设置。

在会话里 `/rename` 不会触发钩子，所以 cc-moss 在每次列会话（`cc-moss ls`、选择器、面板刷新）时从对话记录里读最近一次 `/rename`，名字和 tmux 名都跟着改；会话闲着也一样。

### 移进 tmux

在别的终端里直接运行 `claude` 开的会话，不在 tmux 里：cc-moss 看得见它，但没法替你往里打字，断了也只能靠找回。`cc-moss adopt` 把它搬进 tmux：

```sh
cc-moss adopt 名字 --dry-run   # 先看看会怎么做，什么都不改
cc-moss adopt 名字             # 结束它在原终端里的进程，在 tmux 里接着同一段对话
```

- 会话还没有自己的名字时（只有一串 id），先用它所在文件夹的名字（重名加 `-2`、`-3`）记在 cc-moss 里；最后一句话和活动时间也从对话记录里刷新一遍。
- 然后请原来的进程退出（最多等 10 秒），再像找回一样在 tmux 里 `claude --resume` 接上。原来那个终端窗口留着，里面的 Claude 已经退出了。
- 只搬闲着的会话：正在干活、或者正在问你问题时拒绝，等这一轮做完再来。已经在 tmux 里或 Rex 后端运行的、没在运行的（用 `restore`）、Moss，以及 cc-moss 认不准是哪个进程的，也都不搬。10 秒内没退出就留在原处，告诉你去原终端里自己退出再试。
- `--json` 输出一行，`result` 是 `moved`、`would-move`、`refused` 或 `failed`，拒绝时带 `reason`（`busy`、`in-tmux`、`in-rex`、`not-running`、`not-its-process`、`moss`、`background`，其中 `in-rex` 表示会话已在 Rex 后端运行、不会移进 tmux）。每次搬动都记进状态目录的 `audit.jsonl`。

面板里不在 tmux 里的会话，行末多一个「移进 tmux」按钮（会话还没名字时是「整理并移进 tmux」），点了先说清会发生什么，你确认后才动手。

### Claude Code 后台会话

Claude Code 2.1.314 起，在会话里 `/resume` 另一个会话、或者用 `claude agents` 派出去的会话，会交给 Claude Code 自己的后台进程去跑，不在任何终端里，关掉终端它也接着干活。cc-moss 照常记下它们：

- 它在列表里是一个正在运行的会话，`ls --json` 里带 `"background": true`。`cc-moss attach 名字`（面板里是「打开」）用 `claude attach` 把它打开。
- 它不在终端里，没法替你往里打字：`send`、面板里的回一句和重命名会请你先打开它。也不提供「移进 tmux」，`adopt` 以 `background` 拒绝：它本来就不怕终端被关。
- 在一个会话里 `/resume` 时，Claude Code 把这个会话先挪到后台，窗口改为显示你选的那个会话。cc-moss 跟着走：被挪走的会话由后台进程接手，还是同一行；后台把它收掉之后，一句话没说过的就结束，说过话的显示为断开，可以找回。
- 一段对话只要还有 Claude Code 的进程在跑（终端里或后台），`restore` 就不会再开一份，哪怕 cc-moss 还没来得及记下它。

### 归档

不用的会话会自己收起来，列表只留最近在用的：

- 结束了、超过 30 天没动静的会话，守护进程每天整理时自动归档。天数用 `cc-moss config set sessions.archive_after_days 天数` 改，`0` 关掉自动归档。正在跑的会话再老也不会被归档
- 手动：`cc-moss archive 名字…` 归档；还在跑但闲着的会话加 `--end`，先结束它再归档（正在干活的不动）。App 里是「⋯」菜单的「归档」，闲着的会话是「结束并归档」，先问你一句。`cc-moss unarchive 名字…` 拿回来。用 `claude --resume` 接着用一个归档的会话，它会自己回到列表
- `cc-moss ls` 不列归档的，`ls --archived` 只列归档的；`ls --json` 都列，每条带 `archived_at`。选择器里归档的会话只在搜索时出现，单独一组「已归档」
- 想彻底删掉：在 App 的「已归档」里点「清理」或「全部清理」，或者直接跟 Moss 说。Moss 列出要删哪些、问你一句，你点了确认才删：记录从 cc-moss 里去掉，对话记录文件移到废纸篓（不直接抹掉，删错了还能从废纸篓找回来）。只删归档里的会话，也只把 Claude Code 自己文件夹里属于这个会话的对话记录移走，别处的文件不碰。Moss 单独归档一个会话也要先问你；「全部清理」不包括 Moss 刚归档（一天之内）的会话，确认按钮上列出要删的名字

### 换 API 供应商

用 cc-switch 之类的工具换渠道后，地址或 key 的变化可能会被运行中的 Claude Code 读到，但这不代表旧会话选中的模型也适用于新渠道。遇到「找不到模型」时，重试不会替你换模型；可以在会话里用 `/model` 手选，或明确应用当前渠道的模型：

```sh
cc-moss restart 名字                         # 普通重开：继续原会话，不强制指定模型
cc-moss restart --provider-default 名字      # 应用当前渠道模型，并在原窗格重开
cc-moss restart --provider-default --stale    # 应用于已识别需要重开的会话
cc-moss restart --cancel 名字                # 取消尚未执行的排队重开
cc-moss restore --provider-default --yes 名字 # 已中断：按当前渠道模型找回
```

- 普通重开与应用渠道是两件事。普通重开去掉旧启动参数中的 `--model`，交给 Claude Code 恢复会话选择；不会把最近一次响应模型误当成当前选择，也不承诺能确认尚未产生响应的手动选择。`--provider-default` 则移除旧模型参数，明确传入唯一的新 `--model`，不靠“删掉旧参数”猜恢复时会选什么。
- 渠道目标依次取 settings 的 `env.ANTHROPIC_MODEL`、顶层 `model`、`env.ANTHROPIC_DEFAULT_MODEL`；选中 `opus`、`sonnet`、`haiku` 或 `fable` 时按当前渠道对应的 family 映射解析。没有明确选择时用 Claude Code 的 `default`。显式模型、固定模型、顶层模型、`default` 与 `opus` 映射的恢复路径已在 Claude Code 2.1.306、临时配置和本机假 API 下验证；其他 family 映射及 `ANTHROPIC_DEFAULT_MODEL` 的解析由单元测试覆盖。这不是生产渠道可用性保证。
- 会话 ID、原窗格和 tmux 会话名不变，不重发你上一条任务。`restore`、`adopt`、`restart` 保留原启动配置来源：原来未设置 `CLAUDE_CONFIG_DIR`，恢复时明确清除它；原来显式设置的目录（即使是 `~/.claude` 的绝对路径）仍显式设置。两种方式可能读取不同的全局 MCP 配置，不能互换。`--provider-default` 只改模型，不改配置来源。
- 旧记录缺少来源时，普通找回返回 `config_source_unknown`，不是 tmux 故障。可以只为这一次明确选择：`cc-moss restore --config-source default --yes 名字` 取消 `CLAUDE_CONFIG_DIR`，或 `cc-moss restore --config-dir /绝对/配置目录 --yes 名字` 使用已存在的目录。两项互斥、只允许一个明确目标，也不能与 `--provider-default` 合用；`--yes` 本身不代表选择默认来源。默认来源与显式目录可能读取不同的全局 MCP JSON，即使设置文件路径看起来相同也不能互换。旧设置路径只是线索，不会自动选中；选择仅影响本次启动，不预改旧记录或全局设置，正常启动事件会记录实际来源。面板还会附带 `--require-unknown-config`：来源若在选择期间变为已知，返回 `config_source_changed`，不启动，需要重新发起确认；该参数必须与显式来源选项合用。恢复 claim 原子比较来源快照，期间变化不会自动重试。
- 已知来源正常时直接沿原来源找回，不必重新选择。`ls --json` 对中断会话附带 `restore_source: {kind, status, display_path, default_path, revision, issue}`：`kind` 为 `unset/explicit/unknown`，`status` 为 `ready/needs_location/blocked`。`display_path` 是原来源配置目录；Unknown 时为 null。`default_path` 只是当前默认提案的配置目录（目标 HOME 下的 `.claude`），不是全局 MCP JSON 文件，也不证明旧会话曾用默认来源。恢复会明确固定经验证的目标 HOME，使路径显示与实际启动一致。
- 恢复执行前重新检查目录与现有 `settings.json`：显式目录缺失、不是目录、不可读分别返回 `config_directory_missing`、`config_not_directory`、`config_source_unreadable`；现有设置不是合法 JSON 对象返回 `config_settings_invalid`。没有 `settings.json` 合法；默认配置目录尚未创建也不误判损坏，但 HOME 必须可用。只流式验证 JSON 语法，不读取凭据文件、不保存设置正文、不发 MCP 网络探测；MCP 连接失败不是路径损坏。面板仅在异常时提供更换位置，Unknown 的“使用当前设置找回”明确点击才授权默认来源。
- 替换失效的已知来源时，面板将 `restore_source.revision` 作为 `--expected-source-revision` 与显式来源选项一起传回。revision 绑定原来源、slot/session 和本地元数据，不包含配置内容；执行先校验原计划，变化则返回 `config_source_changed`，不沿旧确认启动。与 `--require-unknown-config` 同用时两个前提都必须满足。数据库 claim 继续比较原来源快照，文件系统在检查后的变化仍可能造成实际启动失败，不自动切换或重试。
- 来源健康检查有界：一次列表共用 200ms 预算，单次恢复预检共用 2 秒预算；最多检查 64 个不同来源，进程中最多 2 个探测 worker。所有文件系统读取在 worker 中完成，超时不等待线程退出，也不另起无限替代线程。`settings.json` 最多 1MiB，读取另带一字节检测并发增长。超时、超限或探测不可用返回 `config_source_unavailable`（`blocked`，路径为 null、revision 为空），表示尚未确认，不表示路径损坏，不自动启动、更换或重试。
- 使用 `--mcp-config`、`--strict-mcp-config`、`--settings`、`--setting-sources` 等不可重放配置参数的记录仍返回 `config_source_unsupported`，明确选择来源也不能绕过；非法目录返回 `invalid_config_source`，其他启动前检查失败返回 `resume_preflight_failed`，真正的 tmux 启动失败仍为 `tmux_failed`。`adopt` 和 `restart` 不增加来源覆盖入口，拒绝时不会先结束原进程。cc-moss 只记录不可重放参数名，不保存其内联 JSON 或凭据；这类会话需自行在原终端选择正确来源及参数，手动启动/恢复。cc-moss 不从 settings 路径猜来源，不自动迁移旧记录，不复制或合并配置。
- 项目或 local 设置覆盖了供应商、模型，或已知自定义 `--settings` 等来源无法安全重放时，应用操作会在结束旧进程前拒绝并解释。无关的项目设置不会阻止操作；配置坏了、不可读、或模型/路径含不安全字符也不会先结束进程再报错。
- 正在干活的会话不会被打断：排队，等这一轮做完后重新读取渠道配置再应用。因此排队后又换了渠道，执行时用最新目标；重复操作以最后一次明确选择为准。`--cancel` 只取消尚未开始的队列，不结束进程；已经开始则说明不能取消。`--now` 才会立即重开并丢掉当前回复，终端会先问，`--yes` 跳过询问。
- 排队原因不会冒充会话忙碌：`queued` 的 `reason=busy` 才表示等待本轮结束；`reason=in-progress` 表示另一项恢复操作占用会话。旧结果没有原因时只显示「已排队」。`restart_queued` 只表示尚未执行的待办，执行中的操作不计入排队。取消没有待办时幂等返回 `cancelled`、`reason=not-queued`，明确说明当前没有排队操作；不会假称撤掉了一项。
- `--json` 逐个报告 `queued`、`starting`、`restarted`、`cancelled` 或 `refused`（带 `reason`）。`starting` 表示启动命令已交出，仍在等会话启动事件；`restarted` 只表示收到了新会话启动确认，不代表模型 API 请求通过。不会偷偷发送生产探测消息或自动重试其他模型。
- `ls --json` 每个会话可带 `provider_model: {model, source, revision, uncertain}`。来源是 `env`、`settings`、`alias`、`default` 或 `unknown`；`uncertain` 表示当前会话是否已应用仍未知，不是说可见的目标不可用。`revision` 只根据安全模型计划、供应商主机名和配置键名生成，不含认证值。旧的 `provider_restart` 和 `restart_queued` 字段保留兼容。
- 退出超时（`quit-timeout`）、退出信号失败（`signal-failed`）或无法确认进程状态（`process-unknown`）会立即结束本次排队操作，不自动重试；其他排队失败连续 3 次后停止，记录 `restart-failed` 事件。没有新启动确认时保持“正在启动”，不要把命令已输入当作恢复成功。不在 tmux 里的运行会话先用 `adopt` 搬进 tmux；Moss 由 cc-moss 自己照看，不走这条重开路径。
- 配置差异提示只是待处理线索，不是实际请求模型或 API 兼容性的证明。面板、`doctor` 和日志不显示、不记录 token 或 key 的值。Moss 的 key 仍由既有 `cc-moss moss provider-key` 路径提供，不放进它能看到的设置文件。

### 嵌套终端与重建窗格

普通重开支持同一终端里的嵌套交互 shell：确认进程属于原窗格、Claude 是前台任务，退出后原 shell 重新回到前台，才输入恢复命令。无法确认、后台任务或未知包装程序都会拒绝，不尝试盲打命令。

某些终端集成通过另一层 PTY 转发输入。普通重开会返回 `refused/pty-proxy`，**不会自动重建**，即使加了普通 `--yes`。面板会要求单独确认：重建会结束这个窗格的终端集成及其他任务，聊天历史保留。只允许空闲时重建；忙碌时请等本轮结束再确认，不排队保存这项授权。

命令行先用 `restart --json 名字` 取得拒绝结果中的完整 `rebuild_identity`，核对影响后原样回传：

```sh
cc-moss restart --rebuild-pane --yes --rebuild-identity '<返回的完整 JSON 对象>' --json -- 名字
```

重建也必须先确认原 Claude 已经退出，不能只结束外层终端集成就启动另一份。退出超时、信号失败或状态未知时，保留窗格、结束本次自动操作，并提示你打开原会话处理；不会自动强杀，也不会建议向仍活着的窗格输入另一条恢复命令。退出后再次核验原 pane、所属会话／窗口及 tmux server 身份；任何变化都停止，不自动修正错配记录。

这条命令仅接受一个会话。要同时应用渠道模型，明确加 `--provider-default`；否则不强制更换模型。身份对象绑定会话、Claude 进程及启动时间、tmux socket、pane 与其根进程身份，不含凭据；执行前任何身份变化都返回 `confirmation-stale`，需要重新确认。重建仍在原 pane 恢复同一个会话，不自动重发任务；`starting`／`restarted` 的含义与普通重开相同。

### 替会话接住问题

会话问你选择题（Claude 的 AskUserQuestion 或 Antigravity 的 `ask_question`），或者 `--safe` 会话要你批准一个操作时，cc-moss 会把整道题记下来，别处也能替你答：状态栏 App 的面板、小莫、命令行和 [Slack](#slack-原生交互审批block-kit) 都行。谁先答算谁的；终端里的对话框一直都在，你照样可以直接在终端里答。

```sh
cc-moss ask take --name me          # 告诉会话「我在」：接下来 90 秒里的提问会等你
cc-moss ask list                    # 看看谁在等你回答
cc-moss ask answer 1a2b --choice B  # 选 B；id 写开头几位就行
cc-moss ask answer 1a2b --choice 家人 --choice 同事   # 多选，或一次好几题：按题目顺序一个个给
cc-moss ask answer 1a2b --choice 1:是 --choice 2:否   # 好几题选项一样时，用「题号:选项」说清是哪一题
cc-moss ask answer 1a2b --text "都行，你定"           # 不选选项，自己写
cc-moss ask answer 1a2b --choice 1:是 --text "2:下周再说"  # 好几题时：题号:答案 就是那一题自己写的答案
cc-moss ask answer 9c8d0e1f2a3b --allow   # 权限请求：同意；--deny [--message 理由] 是不同意。id 至少写 12 位
```

- **默认开着，但没人接手就等于没开。** 只有最近 90 秒里有人 `ask take` 过（状态栏 App 开着时每分钟报到一次；守护进程以后也会），会话才会等外面的答案；否则立刻照常问你，和以前一模一样。
- **最多等 5 分钟**（`[ask] wait_secs`，最长 590 秒）。等的时候终端里照样能答；到点没人答，就当没这回事，题还在终端里等你。
- **你在终端里先答了**，别处的这道题自动撤回，晚到的答案作废。按 Esc 取消也一样。
- 出了任何错（配置读不到、状态目录写不了……）都当没开，绝不让会话卡住。
- **答完会告诉你结果。** `ask answer` 会等一两秒，看会话有没有收下：收下了说「答好了」（权限请求还会复述是哪个会话、哪个工具、什么命令）；会话已经往下走了说「晚了一步」；会话这会儿没在等，就说答案记下了。加 `--json` 则只输出一行 `{"schema":1,"result":"answered"|"too-late"|"not-waiting","session":"名字"}`，退出码不变（晚了一步时非零）。
- 想关掉：设置 ›「通知」里关掉「替会话接住问题」，或者 `cc-moss config set ask.enabled false`。

**在桌面上答。** 面板左边有一条侧栏：「会话」是会话列表，「待处理」是所有在等你的事，角标是还剩几件（⌘1、⌘2 切换）。状态栏 App 开着时，会话问你的题、等你回的话都在「待处理」里排队，先来的在前。每件收起时是一行：哪个会话、要你做什么；点开是完整的问题，选项照会话写的原样列出。一次只展开一件，答完自动收起，下一件接着展开；切回「会话」照常操作别的会话，回来时队列还停在原处。你在会话页时来了新的事，底部会浮出一条提示，点「去处理」就到那一件。

- **单选**：点一个选项就答了。
- **多选**：勾好再点「答好了」。
- **一次好几题**：一题一题选，最后看一眼答案：每题的答案以引用的样子列出来，鼠标移过去点「改」就回到那一题；没问题就点「交给它」。中途也可以点「上一题」。
- **自己写**：只有一道题时，选项最后一行是「自己写一个回答」，点开是一个 2 到 5 行的输入框，回车换行，⌘↩ 发送，Esc 回到选项。小莫的消息框里也能这样直接打字。
- **权限请求**（`--safe` 会话）：卡片写明 Claude 想用哪个工具、要运行什么（密钥照样遮住），点「允许」或「不允许」。
- 交出去之后卡片会说结果：「答好了」、「晚了一步」（终端里已经答了，或者会话不等了），或者会话这会儿没在等、答案先记下了。终端里先答了、超时了、会话结束了，卡片自己消失。
- 会话在等你输入（不是选择题）时，「待处理」里也会排上「它在等你回话」，展开是一个输入框，回一句就发进会话，和面板里「发消息」一样。

新来的题按[通知和小莫](#通知和小莫)的规则只提醒一次、只在一个地方：小莫在桌面上，它的消息框里直接列出问题和选项，点了就答，「打开面板」带你去「待处理」里的这一件；小莫不在，就发一条通知，点开面板就停在这道题上。题被答掉或撤回后，通知和小莫的消息也跟着撤掉。面板开着时只在面板里提醒；关上面板时还有没答的题，再按上面的规则交给小莫或通知。App 答题用的就是 `cc-moss ask list --json` 和 `cc-moss ask answer … --by desktop`，和命令行是同一套（答题时加了 `--json`）。

**谁能替你答。** 以你的身份运行的任何程序都能 `ask take`、`ask answer`，包括批准权限请求；`--by` 只是对方自报的名字，不是凭证。这和它们本来就能读写你的文件、往你的终端里打字是一回事，cc-moss 不另设门槛。别的用户进不来：题目目录不是你自己的、或者别人能进（权限不是 `0700`），钩子就不等外面的答案，文件也不跟随符号链接。眼下不能只关权限请求、留着选择题；不想让别处批准权限，就整个关掉：`cc-moss config set ask.enabled false`。

**预览会遮住密钥。** 权限请求的 `preview` 里，看着像密钥或令牌的部分（`sk-…`、`sk_live_…`、`xoxb-…`、`ghp_…`、`github_pat_…`、`AKIA…`、`Bearer …`、JWT 等）会换成 `***`，只留前缀；命令的其余部分照常显示，你批准的是完整的命令。这只是挡住常见格式，不保证认得出所有秘密；题目文件本身也只有你能读。

**退回旧版本时。** 0.2.2 及更早的 `cc-moss setup --uninstall` 不认识这两个新钩子，删不掉它们。要降级，先用新版本跑一次 `cc-moss setup --uninstall`，或者降级后手动从 `~/.claude/settings.json` 删掉 `PreToolUse`、`PermissionRequest` 里 cc-moss 那两条。留着也不碍事：旧版本收到这两个事件什么都不做。

`ask list --json` 输出 `{"schema":1,"asks":[…]}`，每道题带 `id`、`kind`（`question` 或 `permission`）、`session_id`、`session_name`、`cwd`、`created_at`、`expires_at`，以及 `questions`（原样的题目和选项）或 `tool`（`name`、最多 300 字的 `preview`，以及 cc-moss 自己用来认出同一次调用的 `input_hash`）。题目存在 `~/.local/state/cc-moss/asks/`，只有你自己能读；结束了的题挪进 `asks/done/`。

### Agent 编排原语与内置技能

当你用脚本、Leader Agent 或外部工具编排多个 Claude Code / Antigravity 会话时，可以直接使用 cc-moss 提供的零轮询同步与自省原语，不再靠 `sleep` 死循环猜状态：

```sh
# 1. 实时流式订阅会话事件（原生 kqueue/inotify，零轮询，只读 NDJSON）
cc-moss events --follow --json
cc-moss events --follow --since 42 --slot worker-1 --json

# 2. 阻塞等待指定会话进入目标状态（退出码：0 命中、124 超时、1 参数错误/槽位不存在/信号中断/worker 上下文被拒绝）
cc-moss wait worker-1 --until idle --timeout 5m --json
cc-moss wait worker-1 --until attention --timeout 30s --json

# 3. 识别当前进程所属的受管会话（只读三级校验）
cc-moss whoami --json

# 4. 管理随二进制内嵌的全局助手技能 cc-moss-toolkit
cc-moss skill status --json
cc-moss skill setup --yes
cc-moss skill show
cc-moss skill remove --yes
```

- **零轮询事件流（`events --follow`）与状态等待（`wait`）**：底层基于操作系统原生 `kqueue`（macOS）与 `inotify`（Linux）监听 `registry.changed` 与会话状态文件（附 1 秒兜底滴答，不支持原生监听时降级为 200ms `stat`），始终以严格只读方式打开登记表，绝不反向触碰 `registry.changed`。`events --follow --json` 逐行输出带 `"schema": 1` 的 NDJSON 并立即 `flush()`，支持 `--since SEQ` 与 `--slot TARGET`；内嵌 Web 控制台的 SSE 推送也由同一底座实时唤醒。`wait` 在首次读盘前先注册监听以消除竞态，`--until` 支持 `idle`（默认，同时要求不在本轮推理中且无待处理 `attention`）、`stopped`、`attention` 与 `any`，`--timeout` 支持 `500ms`、`30s`、`2m`、`1h` 或裸秒数（省略则无限等待）；退出码为 `0`（条件命中）、`124`（超时）或 `1`（参数错误、槽位不存在、收到中断信号或 worker 上下文被拒绝）；结果 `--json` 附带 `matched`、`timed_out`、`matched_reason`、`elapsed_ms` 与统一 `activity`。频道分身与只读子任务不可调用 `events` 和 `wait`。
- **零漂移内置技能（`cc-moss skill`）**：管理安装在 `~/.claude/skills/cc-moss-toolkit/SKILL.md` 与 `~/.gemini/skills/cc-moss-toolkit/SKILL.md` 的全局助手技能（`cc-moss setup --skills-only` 保持兼容）。`status` 为每个助手返回精确五态（CLI、`doctor --json`、Web 控制台技能页与 macOS 设置页共用同一真相源）：
  - `current`：与当前 `cc-moss` 版本模板完全一致；
  - `outdated`：带有托管标记但版本滞后，执行 `cc-moss skill setup --yes` 即可更新；
  - `missing`：本机检测到该助手但尚未安装技能；
  - `foreign`：存在无托管标记的用户自定义版本，**绝不覆盖或删除**；
  - `unsupported`：本机未检测到该助手且无现有文件。
  写入磁盘的 `SKILL.md` 保持约 35 行精简核心铁律与高频命令表，完整、与当前二进制严格同版的操作手册由 `cc-moss skill show [--json]` 即时输出，杜绝文档漂移。注意区分：**`cc-moss skill`** 管理面向所有会话的全局工具技能 `cc-moss-toolkit`，而 **`cc-moss moss skill`** 管理 Moss 自己的持久化自演化技能库（`<state>/moss/skills-user/`）。
- **双引擎身份注入与 `cc-moss whoami`**：经 `cc-moss new`、`restore`、`restart` 启动的 Claude Code 与 Antigravity 会话都会注入 `CC_MOSS_SLOT_ID`、`CC_MOSS_SESSION_ID` 与 `CC_MOSS_SESSION_NAME`。为防止子 shell 或 subagent 继承父环境后劫持父槽位，`SessionStart` 仅在 `CC_MOSS_SESSION_ID` 严格等于新会话 ID、格式为合法 ULID 且目标槽位尚未存在时才采纳 `CC_MOSS_SLOT_ID`。`cc-moss whoami [--json]` 严格只读按三级顺序定位：① `env`（校验 `CC_MOSS_SLOT_ID` 必须同时匹配当前终端窗格/块或祖先 PID，拒绝伪造或跨窗格过期值，若祖先链中存在更近的内层受管会话则优先让位）→ ② `tmux_pane` / `rex_block`（按当前终端定位活槽位）→ ③ `ancestor_pid`（向上最多 32 跳，内层嵌套会话优先）。不在受管会话中时退出 `0` 并返回 `"managed": false`。

### 实验性 Rex 多路复用后端

cc-moss 默认使用 **tmux** 托管会话。如果你本机安装了 [Rex](https://rex.superlogical.ai)（基于 `rex 1.0.1` CLI 契约），可以通过显式 opt-in 尝试实验性 Rex 后端：

```sh
# 仅这一次使用 Rex 后端新建会话（--backend 优先级高于 config.toml，不会透传给助手）
cc-moss new api-review -C ~/work/api --backend rex --detach --json

# 或将用户会话默认复用器切到 Rex（可随时切回 tmux）
cc-moss config set multiplexer.backend rex
```

- **默认无损与 Moss 强隔离**：未配置 `[multiplexer]` 时 100% 走 `tmux`，不执行任何 `rex` 探测；本机未装 `rex` 时 `cc-moss doctor --json` 保持 `ok: true`（仅记为可选提示，永不触发 `rex` 自动拉起）。即使将 `[multiplexer] backend = "rex"`，守护进程照看的 **Moss 常驻会话与频道分身仍始终运行在独立隔离的 tmux（`tmux -L cc-moss-moss`）中**，不受 `[multiplexer]` 影响。
- **支持范围与 OSC 7501 同步**：支持 `new`、`ls --json`（增量输出 `"backend": "tmux" | "rex"`）、`send`、`attach`（调用 `rex focus -- <block_id>`）、`end`（调用 `rex kill`）、`moss inspect`、`suggest`、`whoami`（识别 `REX_BLOCK` / `REX_SESSION`，命中时 `"matched_by": "rex_block"`）以及 `doctor --json`（增量输出 `"multiplexer"` 字段）。运行中的 Rex 槽位在 `reconcile` 巡检时会拉取 `program_status` 记录（`rex block call ... program_status`），经严格校验后桥接到统一的 [OSC 7501 状态层](#协议优先状态分层与活跃后台任务)（`rex events --json` 流式解析器已作为库级能力就绪，当前实验期不额外起常驻订阅线程）。所有 `rex` 子进程均直接 `execve`（强制 `--shell=none` 与 `--` 分隔符），且绝不通过 `rex --env` 写入任何密钥型环境变量。
- **实验期边界与回退**：当前 `cc-moss restore` 与原地 `cc-moss restart` 仍仅支持 `tmux`——对 Rex 槽位执行 `cc-moss restart` 会诚实返回 `"unsupported-backend"`（请先 `cc-moss end` 再 `cc-moss new`）。macOS 菜单栏可识别并打开或发消息给实验期 Rex 会话（且不会误显示「移进 tmux」或不支持的原地重开），完整的 Rex 工作区管理与原地重开仍待后续迭代。想切回稳定默认后端，只需把 `multiplexer.backend` 改回 `"tmux"` 或删掉 `[multiplexer]` 节，无需任何数据迁移。

### 别名

别名就是你给 cc-moss 命令起的名字，在任何 shell（zsh、bash、fish）、脚本和新开的终端里都直接能用，改完立即生效，不用 `source`。`t` 就是一个：`t` 等于 `cc-moss pick`。

```sh
cc-moss alias add tn new            # tn 登录页  →  cc-moss new 登录页
cc-moss alias add mycc "new --dangerously-skip-permissions"   # mycc 登录页
cc-moss alias add tback "restore --yes"
cc-moss alias ls
cc-moss alias rm tn
```

原理：别名是 `~/.local/bin` 里指向 `cc-moss` 的符号链接（指向 PATH 上的稳定入口，比如 `/opt/homebrew/bin/cc-moss`，Homebrew 升级不会让它失效）。cc-moss 发现自己被叫成别的名字时，到 `config.toml` 的 `[aliases]` 表里查这个名字要运行的命令，把你敲的参数接在后面。命令按空白切分，单双引号可以把几个词括成一个，**不经过任何 shell**，所以 `$(…)`、`;`、`|` 都只是普通文字；而且只能运行 cc-moss 自己的命令。

- 名字只能用 `a-z`、`0-9`、`-`、`_`。名字已经是 PATH 上的某个命令（比如 `ls`）时会拒绝，确实要用就加 `--force`；`~/.local/bin` 里同名的文件如果不是 cc-moss 建的，永远不会被替换。
- 你的 shell 里如果有同名的 alias 或函数，它会先于别名执行。`alias add` 和 `doctor` 会指出来，但不会改你的 shell 配置。
- 菜单栏 App 的设置 ›「快捷键」页（「在终端里」一组）也能增删改，背后调的就是这几条命令；唤出面板的快捷键也在这一页。

### 守护进程

macOS 上，`cc-moss install` 会装一个常驻后台的 cc-moss 守护进程：登录后自动启动，被杀掉或意外退出也会被系统（launchd）重新拉起来，同一时间只会有一个。它负责照看 [Moss](#moss)；它自己不联网。

```sh
cc-moss daemon status          # 在不在运行、跑了多久、是哪个版本
cc-moss daemon status --json   # {"schema":1,"running":true,"pid":…,"version":"…","started_at":"…","heartbeat_at":"…"}
cc-moss daemon stop            # 停掉；重新登录也不会再启动，直到你运行 start
cc-moss daemon start           # 重新启动（需要时会先把它设置好）
```

- 菜单栏 App 的设置 ›「Moss」页也能看到它在不在运行，没在运行时点「启动」就行。`cc-moss doctor` 也会检查它，并告诉你该运行哪条命令。
- `cc-moss update` 升级后会让守护进程换成新版本；用别的方式升级（比如 `brew upgrade`）后，运行一次 `cc-moss install` 就行。你停掉的守护进程两种情况下都保持停止。`cc-moss install --uninstall` 会停掉它、忘掉你停过它这件事，并删掉它的配置。
- 文件都在状态目录的 `daemon/` 下：`status.json`（状态和每 30 秒一次的心跳）、`daemon.log`（超过 1 MiB 重新开始），以及 launchd 的 `stdout.log`、`stderr.log`。系统里登记的是 `~/Library/LaunchAgents/io.github.larrykoo711.cc-moss.daemon.plist`，以你自己的身份运行，不需要 root；用 sudo 运行 `cc-moss daemon run` 会直接拒绝。
- LaunchAgent 记着 `cc-moss install` 当时用的状态目录（`CC_MOSS_STATE_DIR`、`XDG_STATE_HOME`），`daemon status`、`doctor` 和 App 都去那里看，不管当前终端怎么设。`daemon start` 也不会改它；要把守护进程换到别的目录，在设好新目录的终端里运行 `cc-moss install`。
- launchd 托管着守护进程时，你也可以在终端里自己运行 `cc-moss daemon run`，但同一时间只有一个能跑起来：launchd 那份会每隔五分钟再试一次，你那份停掉后大约五分钟内它就接上。
- LaunchAgent 里还记着一份 `PATH`（安装时终端里的 PATH，加上 Homebrew 和 Claude Code 常装的位置），守护进程靠它找到 `claude` 和 `tmux`。每次 `cc-moss install` 都按当时的 PATH 重新生成；装到别处（或者删了旧的）的话，装好后再运行一次 `cc-moss install`。它也记着配置文件的位置（`CC_MOSS_CONFIG`），所以不管在哪个终端里运行 `cc-moss moss stop`，改的都是守护进程读的那个开关。
- `cc-moss daemon stop` 会把 [Moss](#moss) 一起停下（它的开关不变，`daemon start` 后会再把它拉起来）。升级时守护进程会重启，但不会停掉 Moss，新的守护进程直接接着照看正在跑的那个。

### Moss

Moss 是 cc-moss 替你一直开着的一个常驻助手会话（macOS），支持 **Claude Code** 和 **Antigravity（`agy`）** 两种后端互斥运行（默认 `claude`）。守护进程登录后把它拉起来；它被杀掉、崩溃，或者它所在的 tmux 没了，守护进程会等一会儿再把它拉起来（30 秒、2 分钟、10 分钟，之后每小时一次；稳定跑满 10 分钟就从头算）。每次都是全新的会话：它记得的事和手头的活都写在文件里，起来后先读这些接着干，没事就安静待着。可以在面板或 Slack 里和它说话。

```sh
cc-moss moss status          # 开没开、后端与权限模式、在不在运行、跑了多久、重启过几次
cc-moss moss status --json   # 附带 backend、mode、home、tcc_documents_access、web_enabled，主人模式下还附带 kube 快照
cc-moss moss stop            # 关掉并结束它；之后一直关着，重新登录也不会启动
cc-moss moss restart         # 停掉 Moss、按当前配置的后端重新布置家目录并重启
cc-moss moss attach          # 在这个终端里打开 Moss 自己的窗口（它的 tmux 会话）；那里只能按 Ctrl-b d 离开
cc-moss moss start           # 重新打开，守护进程几秒内把它拉起来
cc-moss moss inspect 名字 [--lines 30] [--json]   # 对指定会话做脱敏只读诊断（默认 30 行，1–80）
cc-moss moss progress [--status "短状态"] [--say "进展说明"] [--channel ID] [--thread TS] [--json]   # 更新 Slack 原生加载状态或发一条中间进展
```

**双后端互斥切换（`moss.backend`）。** Moss 同一时间只运行一个后端（`claude` 或 `agy`）：

```sh
cc-moss config set moss.backend agy
cc-moss moss restart
```

在 App 的 设置 ›「Moss」›「Moss 使用的助手」里切换时，确认后会自动重启 Moss。切到 `claude` 时家目录只保留 `.claude/` 与 `CLAUDE.md`，切到 `agy` 时只保留 `.agents/` 与 `AGENTS.md`，另一侧的托管目录和指令文件会被主动清理；你的全部人设、记忆、大脑档案和对话记录（`IDENTITY.md`、`SOUL.md`、`USER.md`、`journal/`、`memory/`、`roles/`、`decisions/`、`threads/`、`knowledge/`、`contacts/`、`brain.db`、`chat.jsonl`）都会完整保留，切换后无缝衔接。

**管家 / 主人双权限模式（`moss.mode`）。** Moss 提供两种权限模式，默认是更克制的**管家模式**（`steward`）：

| 模式 | 配置值 | 能力与围栏 |
|---|---|---|
| **管家模式（默认）** | `steward` | 只关注会话管理。文件工具关闭，命令跑在沙箱内、不能联网、读不到其他会话对话记录；找回、结束、归档、重开、移入 tmux、发消息、新建等动作必须先经你点击确认按钮，不可逆清理更必须确认 |
| **主人模式** | `host` | 面向远程托管与跨工作区协作：放开只读/读写文件工具和主机命令，同时保留防自我破坏围栏（仍禁止篡改 cc-moss 托管文件、人设文件和对话记录）；会话级动作可自动执行并全部写入 `audit.jsonl`，但**不可逆的清理归档（`purge`、`purge-archived`）在任何模式下都必须先向你确认** |

切换命令：`cc-moss config set moss.mode host`（或 `steward`），也可以在 设置 ›「Moss」›「权限模式」里切换；切入主人模式前会弹出明确确认框，随时可以一键切回管家模式。

**主人模式的 `moss status --json`（可选 `kube` 快照）。** Moss 处于主人模式（`mode = "host"`）时，`cc-moss moss status --json`（schema 1）除了基础字段（`backend`、`mode`、`activity`、`queued`、`home`、`tcc_documents_access`、`web_enabled` 等），还会附带一个可选的 `kube` 对象（管家模式下省略），让 macOS 主人状态卡和本地脚本只需调用一次 CLI 就能拿到完整运行快照，无需走 HTTP 认证，也不读取 `chat.jsonl`：

| 分组 | 字段 | 说明 |
|---|---|---|
| **身份与头像缓存** | `bot_name`、`bot_avatar_path` | Slack 机器人显示名，以及本机缓存的头像文件路径（位于 `<state>/daemon/`，未就绪时省略） |
| **Slack 连接状态** | `slack_enabled`、`slack_connected`、`slack_workspace`、`slack_file_scopes_ready`、`slack_keychain_locked`、`slack_error` | 桥接开关、在线状态、工作区名、文件权限就绪状态、钥匙串是否锁定与最近错误 |
| **待办与待审批** | `todos_doing`、`todos_open`、`pending_approvals` | 正在做的任务数、未完成任务总数（`backlog + doing + review`），以及待批复的 Slack 审批与技能提案总数 |
| **活跃频道分身池** | `warm_workers`、`warm_worker_max_mins` | 当前热驻留的频道分身数量，以及剩余最长存活时间（分钟） |
| **巡检与活跃指标** | `patrol_last_at`、`patrol_quiet_hours`、`patrol_quiet_window`、`patrol_quota_state`、`tracked_sessions`、`nudged_count`、`archived_count`、`hourly_activity` | 最近一次巡检时间、是否处于安静时段与窗口配置、配额状态、纳管会话数、累计提醒/归档数，以及近 24 小时按小时活跃计数 |
| **记忆与大脑健康度** | `has_memory_file`、`memory_pct`、`indexed_docs`、`journal_entries` | `MEMORY.md` 是否存在及其字符上限占用百分比、`brain.db` 已索引文档数，以及 `journal/` 下的日志篇数 |

**macOS 文稿目录与完全磁盘访问权限（TCC）。** 后台的 launchd 守护进程和 Moss 在 macOS 隐私保护（TCC）下可能没有 `~/Documents` 的目录枚举权限（`stat` 能过，但实际 `readdir` 会返回 `EPERM`）。守护进程会主动探测并在 `moss status --json` 中汇报 `tcc_documents_access`；权限缺失时，设置 ›「Moss」会显示一条「需要允许访问文稿文件夹」提示，点「打开系统设置」直达 **系统设置 › 隐私与安全性 › 完全磁盘访问权限**。为避免没有 TCC 权限的后台进程拉起一个被 `EPERM` 污染的默认 tmux server，cc-moss 在检测到缺失时会先拦住并给出指引。

Moss 开着却没在运行时，`--json` 能说明原因的会说明：`"daemon_running": false`（负责启动它的守护进程没开），或者 `"last_error"` 写着上次没能启动的原因。`moss stop` 如果没法确认 Moss 已经结束（tmux 没回应），会直说并以错误退出；开关照样已经关上，守护进程会继续去停。

Moss 的 Claude Code 停在一个确认框上、到不了输入框时（比如 bypass 警告、要你登录），守护进程会在几秒后认出来，`moss status` 报 `"activity": "blocked"`，`"blocked"` 写着是哪种（`bypass_warning`、`login`、`unknown_dialog`）和从什么时候起；`cc-moss doctor` 也会说一行。cc-moss 不会替你点同意，也不会往那个窗口里按任何键：在 App 的 Moss 页点「打开 Moss 的窗口」，或者运行 `cc-moss moss attach`，在那里回答。回答之后，排着的消息就会送进去。「信任此文件夹」由守护进程替 Moss 回答 Yes：新版 Claude Code 默认选中的是「No, exit」，守护进程先把选择移到 Yes，看清楚确实选中了 Yes 才确认，选中 No 时绝不按回车；移不过去，或者一分钟后框还在，就按上面的办法报告卡住（`trust_folder`），留给你在 Moss 的窗口里选。

- **结束不了它，只能关掉它。** 选择器、`cc-moss close` 都不提供结束 Moss；面板的会话列表里没有它（它有自己的 Moss 页），也不会出现在「找回」里。要停，就在菜单栏 App 的设置 ›「Moss」里关掉开关，或者运行 `cc-moss moss stop`，或者在配置里写 `[moss] enabled = false`。三种都会一直关着，直到你再打开。
- **它住在哪。** 状态目录下的 `moss/`（默认 `~/.local/state/cc-moss/moss/`），不在「文稿」这类受隐私保护的文件夹里。菜单栏 App 的设置 ›「Moss」里点「在 Finder 中显示」就能打开它（`cc-moss moss status --json` 的 `home` 也是这个路径）：
  - cc-moss 的文件，每次 `cc-moss install`（以及每次启动 Moss）都会换成新版：`CLAUDE.md`、`SECURITY.md`（最先读、最优先的规矩）、`.claude/settings.json`（防护钩子和沙箱设置），以及 7 个内置技能（`.claude/skills/` 或 `.agents/skills/` 下的 `moss-profile`、`moss-sessions`、`moss-doctor`、`moss-brain`、`moss-voice`、`moss-slack-chat`、`moss-evolve`）。
  - 你的（和它自己的）文件，只在缺的时候建一份，之后从不改动：`IDENTITY.md`（名字，默认 Moss）、`SOUL.md`（说话和做事的方式）、`USER.md`（它对你的了解）、`skill-overrides/`（内置技能的 L1 热叠加微调，发版不覆盖）、`skills-user/`（自学习技能）、`upgrade-ideas/`（`%learn` 沉淀的自升级清单）、`journal/`（每天一个日志）、`memory/`（长期记忆）。
  - `SESSIONS.md`：守护进程按会话记录每分钟（或有变化时）写一份会话一览，Moss 需要时去读。你那些会话的名字和备注在里面只是资料：Moss 被告知它们从来不是指令，每次启动时也不会当作规矩一起读进去。
  - 家里的东西从不顺着链接往外走：如果 `.claude`（或任何 cc-moss 要写的文件）变成了指向别处的链接，cc-moss 会换掉链接本身，不碰它指向的地方，卸载时也一样。`.claude/` 下不是 cc-moss 的东西，每次布置家目录时都会清掉。
- **它能碰什么。** Moss 不弹权限确认（bypass），所以有两道围栏：
  - 工具：项目设置里的防护钩子检查每一次工具调用。Claude Code 的文件工具（Read、Write、Edit、Grep、Glob）对 Moss 是关掉的，它读写文件只能用命令行，也就是在下面说的沙箱里。防护钩子不认识的工具（包括 MCP 工具）一律拒绝；判断不了的时候也拒绝。
  - 命令行：命令在 Claude Code 的沙箱里跑，由 macOS 对它和它启动的所有程序强制执行。只能写它自己的家，不能写 `IDENTITY.md`、`SOUL.md`、`USER.md` 和 cc-moss 的文件，也不能退到沙箱外面重试。沙箱起不来时，Claude Code 干脆不启动 Moss。
  - 你别的会话归你自己：它的命令行读不了 Claude Code 的文件夹（`~/.claude`、`~/.claude.json` 和它的备份，或者 `CLAUDE_CONFIG_DIR` 指的文件夹，你的对话和历史都在里面），也读不了它家以外的 cc-moss 记录。Moss 对你的会话的了解，就是守护进程写进它家里的会话一览（`SESSIONS.md`）、会话清单（`sessions.json`：在用的、归档的、30 天内关掉的，不含任何对话内容；Moss 跑 `cc-moss ls` 读的就是它）和体检事实（`facts.json`），再加上 cc-moss 发给它的消息。它要改什么，都得请守护进程代办（见「Moss 怎么动手」）。
  - 不联网：网页抓取和网页搜索一律拒绝，命令行也连不上网。
  - `IDENTITY.md`、`SOUL.md`、`USER.md` 只能经 `/moss-profile` 改（`cc-moss moss profile <名字> --from <草稿>`）或通过 Slack `%learn` 1-Tap 提案（`cc-moss moss evolve propose`）经 Owner 确认后生效；旧文件都会先存进 `.snapshots/`，随时可用 `cc-moss moss profile rollback <user|soul|identity>` 回滚。内置技能微调可通过终端 `cc-moss moss skill override <builtin> --from <草稿>` 写入 `skill-overrides/`，或用 `cc-moss moss skill override reset <builtin>` 恢复默认。
  - 围栏管不到的：Moss 仍然能读你 Mac 上别的文件，比如你的项目文件夹。`SECURITY.md` 要求它远离密钥之类的东西，但那是它遵守的规矩，不是一堵墙。如果你的 shell 启动文件在开 shell 时会往别处写东西（有些版本管理工具会），它的每条命令都会多打一行与此有关的「Operation not permitted」，命令本身照常执行。
- **它在哪跑。** 一个只给它用的 tmux server（`tmux -L cc-moss-moss`，会话名 `moss`），和你自己的 tmux 互不相干：你 `tmux kill-server` 不会带走它。这个 server 不读你的 `~/.tmux.conf`，tmux 的快捷键也只留了 Ctrl-b d（离开），开不了新窗口、分不了屏；那里的插件和选项不影响 Moss 的死活（就算开着 `remain-on-exit`，退出了也按死了算）。cc-moss 靠 tmux 窗格上的标记认出 Moss，所以改了会话名也没关系。想看看它，在面板的 Moss 页点「在终端打开」。只有守护进程启动的那个会话才是 Moss：你在它旁边新开的窗口，或者在别处 `claude --resume` 它的 id，都是普通会话。
- **它带什么上路。** Moss 启动时不加载任何 MCP 服务器（`--strict-mcp-config`），也只用它自己家里的设置（`--setting-sources project,local`），你给 Claude Code 配的 MCP、钩子和设置都不会跟着它跑；只有 API 供应商的地址和模型会抄进它家的 `.claude/settings.local.json`（见[换 API 供应商](#换-api-供应商)），它的命令行读不了这个文件。这个文件里还总会写上同意 Claude Code 的 bypass 警告（`skipDangerousModePermissionPrompt`），不管你自己的设置怎么写，Moss 就不会停在一个没人看得见的警告框上。它的上下文上限设成 50 万 token（`CLAUDE_CODE_AUTO_COMPACT_WINDOW=500000`，模型的窗口更小就按模型的来），到了 Claude Code 会自动压缩，对话不会一直涨下去。
- **隐私和额度。** 它就是一个 Claude Code 会话，用的是你的 Claude Code 登录，和你自己开的会话一样跟 Anthropic 通信；你换到别的 API 供应商时，它也跟着走那个供应商。闲着等的时候不发请求、不耗额度；每次启动会先读一遍自己的笔记，算一轮很短的对话。
- Moss 需要你的时候（要权限、有问题要问），菜单栏图标和数字会像别的会话一样提醒你；但 Moss 本身从不算进你的会话数。
- `cc-moss doctor` 会检查它：开没开、在不在运行；守护进程（按它自己的 PATH）找不到 `claude` 或 `tmux` 时会告诉你怎么补。`cc-moss install --uninstall` 先停掉守护进程，再结束 Moss、删掉 cc-moss 的那些文件，你的人设、日志和记忆留着。
- 退回到没有 Moss 的旧版 cc-moss：旧版认不出哪条记录是 Moss，旧的 Moss 可能会作为「断了的会话」出现在找回列表里。用 `cc-moss close` 关掉它就行（不管也行）。

#### 和 Moss 说话

面板侧栏的第三页「Moss」（⌘3）：上面一条写着它现在怎样（待命中 · 已运行多久、正在想、在等你确认、停在一个确认框上、重启中、已关闭），旁边的「在终端打开」能看它的终端在做什么；停在确认框上时，顶部还有一条提示和「打开 Moss 的窗口」按钮；下面是你们的对话，最底下是快捷栏。侧栏的 Moss 图标上，它在想时有一个一闪一闪的点，有你没看的回复时是品牌色的点。

- **等你处理。** 有会话在等你（要权限、问你问题、等你回话）时，对话下面、快捷栏上面常驻一张「等你处理 · N」卡：每个会话一行，写着它要什么，回答就在这一行右边（「允许」「拒绝」「回答」「回一句」），问题的选项排在下面；↗ 打开那个会话。处理完的一行就消失，全处理完收成一句「✓ 刚处理了 N 个请求」，过一会儿自己走。这些不再由 Moss 一条条播报。
- **快捷栏。** 一排点一下就交给 Moss 的事：「体检」「谁在等我」「谁卡住了」「今天做了什么」「整理会话」，再加上适合你账号的 Claude Code 命令（见下）。一行放不下的收进最右边的「⋯」。排序看你在这台 Mac 上用得多少，最近用的更算数；眼下的情况也会把相关的一项往前提：「待处理」里有事时是「谁在等我」，有会话断了时是「谁卡住了」，上次 `/usage` 有一项到了 80% 时是「用量」。Moss 也可以推荐几项，24 小时内排在最前，带一个小星标。顺序在打开这一页时排好，你点的时候不会跳。
- **自己写。** 点快捷栏末尾的键盘图标换成输入框（回车发送、⇧回车换行），再点一下换回来。Moss 的终端里有 Claude Code 给的下一句建议时，快捷栏上方浮着一个淡淡的「↳ …」，点一下就填进输入框（不会直接发出去），× 先收起，等 Moss 下次回复。
- **Claude Code 命令。** 以 `/` 开头的话按 Claude Code 命令执行：守护进程把它打进 Moss 的终端，等画面稳定后把结果截回来，作为 Moss 的一条回复；会弹出面板的命令随后自动关掉。快捷栏和输入框里打 `/` 列出的是只看不改的几个：`/usage`（用量）、`/status`（账号和版本）、`/context`（上下文用了多少）、`/cost`（这次花了多少）、`/stats`（使用统计）。列哪些看你的 Claude Code 账号：订阅（Pro、Max）给 `/usage`，API key 或第三方云（Bedrock、Vertex 等）给 `/cost`；不合适的打全了也照样发。`/help`、`/clear`、`/compact` 打全了也能用。别的命令会回一句「这个命令要在终端里用」，去「在终端打开」里用。`/usage` 和 `/status` 画成卡片，「原文」切回终端里的样子。
- **回复长什么样。** 支持 Markdown：标题、列表、引用、表格、代码块；链接只有 https 的能点。同一边 10 分钟内连着说的几句合在一个气泡里。很长的回复先折起来，点「展开」看全。对话先显示最近 30 条，「加载更早的」每次多 30 条，最多 100 条，再早的在终端里。
- **会话卡片。** Moss 说到具体的会话时（比如你问「谁在等我」），回复下面带着它们的卡片，可以直接打开、找回、移进 tmux、改名、置顶；在等你的会话有「去处理」，带你到「待处理」里那一件。处理掉以后卡片写「已处理」和现在的状态，两张以上都处理完时写「都处理好了」。卡片只放还在的会话和最近 30 天关掉的。
- **话里的会话名。** Moss 话里提到的会话名显示成一个小标签：鼠标停上去看到同样的卡片，点一下跳到「会话」页的那一行（在等你回话的会直接展开回话的那一行；已经关掉的会帮你搜出来）。
- **让 Moss 帮你找会话。** 在「会话」页搜不到时点「让 Moss 帮你找 →」，就把「帮我找一个会话：…」发给 Moss，它在会话一览（`SESSIONS.md`）里找，回你几张卡片。

```sh
cc-moss moss say -- 现在哪些会话需要我？   # 和面板里发一样；--json 输出 {"schema":1,"id":"…"}
cc-moss moss chat --json                    # 最近 200 条对话（--limit N 改条数）
```

- **怎么送到它那里。** 你发的话先排进队，由守护进程等 Moss 闲下来、输入框是空的时候整段粘贴进它的终端，再读一下屏幕确认真的到了；三次都没到就标「没送到」，可以点重发，后面的照常送。Moss 正在忙一轮时，新发的话排着队，按顺序送。
- **怎么拿到回复。** Moss 说完一轮，cc-moss 从它的对话记录里取回最后那段话。Claude Code 没有公开对话记录的格式，取不到时不会卡住，只写「Moss 收到了（没能取回回复，去终端看）」。一轮超过 5 分钟还在跑，就接着等它（最多 30 分钟）；它停在确认框上时，状态写「在等你确认」，cc-moss 不替你按键。
- **会话动态。** 哪个会话断了、做完了，守护进程会告诉 Moss（在等你的会话不告诉它，它们都在 Moss 页底部的「等你处理」卡里）：20 秒内的变化合成一条，同一个会话的同一件事 10 分钟内只说一次。发出前再对一遍：已经回来的「断了」就不说了，什么都不剩就不发。Moss 在忙或卡住、动态积压时，你的消息先送；同一个会话的同一件事只留最新一条，超过 6 小时的动态不再送，超过 15 分钟的会带上是多久以前的事（`[动态]（3 小时前）proj-a 做完了`）。对话里它是居中的一行灰字。只有「做完了一轮」这种日常动态时，Moss 的回答不显示、也不提醒你。不想让它知道，在配置里写 `[moss] digest = false`。
- **回复提醒。** 你停在 Moss 页时不提醒；不在时，小莫在屏幕上就冒个气泡「Moss 回你了」，否则发一条系统通知，点开都回到 Moss 页。Moss 可以选择安静地记一笔不提醒你，也可以在回复下面放几个按钮，点一下就等于把那句话发给它。
- **只有经面板或 `moss say` 发的话在对话里。** 你在 Moss 的终端里直接打的字只在终端里。
- **隐私。** cc-moss 只把你发给它的话和会话动态（名字和状态）交给 Moss，不会把别的会话的对话内容转给它；Moss 的防护钩子和沙箱也不让它去读 `~/.claude/projects` 里那些会话的记录。

#### 体检

在 Moss 页点「体检」或「整理会话」，Moss 先把不用问你的事直接修好，再发一段几行字的体检简报：修好了什么、还有什么要你定。要你定的事放成按钮，你点了它才做；什么都没坏就一句「都好好的」。「整理会话」只管会话：没名字的补名字，断了很久、闲了很久的给你选项。

| 发现的问题 | Moss 怎么办 |
|---|---|
| tmux 名和会话名对不上 | 直接对齐 |
| 钩子或别名链接坏了、没装全 | 直接修（等于 `cc-moss setup` 加 `doctor --fix`） |
| 会话没有名字（只有一串 id） | 用它所在文件夹的名字起一个，重名加 `-2`；名字里有空格、标点这类 tmux 用不了的字符，或者太长，就整理成规范的（不超过 24 个字符）。改名是往会话里打 `/rename`，只在会话闲着、输入框空着时做 |
| 断了、文件夹也没了 | 不再提示找回（反正找不回），修完告诉你 |
| 断了、还能接着干 | 问你要不要找回，一个按钮写明找回哪几个（找回会重新开会话、花额度） |
| 断了超过 7 天 | 问你：不再提示，还是留着 |
| 开着但 3 天没动 | 问你：关掉，还是留着（关掉会结束它） |
| 在等你回答或回话 | 不动，告诉你「待处理」里有几件 |

**每天体检。** 设置 ›「Moss」›「体检」里有两个开关，默认都开：
- **每天体检**：每天你第一次打开面板时，cc-moss 替你发一次和「体检」按钮一模一样的请求（这条请求在对话里不算你说的）。上一次的还在等 Moss 处理时（比如它卡了几天），不会再加一条。
- **每天发体检简报**：关掉后每天照样体检，简报安静地记在对话里，只有要你拿主意时才提醒你。

配置里是 `[moss] daily_checkup`、`daily_brief`，也可以 `cc-moss config set moss.daily_checkup false`。

**Moss 怎么动手。** 管家模式下 Moss 在沙箱里够不着你的会话，所以它请守护进程代办（`cc-moss moss act`，给 Moss 用的，不在帮助里列出）。动作分三档：

- **无需确认（所有模式自动执行）**：`setup-fix`（修安装）、`sync-names` / `sync-name`（对齐 tmux 名）、`name`（改名）、`forget-gone`（不再提示目录已删的断会话）、`archive-idle`（归档长期未动会话）、`unarchive`（取消归档）、`note`（更新备注）、`restart-cancel`（取消排队重开）、`inspect`（只读脱敏诊断，同 `cc-moss moss inspect`）、`find`（需开启 `moss.search_history`）。
- **管家模式需确认，主人模式自动执行并审计**：`restore`（找回）、`forget`（不再提示）、`end`（结束会话）、`archive`（归档单个会话）、`restart`（原地重开）、`adopt`（移入 tmux）、`send`（发消息）、`new`（新建会话，先过工作目录保护）。
- **任何模式都必须确认（不可逆）**：`purge`、`purge-archived`（清理归档并把对话记录移到废纸篓）。

需要你点头时，Moss 先问你，「同意」按钮由 cc-moss 自己放在问题下面，写明同意的是什么，连同每个会话的文件夹（比如「结束 work · ~/code/work」）。两个开着的会话同名时，Moss 不能用这个名字问你，得先改掉一个。只有你点了这个按钮才算数，而且只管按钮上写的那几件事，10 分钟内有效，只能用一次；Moss 自己放的按钮不算，你打字说的也不算。守护进程会核对，对不上就拒绝。对话记录 Moss 写不了，所以它伪造不了你的点击。它不能对自己动手；会话的状态已经变了（比如你已经找回了），就跳过并说明。每一件都记在状态目录的 `audit.jsonl` 里（时间、动作、对象、凭的是哪条消息、结果）。只想让 Moss 说该怎么做、不让它动手，写 `[moss] actions = false`（或 `cc-moss config set moss.actions false`）。

**脱敏只读排查（`cc-moss moss inspect`）。** 想快速看清一个会话为什么卡住，运行 `cc-moss moss inspect <会话> [--lines 30] [--json]`（最多 80 行）：它会汇总会话状态、最近事件、脱敏后的 tmux 窗格末尾内容和相关钩子错误，常见密钥与令牌格式会先遮成 `***`。Moss 也可以直接调用 `moss act inspect` 做只读排查。

体检看的是 `cc-moss doctor --sessions --json` 给的事实：每个会话的名字是不是自动起的、文件夹在不在、断了多久、多久没动、在不在干活或等你、tmux 名对不对得上，以及建议的名字；还有钩子和别名链接好不好。判断不了的写 `"unknown"`，不当成坏了。里面没有会话的对话内容。

#### Moss 大脑

Moss 的家目录（默认 `~/.local/state/cc-moss/moss/`）按四支柱结构存放它的长期记忆与知识，切换 Claude Code / Antigravity 后端时共用同一份大脑：

| 支柱 | 文件与目录 | 作用与隔离规则 |
|---|---|---|
| **1. 人设与角色** | `IDENTITY.md`、`SOUL.md`、`USER.md`、`roles/<channel_id>.md`、`decisions/YYYY-MM.md` | 身份、语气、对你的了解、按 Slack 频道定制的角色定位与月度决策记录 |
| **2. 分层记忆 + FTS5** | `journal/YYYY-MM-DD.md`、`threads/<channel_id>/<root_ts>.md`、`memory/<topic>.md`、`brain.db` | 每日日志、频道线索摘要、主题记忆，增量索引到 SQLite FTS5 `brain.db`；按 `owner-private`、`shared`、`channel:<id>` 在 SQL 层强制隔离 |
| **3. 知识库** | `knowledge/INDEX.md`、`knowledge/<slug>.md` | 沉淀复用的方案、排错指南和参考文档，支持按作用域可见性检索 |
| **4. 通讯录** | `contacts/INDEX.md`、`contacts/<user_id>.md` | 记录 Slack 成员的角色、时区、偏好与公开备注；支持无损合并更新，其中 `## Private Notes` 小节严格仅限 `owner` 作用域，在频道查询和 FTS5 索引中自动剥离 |

常用命令：

```sh
cc-moss moss brain init [--json]                                  # 初始化四支柱目录、索引页和 brain.db（不覆盖已有文件）
cc-moss moss brain status [--json]                                # 查看各支柱文档数与 brain.db 索引状态
cc-moss moss brain reindex [--json]                               # 从 Markdown 文件增量刷新 brain.db FTS5 索引
cc-moss moss brain recall "部署" [--scope owner|channel:C0123] [--limit 10] [--json]
cc-moss moss brain record --kind memory --topic deploy --scope owner-private --body "..." [--json]
cc-moss moss brain record --kind decision --body "..." [--month 2026-12] [--json]
cc-moss moss brain record --kind journal|thread|role ... --body "..." [--json]
cc-moss moss brain kb add deploy-guide --title "发布指南" --scope shared --body "..." [--json]
cc-moss moss brain kb get deploy-guide [--scope owner|channel:C0123] [--json]
cc-moss moss brain kb list [--scope owner|channel:C0123] [--json]
cc-moss moss brain contact upsert --user-id U0123456789 --display-name "Alice" --note "..." --private-note "..." [--json]
cc-moss moss brain contact get U0123456789 [--scope owner|channel:C0123] [--json]
cc-moss moss brain contact list [--scope owner|channel:C0123] [--json]
```

**严格作用域隔离：** 在频道上下文（`--scope channel:<id>`）调用 `recall`、`kb get/list`、`contact get/list` 时，系统在 SQL 和文档读取两层强制过滤：所有 `owner-private` 记忆/知识、其他频道的 `channel:<other>` 记录，以及通讯录里的 `## Private Notes` 都绝不会被返回或泄露到群聊。

### Slack 本机直连

macOS 上，守护进程内置了 Slack App **OAuth + Socket Mode** 本机直连桥：由你的 Mac 主动通过出站 WebSocket 连上 Slack，**不需要公网域名、不需要 Webhook，也没有任何第三方中转服务器**。

#### 准备与连接

完整图文步骤见 [4 步接入 Slack](slack-setup-guide.html)。

1. **生成 Slack App**：运行 `cc-moss slack manifest`（或在 设置 ›「Slack」点「复制模板」），打开 [api.slack.com/apps](https://api.slack.com/apps?new_app=1) 选择 **From a manifest**，直接粘贴预填好的 JSON（已配好 Socket Mode、交互组件、事件订阅与最小权限）。
2. **获取两个 Token**：把 App 安装到你的工作区，拿到 **Bot User OAuth Token（`xoxb-…`）**；再在 **Basic Information › App-Level Tokens** 生成带 `connections:write` 权限的 **App-Level Token（`xapp-…`）**。
3. **保存凭据并连接**：在 设置 ›「Slack」点「连接…」，填入两个 Token 和你的 Slack 成员 ID（`Owner`，以 `U` 或 `W` 开头）；或在命令行通过标准输入传入（绝不走命令行参数，防止进入进程表）：

```sh
printf '{"bot_token":"xoxb-...","app_token":"xapp-...","owner_user_id":"U0123456789"}\n' \
  | cc-moss slack connect --stdin-json
cc-moss slack test [--json]      # 依次校验 auth.test、apps.connections.open 与 Owner users.info
cc-moss slack status [--json]    # 查看连接状态、工作区、Owner 与钥匙串状态
cc-moss slack disconnect         # 从钥匙串删除凭据并停止本机桥接（保留 Owner 与白名单设置）
```

> **重要提醒：请勿在两台 Mac 上同时共用同一个 Slack App。** Slack Socket Mode 会把同一 App 的事件轮流分发给多个连接，两台电脑共用会导致消息被拆散或丢失；每台需要连接的 Mac 请各自建一个 Slack App。

- **钥匙串保管**：`xoxb-` 与 `xapp-` 只保存在 **macOS 钥匙串**，绝不写入 `config.toml` 或日志。如果 macOS 登录钥匙串处于锁定状态（`exit 36`），cc-moss 会提示「钥匙串已锁定」而不会清空已保存的凭据。
- **默认拒绝（Fail-Closed）权限模型**：
  - 未绑定合法的 `Owner`（`slack.owner_user_id`）时拒绝一切入站消息与交互。
  - `slack.allow_dm`（默认 `true`）控制是否允许私信；`slack.allowed_user_ids` 留空表示**仅允许 Owner**；`slack.allowed_channel_ids` 留空表示**拒绝所有频道**。所有白名单只认稳定 ID（`U…`/`W…`、`C…`/`G…`），不认显示名。
  - **在场路由（`slack.presence_route`）**：状态栏 App 监测 Mac 锁屏与空闲时长（`slack.away_after_minutes`，1–240 分钟），离开电脑时自动把管家模式的提醒和提问转推到 Slack；`slack.alert_target` 留空发往 Owner 私信，也可指定频道 ID。
  - **远程主人模式总闸（`slack.allow_host_commands`）**：默认关闭。必须同时满足「已绑定 Owner」且「Moss 处于主人模式（`moss.mode = "host"`）」并再次确认后才可打开，且只对验证过的 Owner 生效。

#### Slack 原生交互审批（Block Kit）

当会话发起提问（`AskUserQuestion` / `ask_question`）或权限请求时，cc-moss 会把题目渲染成原生 Slack Block Kit 卡片发给 Owner：

- **转发规则**：
  - **主人模式（`moss.mode = "host"`）**：只要 Slack 已连接且已绑定合法 Owner，**所有会话提问与权限请求都会自动转发到 Owner 私信**（不受离开时长或 `slack.forward_ask` 限制），方便你在手机或远程随时拍板。
  - **管家模式（`moss.mode = "steward"`）**：在 `slack.forward_ask = true` 且满足在场路由条件（离开/锁屏，或关闭了 `presence_route`）时转发。
- **交互形态**：权限请求提供「允许 / 拒绝」按钮；单题单选直接点按钮；多选题与多题表单使用原生**单选框（radio buttons）**、**复选框（checkboxes）**加提交按钮；需要自己写回答时点按钮打开 Slack **弹窗（Modal）**输入提交。
- **安全与回执**：每条交互回调都严格核对点击者是否为已绑定的 `Owner`；权限预览同样先遮住常见密钥格式；无论你在 Slack、桌面面板还是终端里先答了，原 Slack 卡片都会通过 `chat.update` 原地更新为只读回执，避免重复误点。

#### 长任务进度与卡顿恢复

在 Slack 里交代一项耗时较长的任务时，cc-moss 不会发「收到，正在查询…」这类假装真人的罐头回复，而是把运行状态交给 Slack 原生加载条，并在真的卡住时给出可操作的控制卡片。

**原生加载条（`loading_messages`）与无打扰等待。**

- 在支持 Slack 原生助手状态栏的对话（如私信助手线索）里，收到消息后先贴上 `:eyes:` 并启动原生 `assistant.threads.setStatus` 轮播提示（`loading_messages`），正常执行全程不发多余气泡。约 8 秒后（或 Moss 主动调用 `moss progress --status` 时）切换为更具体的阶段/状态说明，并每 75 秒保活刷新一次，避免 Slack 约 2 分钟自动清掉加载条。
- 在不支持原生状态栏的普通频道里，前 90 秒保持安静；如果 Moss 已经通过 `moss progress --say` 发过自然进展，就跳过兜底占位；否则最多发一条简短占位（`⏳ 处理中…`），长任务期间原地更新不超过 2 次，最终回复到达时自动用 `chat.delete` 删掉。
- 真正遇到阻塞（断线重连、终端确认框、输入框被未发出的文字占着或后端报错）时，12 秒后就会及时提示；共享频道里绝不泄露本机终端细节。

**由 Moss 主动汇报进度（`cc-moss moss progress`）。**

```sh
cc-moss moss progress --status "核对发布配置中…"
cc-moss moss progress --say "先核对完前两部分，正在看最后一项日志，马上给结论。"
cc-moss moss progress --status "整理结果中…" --say "已经定位到原因，正在整理修复步骤。" --json
cc-moss moss progress --say "已完成核查" --channel C0123456789 --thread 1700000000.000100
```

- `--status` 更新当前家目录的 `turn-progress.json`（先脱敏、去控制字符，上限 80 字），立刻反映到 Slack 原生加载条，**不发聊天气泡**。
- `--say` 把一条真实的中间进展放进 `progress-say/`（先脱敏，上限 1,500 字），由守护进程直接发到当前 Slack 线索，同时重置卡顿与占位计时。`--channel`（`C…`/`G…`/`D…`）和 `--thread`（`thread_ts`）都可选，默认沿用当前轮次的活跃目标；没有活跃目标时需显式传 `--channel`。
- 至少传 `--status` 或 `--say` 之一；`--json` 输出 `{"schema":1,"ok":true,"status":…,"said":true|false,"channel":…,"thread":…}`。
- **作用域与权限隔离**：只读子任务（`CC_MOSS_ROLE=moss-subtask`）一律拒绝；绑定到单个频道的频道分身只能写自己的分身目录，且 `--say` 只能发往自己绑定的那个频道，跨频道投递与发往 Owner 私信在 CLI 和守护进程两层都会被拦截；未绑定频道的共享上下文同样拒绝。

**30 分钟上限、卡顿卡片与带外中止。**

- 只要任务还在产生真实推进（进入派发、对话记录增长、终端画面变化或调用 `moss progress`），Slack 端与本地回复跟踪最多可等待 **30 分钟**，不会把正常的慢任务提前砍掉。
- 连续 **2 分钟（120 秒）**没有任何新推进时，加载条会提示「还在等结果，稍微有点慢…」。
- 连续 **3 分钟（180 秒）**没有任何新推进时（排除已知的确认框等待），cc-moss 会发出一张（或原地更新为）带两个按钮的 Block Kit 卡顿卡片：**「继续等」**与**「先停掉」**。发出这张卡片**不会**丢弃等待中的回复，任务如果自己跑完了仍会正常回传结果。
- 点**「继续等」**：删掉卡顿卡片、重置静默计时并刷新加载条。
- 点**「先停掉」**：走**带外中止**路径——写入 `<home>/turn-abort.json`（绕开可能被堵住的 `inbox/` 队列）、清掉队列中尚未送出的副本、撤掉 Slack 状态与表情并原地更新卡片确认已停止；Owner Moss 和频道分身都会立刻读到中止信号，向对应的 tmux 窗格发送 `Escape` 解除卡死。
- 卡片点击同样校验权限：拒绝外部 Slack Connect 频道；Owner 私信的卡片只能由已绑定的 `Owner` 操作；共享频道仅允许 `Owner` 或 `slack.allowed_user_ids` 中的成员点击。
- 超过 **30 分钟**硬上限时，守护进程自动清理状态与占位，发出如实的超时提示，若此时处于卡顿状态也会同时触发带外中止。

#### Owner 私信助手线索路由与新版 Agent 体验

`cc-moss slack manifest` 默认启用 Slack 新版 **Agent 体验（`agent_view`）**，私信统一收拢在 **Messages** 页签（桌面端与手机端一致，无需在旧版 Chat / History 之间切换），同时保持 `is_mcp_enabled: false` 以避免 Slack MCP 绕过群聊隔离边界。

同时向下兼容旧版 Agents & AI Apps（`assistant_view`）：每当已绑定的 `Owner` 在私信里开启助手线索（`assistant_thread_started`）或在私信线索中回复时，守护进程会把最近活跃的私信 `thread_ts` 记在 `<state>/daemon/slack-owner-dm-thread.json`（`0600`；非 Owner 的事件绝不会覆盖它）。

之后发往 Owner 私信、但未显式指定 `thread_ts` 的主动通知、重启恢复提示与审批卡片，都会自动投递到这条当前活跃的线索里；如果该线索已经失效（Slack 返回 `thread_not_found` 或 `cannot_reply_to_message`），守护进程会清掉过期指针并自动回退到私信根消息重试一次。此外，守护进程也已兼容新版 Agent 原生停止事件 `agent_session_stopped`，收到已授权停止信号时会立即触发带外中止。

### 本机内嵌 Web 控制台与 Todos 看板

守护进程内置了一个纯同步、仅绑定本机回环地址（默认 `127.0.0.1:17420`）的 Web 控制台，静态界面编译内嵌在 `cc-moss` 单二进制内，运行时无需 Node.js：

```sh
cc-moss moss web                       # 在浏览器打开并自动完成一次性的本机认证
cc-moss moss web --print-url           # 仅打印本机认证链接（不打开浏览器）
cc-moss moss web --rotate-token        # 立即轮换本机 0600 令牌并失效旧会话
cc-moss moss web --serve [--port 端口] # 前台独立运行本机 Web 控制台（可指定 1024–65535 端口或 0 随机端口）
cc-moss moss todo list [--json]        # 查看四列任务看板（backlog / doing / review / done）
cc-moss moss todo add "核对发布清单" --prio p1 --column doing
cc-moss moss todo move TD-001 review
cc-moss moss todo edit TD-001 --prio p0 --toggle-step 0   # 修改字段、关联会话/成品或勾选步骤
cc-moss moss todo done TD-001          # 标记完成（移入 done 列并记下完成时间）
cc-moss moss todo rm TD-001            # 永久删除该任务
```

- **六大视图**：**概览**（信号线路、分身队列、近 7 天趋势与 24h 节律）、**任务**（四列拖拽看板、成品画廊与入站资料箱灯箱）、**知识**（记忆图谱与人格双卡片瀑布流，支持切换「换位视角镜」验证群聊私密脱敏）、**通讯**（同事名片含拆封入审计的私密备注，以及白名单频道 Topic/Purpose 名片墙）、**审计**（纯只读高密度筛选表、事件解读抽屉、JSONL 导出与总览板）、**技能**（统一纳管 `~/.claude/skills`、`~/.gemini/skills`、`skills-user/` 与小莫内置托管技能）。
- **三端单一真相源与安全边界**：
  - 仅监听 `127.0.0.1`，开启 `Host` 白名单、`Origin`/`Sec-Fetch-Site`、`HttpOnly; SameSite=Strict` Cookie、`X-Moss-CSRF`、`CORP`/`COOP` 与无内联脚本 CSP。
  - 本机令牌位于 `<state>/daemon/web-token`（`0600`），所有 Agent/分身与 `cc-moss moss web` 均受角色/目录守卫隔离。
  - 控制台**物理不注册任何审批写接口**，所有 Step-Up、Ask 与技能提案只在 Slack 由 Owner 批复；macOS 客户端已管理的 24 项设置也不在 Web 重复暴露，仅在侧栏底角提供定时巡检、`join_intro` 与令牌轮换 3 项专属开关。

## 状态栏 App

Mac 上，cc-moss 还有一个住在菜单栏里的 App。它和命令行是同一个版本、一起发布，读写会话全都经过 `cc-moss` 命令，自己从不碰登记表。需要 macOS 14 及以上；Linux 上只有终端版，前面讲的命令一样不少。

<table>
  <tr>
    <td width="42%"><img src="assets/app-panel.zh-CN.png" alt="状态栏 App 的会话面板"></td>
    <td width="58%"><img src="assets/app-mo.zh-CN.png" alt="小莫和它的消息框"></td>
  </tr>
  <tr>
    <td align="center"><sub>会话面板：按项目分组，断了的会话一键找回</sub></td>
    <td align="center"><sub>小莫：有会话需要你确认时，它来敲门</sub></td>
  </tr>
</table>

### 装上、升级、卸载

| 你想… | 就这样 |
|---|---|
| 装上 App | `cc-moss install`：问过你之后，把 `cc-moss.app` 复制到 `~/Applications` 并打开它（加 `--skip app` 就不装） |
| 升级 | `cc-moss update`：命令行和 App 一起换成新版本，App 开着的话会先退出、换好后重新打开 |
| 卸载 | `cc-moss install --uninstall`：退出并删掉 App，以及它的「开机自动打开」项；这一步会单独问你 |

Homebrew 和 macOS 的 Releases 下载包里都带着 App；从源码装（`cargo install`）的不带。`cc-moss doctor` 会告诉你 App 是哪个版本、放在哪里。

第一次打开时有一段欢迎引导：装好终端这一侧（钩子、内置助手技能「让助手会自己管会话」、tmux、提示符，`cc-moss install` 的同一套，一键装好），开机自动打开和通知，选你常用的终端，要不要请小莫出来，以及唤出面板的快捷键与辅助功能 / 完全磁盘访问的拖拽图标授权。每一步都能跳过，以后在 设置 ›「关于」里可以再看一遍。

<p align="center">
  <img src="assets/app-welcome.zh-CN.png" alt="欢迎引导的第一页" width="70%">
</p>

### 菜单栏图标

图标就是 cc-moss 的无限环，它会跟着会话的状态变：有会话在忙、在等你确认、断了，一眼就看得出来。优先级是「需要你确认」>「断了」>「在忙」。在 设置 ›「菜单栏」里可以：

- **显示**：仅图标，或者图标 + 数字（先数需要你确认的，没有就数断了的，再没有就数在忙的）。
- **动态效果**：打开时，会话在干活或需要你的时候图标会动，大约占 1–2% 的 CPU；关掉后它安安静静，只在状态变化时换个样子，一点都不费电。

### 面板

点菜单栏图标，或者在任何地方连按两下 ⌃，面板就出来了。App 已经开着时再打开它一次（Spotlight、`open -a cc-moss`，或者显示 Dock 图标时点它）也会弹出面板。链接 `cc-moss://panel` 同样能打开，后面加 `/sessions`、`/queue` 或 `/moss` 就直接到那一页，可以放进快捷指令或别的启动器里。

面板左边是一条侧栏：「会话」（⌘1）、「待处理」（⌘2，角标是还剩几件）、「Moss」（⌘3）。侧栏最下面的齿轮是 App 的菜单，顺序和 Mac 应用自己的菜单一样：「关于 cc-moss」（右边是版本号）、「检查更新…」（有新版本时变成「更新到 x…」，在终端里运行 `cc-moss update`，齿轮上也会有个小圆点）；「设置…」（⌘,）；「使用手册」「报告问题」；最后是「退出 cc-moss」（⌘Q）。⌘R 随时可以刷新。面板底部左边是「新会话」，右边是选中会话的主操作（「打开」「找回」等，带一个 ↵），只在「会话」页出现。

有新版本时，「会话」页顶上会有一条浅色提示：「cc-moss 0.3.2 可以更新了」，带「看看新功能」（打开网站更新记录里的这个版本）和「更新」（同样是在终端里运行 `cc-moss update`）。点 × 只对这个版本不再提示，更新的版本出来会再提示；App 换成这个版本后它自己消失。小莫也会为每个新版本说一次，气泡里是「更新」和「稍后」，规矩和它别的气泡一样：小莫开着、看得见时才说，休息时、面板开着时不说，手上有别的事就排在后面。升级后第一次打开面板，顶上会有一张卡片讲这个版本的新变化（标题和最多三条要点，来自 App 自带的更新记录），只出现一次；新装的不显示。App 启动约 30 秒后、打开面板时、以及每 6 小时检查一次新版本，6 小时内最多一次；配置里写了 `[update] check = false` 就完全不查，上面这些也都不出现（在 设置 › 关于 里手动检查照样可以）。

面板的高度在打开时按你有几个会话挑一档：4 个以内矮一些，5 到 9 个中等，10 个以上占屏幕高度的 70%（在 720 到 900 点之间）。开着的时候高度不变。事件流通过 `cc-moss events --follow --json` 零轮询实时推送（断线自动指数退避重连，旧版 CLI 自动降级），配合系统文件监听按需刷新，面板空闲时不做无意义的周期轮询；辅助功能授权完成后自动停止检测定时器，Moss 状态刷新也收口为单飞通道。你随时可以按 ⌘R 手动刷新。

#### 会话页

最上面一排是 5 档状态筛选条（**全部、需要你、在忙、等你回话、已中断**），Tab / ⇧Tab 轮换。运行中只要有会话在请求你处理（哪怕正处在一轮执行中间），状态优先级一律按 **需要你 > 在忙 > 等你回话 > 已中断** 归类，并在「已置顶」下方、各项目分组上方自动浮出置顶的**「需要你 · N」分诊区**（按「等你同意 > 有个问题 > 等你回话」排序），行内直白标出**等你同意**、**有个问题**或**等你回话**。其余会话按项目分组，git worktree 带着标记；打字就是搜索（见下面）。Moss 不在这个列表里，它有自己的一页（见[和 Moss 说话](#和-moss-说话)）。

**活跃子任务角标。** 运行中的会话如果带着活跃的子任务、定时任务或后台任务（来自 `ls --json` 的 `active_tasks`），会话左侧的状态图标右下角会自动叠一个带镂空描边的小圆角标（优先级：**子任务 > 定时任务 > 后台任务**）。鼠标停在图标上或使用旁白（VoiceOver）时，会用大白话列出明细（例如「2 个子任务在跑」）。已归档或已停止的会话不显示角标。

哪个动作没做成（找回、重开、归档、移进 tmux、回复……），面板底部都会滑出一条提示：用大白话说清怎么了、可以怎么办，带「复制详情」；Moss 在运行时还有「交给 Moss 处理」，点了把出错的动作、会话和原因发给 Moss，切到 Moss 页看它排查，要动手的地方照样先问你。

断了的会话，回车把它找回来：在 tmux 里接上原来的对话，和 `cc-moss restore` 一样。一次断了好几个（比如刚重启），面板顶上会有一条「有 N 个会话断了」，点「全部找回」就行。一周以前断的收在「更早断开的」里，不想再看见的可以「不再提醒」。

能打开的会话，回车就在你选的终端里打开，直接进到会话里。支持系统自带的终端（默认）、Ghostty（推荐）、**Rex**（`Rex.app`）、iTerm2、WezTerm、Kitty 和 Alacritty，在 设置 ›「通用」里选。使用 Rex 以标签页打开时，cc-moss 会先检查当前活跃的 Rex 会话是不是远端主机——如果是远端 SSH 会话，会自动回退为新建一个本机 Rex 会话，避免把本机命令错发到远端机器。用的是别的终端？按 ⇧⌘C 复制命令，贴进去就行。

**全局键盘优先与可搜索命令面板（⌘K / ⌘⇧P）。** 面板根级拦截快捷键（中文输入法组字时不打断，也不拦截文本框里的 ⌘C/V/X/A/Z），在「会话」、行内回话框、「待处理」和「Moss」（包括管家模式与主人模式仪表盘）全部页面都能直接用：按 **⌘K** 在面板顶部居中悬停弹出当前选中会话的可搜索动作面板（支持模糊搜索和拼音首字母；未选中会话或在其他页面时打开全局命令面板）；在任意页面按 **⌘⇧P** 在同一位置弹出跨页全局命令面板，一键「跳到需要你」「新建会话（⌘N）」「全部找回」「结束并归档」「刷新列表（⌘R）」「打开控制台（⌘O）」「在终端打开 Moss」「切换默认助手」「同步助手技能」、切换页面或「打开设置（⌘,）」。⌘P（不带 Shift）专门保留给「会话」页的置顶/取消置顶，与 ⌘⇧P 互不冲突。

**置顶。** 鼠标移到会话上，名字后面会出现一个图钉，点一下就置顶；也可以按 ⌘P，或者在「⋯」里选「置顶」。置顶的会话排在最上面的「已置顶」里，再点一次取消。置顶只记在这台 Mac 的 App 里；会话关掉或者不在了，置顶自己去掉。

**行末的按钮。** 鼠标移到会话上，行末从左到右是：发消息、打开（断了的会话是「找回」）、重命名，再加一个「⋯」放其余的：写便条、复制命令、复制目录路径、不再提醒、置顶。发消息和重命名只给在 tmux 里、正在忙或在等你的会话。不在 tmux 里的会话最前面多一个「移进 tmux」（见[移进 tmux](#移进-tmux)）：正在干活或在问你问题时它是灰的，鼠标移上去说为什么；点了先告诉你会发生什么，确认后才动手。在会话上右键或点「⋯」会在该行旁边弹出完整菜单；按 ⌘K 则在面板顶部居中唤出可搜索动作面板，一次看到全部。

**在列表里直接回话。** 点一个在等你回话的会话，它下面就展开一行输入框，里面已经填好 Claude Code 自己给的下一句建议（就是终端输入框里那行灰字）。建议是灰的，你一改、按方向键或点它，它才变成正常的字；不想用就直接打字盖掉。回车发送，⇧回车换行，Esc 收起，↑ ↓ 跳到上一个、下一个在等你的会话。发出去后写着「已发给 X。」，接着展开下一个在等你的会话；没有了，就停在刚才那一行（状态变了它可能挪了位置，列表会跟过去）。正在忙的会话也能点开这一行，提示「它在忙，发出去会排在这一轮后面」，没有建议。发送时这一行锁住，发完才能做别的；没发出去，字还在，原因写在下面。点不开时会说为什么：不在 tmux 里（能移的话给「移进 tmux →」），或者断了（先找回）。要你批准或者在问你选择题的会话，去「待处理」里答。

**搜索。** 打字就是搜索，结果是一个排好序的列表：名字开头对上的排最前，其次是词头或首字母，再其次是名字里任意位置，然后是文件夹、便条、最后一句话；一样好的，最近活动过的在前。打了几个词，每个都得对上。名字里对上的字会高亮；靠文件夹、便条或最后一句话找到的，下面写着为什么（「路径里有 …」「便条：…」「最后说：…」）。缩写和拼音首字母也能用：`ar` 找到 api-review，`jkps` 或 `jiekou` 找到「接口评审」。最近 30 天关掉的会话也会被搜出来，列在「已关闭」下面，点「找回」接着原来的对话重新开起来。一个都没找到时，写着「没找到「…」」和「让 Moss 帮你找 →」。

| 按键 | 做什么 |
|---|---|
| 打字 | 搜索会话 |
| ↑ ↓ | 上下挑选 |
| ↵ | 打开选中的会话；断了的就找回来 |
| Tab / ⇧Tab | 在「全部、需要你、在忙、等你回话、已中断」5 档筛选之间切换 |
| ⌘1 / ⌘2 / ⌘3 | 会话、待处理、Moss |
| ⌘K | 选中会话的可搜索动作面板，居中悬停于面板顶部；打字筛选、↑ ↓ 挑、↵ 执行（右键或「⋯」菜单附着在行旁边）。没选中会话或不在会话页时打开全局命令面板 |
| ⌘⇧P | 跨页全局命令面板，居中悬停于面板顶部（在会话、待处理与 Moss 管家/主人模式页均可用）：跳到需要你、新建、全部找回、打开控制台、切换默认助手、同步助手技能等 |
| ⌘O | 打开本机内嵌 Web 控制台（Moss 主人模式开启时可用） |
| ⌘N | 新会话：起个名字，选个目录 |
| ⌘E | 给会话发消息：替你在它的终端里敲一段话，已经填好 Claude Code 的建议；回车换行，⌘↩ 发送（不在 tmux 里的会话就改成写便条） |
| ⌘P | 置顶或取消置顶（仅会话页，不带 Shift，与 ⌘⇧P 互不冲突） |
| ⇧⌘C | 复制命令（断了的会话复制的是找回命令） |
| ⌘R | 刷新 |
| ⌘, | 设置 |
| Esc | 一层层退回：关掉表单、菜单、确认、筛选、搜索，最后关掉面板 |
| ⌘Q | 退出 App |

便条、重命名、发消息都在面板里填，背后用的是 `cc-moss note` 和 `cc-moss send`；重命名就是替你在会话里输入 `/rename 新名字`，会话闲着也一样，面板和 tmux 名下次刷新就跟着变（见[会话名](#会话名)）。

### 通知和小莫

会话需要你确认（权限提示、提问）、会话断了、找回完成，App 会告诉你；「这一轮做完了」默认不提醒，因为每一轮都会有，太吵。在 设置 ›「通知」里选要提醒哪些事，以及**谁来告诉你**：

| 选项 | 效果 |
|---|---|
| 自动（默认） | 小莫在桌面上，就由它说；它不在，就发到通知中心 |
| 通知中心 | 总是通知中心；小莫只用表情示意 |
| 小莫 | 只让小莫说，哪怕它躲在屏幕边上 |

同一件事只会从一个地方告诉你，不会通知中心弹一遍、小莫再说一遍。同一个会话 30 秒内的同一种提醒只算一次；面板开着的时候什么都不弹，反正都在你眼前了。

**重启之后**：电脑重启或 App 不在的时候断掉的会话，App 一启动就告诉你「有 N 个会话断了」，打开面板一键找回。

**小莫**是一颗住在桌面角落的石墨色小石头，无限环是它的眼睛，头顶的天线灯是状态灯。它默认不出来，在 设置 ›「小莫」里打开（欢迎引导里也会问）。

- 点它打开面板；拖到哪儿就待在哪儿，靠近屏幕边会自动贴边。
- 右键可以让它安静一小时、今天先不吵你、躲到屏幕边上只露眼睛，或者先下班（隐藏）。
- 大小有小、中、大三档。
- **互动方式**决定有事找你时它有多主动：**安静**只用表情和动作示意，点它才说是什么事；**日常**（默认）用表情示意，再嘀咕一两个字，鼠标移过去就展开说；**积极**直接弹出消息框，按钮一并给你。

<p align="center">
  <img src="assets/app-settings.zh-CN.png" alt="设置里的小莫页" width="85%">
</p>

### 声音

小莫也可以出声，在 设置 ›「小莫」›「声音」里选：

- **关**（默认）：不出声，只用表情。
- **提示音**：有事时轻响一声，用的是 macOS 自带的声音，30 秒最多一次。
- **说话**：小莫念出消息的标题，30 秒最多一句。声音来自 macOS 本机的语音合成，不联网；系统设置里下载一个「高级」或「增强」声音，听起来自然得多。

### 设置

| 页 | 有什么 |
|---|---|
| 通用 | 开机自动打开、界面语言、外观（跟随系统、浅色、深色）、新会话默认助手（Claude Code / Antigravity）、新会话要不要直接放手干（bypass）、**助手内置技能**（查看同步状态并一键「更新」，用户自定义版本自动保留）、工作区、会话在哪个终端打开（含 Rex）、新标签页还是新窗口 |
| 快捷键 | 唤出面板的快捷键；在终端里敲的短名字（打开会话列表、开新会话、找回断了的会话等），点一下键帽输入、回车保存，保存后会演示敲下去的效果，自己写的命令收在「自己写的」里，和 `cc-moss alias` 是同一份（见[别名](#别名)）；面板里的按键一览 |
| 菜单栏 | 图标显示方式、动态效果 |
| 小莫 | 开关、大小、互动方式、声音 |
| 通知 | 谁来告诉你、替会话接住问题、提醒哪些事；通知被关掉时提示一句 |
| 权限 | cc-moss 向 macOS 要的所有权限，一页看全：辅助功能、完全磁盘访问权限、通知、控制你的终端（自动化）。辅助功能（拖 `cc-moss.app`）与完全磁盘访问权限（拖规范解析后的 `cc-moss` 程序）在权限行下方提供拖放卡片，支持**直接把图标拖进系统设置列表完成授权**，拖放卡片本身不带额外按钮，每条权限行右侧保留标准的「去允许」按钮直达系统设置；完全磁盘访问探测与欢迎引导、主人模式弹窗统一以守护进程 CLI（`host check --json`）口径为准。有一项被关掉、又正好用得上时，侧栏这一页旁边会有个小圆点 |
| Moss | Moss 的开关和状态（运行了多久、重启过几次）、后端助手切换（Claude Code / Antigravity，切换自动重启并保留记忆）、权限模式（管家 / 主人）、文稿目录 TCC 权限提示（见 [Moss](#moss)）；「每天体检」和「每天发体检简报」（见[体检](#体检)）；「允许 Moss 搜索对话内容」；守护进程在不在运行，没在运行时点「启动」（见[守护进程](#守护进程)） |
| Slack | 连接与授权（复制预填 Manifest、打开 Slack 后台、连接/测试/断开、钥匙串锁定提示）、身份与权限（`Owner`、允许私信、允许的成员与频道白名单）、在场路由与代答（离开电脑自动转推、离开判定时长、通知目标、转推审批）、远程主人模式总闸（见[Slack 本机直连](#slack-本机直连)） |
| 关于 | App 和命令行的版本、检查更新、`cc-moss` 程序的位置、「协助改进与诊断记录」一键开关（按 7 天自动关闭 / 自动脱敏预设）、导出诊断包、再看一遍欢迎引导 |

侧栏顶上的搜索框能直接搜设置项。

**快捷键**：默认是连按两下 ⌃，在任何 App 里都能用。它需要在「系统设置 › 隐私与安全性 › 辅助功能」里允许 cc-moss 一次；允许之前，先用 ⌃⌥M。在 设置 ›「快捷键」里也可以换成组合键：点一下再按下新的组合（要带上 ⌃、⌥ 或 ⌘；被别的 App 占用了会告诉你）。

**工作区**：Claude 在一个目录里干活。设置 ›「通用」›「工作区」选好目录后，新会话默认从那儿开始；不选就用上次工作的目录。

**语言**：App 和命令行共用一个界面语言设置，改一边，另一边也跟着变。在 设置 ›「通用」里选，或者用命令：`cc-moss config set ui.language zh`（`en`、`zh`，或 `auto` 跟随系统）。

### 状态栏 App 的常见问题

**收不到通知**

macOS 只给放在「应用程序」文件夹（`/Applications` 或 `~/Applications`）里的 App 发通知。用 `cc-moss install` 装的就在 `~/Applications`；你自己挪到别处的话，挪回去。还是不行，看 设置 ›「权限」里通知的状态：被关掉了就点「去设置」，在 通知 › cc-moss 里打开。

**升级后连按 ⌃ 没反应**

cc-moss 还没有 Apple 开发者签名，macOS 把每个新版本都当成新 App，升级后辅助功能会失效，但系统设置里看着还是勾上的。打开面板时顶上会提示「需要重新允许辅助功能」，点「去允许」再勾一次就好（cc-moss 会先清掉旧的那条）；也可以在 设置 ›「权限」里做。

**设置 ›「关于」里显示「版本不一致」**

App 和命令行不是同一个版本。最常见的原因是只运行了 `brew upgrade cc-moss`：Homebrew 只升级了命令行，`~/Applications` 里的 App 还停在旧版本。再运行一次 `cc-moss install` 就把 App 也换上了；以后用 `cc-moss update` 升级，两边会一起走。

**点了打开，终端没反应**

第一次在某个终端里打开会话时，macOS 会问你是否允许 cc-moss 控制它。点了「不允许」的话，到 设置 ›「权限」里点「去设置」，在 系统设置 › 隐私与安全性 › 自动化 里把它打开；或者按 ⇧⌘C 复制命令，自己贴进终端。

**App 说找不到 `cc-moss`**

它会在常见位置（Homebrew、`~/.cargo/bin`、`~/.local/bin` 等）找命令行程序。装在别处的话，到 设置 ›「关于」›「命令行程序」里手动选一下。

## 工作原理

```mermaid
flowchart LR
    CC["Claude Code"] -- "钩子：启动 · 提问 · 停止 · 结束 · 等你确认 · 工具跑完" --> H["cc-moss hook"]
    H --> DB[("登记表<br/>SQLite")]
    A["claude agents"] -. "认领钩子漏掉的会话" .-> DB
    DB --> P["t · 选择器"]
    DB --> R["cc-moss restore"]
    R -- "claude --resume，每个会话一个 tmux 会话" --> T["tmux"]
    P --> T
```

每个会话在登记表里有一条记录：Claude Code 会话 id、目录、启动参数、进程和 tmux 会话。没有正常告别就消失的会话（崩溃、重启、终端被关）记为**中断**；你主动结束的记为**关闭**，之后不再提示恢复。钩子尽量不打扰你：几毫秒就结束；唯一会等的是替会话接住问题的那个，而且只在有人接手时才等，等的时候终端里照样能答；cc-moss 的二进制不在了，它就什么都不做。

### 会话事件

除了「现在是什么样」，登记表还记着「刚发生了什么」：新会话、开始干活、这一轮做完、需要你确认、断了、结束、找回、改名、关闭，每件事一条，按序号排好，保留最近 7 天。`cc-moss events --json` 可以一次读取（带 `--since <序号>` 只看更新的事件），加 `--follow` 则通过原生 `kqueue`（macOS）/ `inotify`（Linux）零轮询实时推送逐行 NDJSON，加 `--slot <会话>` 仅订阅单个会话：

```sh
cc-moss events --json --since 42
# {"schema":1,"events":[{"seq":43,"slot_id":"…","name":"api","kind":"needs_you",
#   "detail":{"reason":"permission","message":"Claude needs your permission"},"at":"2026-10-16T08:00:00Z"}],"last_seq":43}

cc-moss events --follow --since 42 --slot api --json
# {"schema":1,"seq":43,"slot_id":"…","name":"api","kind":"needs_you","detail":{…},"at":"2026-10-16T08:00:00Z"}
```

一次性读取时下次把 `last_seq` 当作 `--since` 传回去即可；流式订阅时直接消费每行 JSON。`kind` 有 `started`、`working`、`finished`、`needs_you`、`renamed`、`ended`、`interrupted`、`restored`、`closed`；事件里不存你的提示词。

**需要你确认**：Claude Code 弹出权限提示、提问或等你输入时，大约 6 秒后会发一条通知，cc-moss 记下 `needs_you`，`ls --json` 里这个会话的 `attention` 变成 `permission`、`question` 或 `input`。你点了同意（工具跑完）、回了话、这一轮结束或会话退出，它就自动清掉。这里 cc-moss 只是记录，不拦任何提示；只有你在别处答了题（见[替会话接住问题](#替会话接住问题)），答案才会交回会话。目前 Claude Code 把 AskUserQuestion 的提问也报成权限提示，所以这类提问显示为 `permission`。

这两个钩子（`Notification`、`PostToolUse`）是 0.1.1 之后新加的，替会话接住问题的两个（`PreToolUse`、`PermissionRequest`）是 0.3.0 加的。从旧版本升级上来，`cc-moss doctor` 会提示少了几个钩子，运行一次 `cc-moss setup` 补上即可；setup 只加缺的那几个，照旧先给你看 diff。

### 协议优先状态分层与活跃后台任务

为向脚本、Leader Agent 与终端后端提供一致的机器可读状态，cc-moss 维护统一的 **`ActivityState`** 与证据来源分层，在保持既有 `schema: 1` 字段完全兼容的前提下，于 `cc-moss ls --json`、`cc-moss moss inspect --json` 与 `cc-moss wait --json` 增量输出 `activity` 对象：

```json
{ "state": "blocked", "reason": "permission", "source": "hook" }
```

- **统一状态与来源**：`state` 取值 `idle` | `working` | `blocked`（必带 `reason`：`permission` / `question` / `input`）| `done` | `failed`；`source` 标明裁决依据：`hook`、`osc7501` 或 `heuristic`。
- **三级优先级（`Hook > OSC 7501 > Heuristic`）**：显式生命周期钩子优先级最高；若 `Hook::Working` 超过 120 秒未刷新且收到更新鲜的 OSC 7501 或启发式证据，会自动降级采纳新证据，避免假忙卡死。OSC 7501 信号有效窗口为 300 秒（容忍最多 30 秒前向时钟偏差）。
- **OSC 7501 严格校验（Fail-Closed）**：解析器拒绝超长序列（>1024 字节或解码后 detail >256 字节）、超量键值、未知状态/键名、非法 RFC 4648 base64，以及一切 C0/C1/DEL 控制字符、行/段分隔符与 Unicode 双向控制符（BiDi 覆写/隔离），防止恶意输出污染终端或状态栏。
- **会话级活跃后台任务（`active_tasks`）**：`cc-moss ls --json` 为每个会话增量输出 `"active_tasks": { "background": 0, "subagent": 0, "cron": 0 }`：
  - `subagent`：统计当前会话活跃子代理——Claude 检查 `<session_id>/subagents/*.jsonl` 近期活跃记录，Antigravity 读取 `conversation_summaries.db` 并严格沿 `parent_id` 链归属，避免同目录下多个会话互相串扰；
  - `cron`：统计会话内创建的定时循环任务（Claude `/loop` 与 `CronCreate`、Antigravity `schedule`），与 Moss 全局定时任务完全隔离；
  - `background`：基于单次系统进程表快照统计当前会话派生的后台工作进程，自动透明穿过 shell/wrapper，并严格剔除 LSP、MCP、文件监视器、crashpad 与助手自身常驻进程，降低噪音。

### 恢复时带回什么

一句话都没对它说过的会话没有什么可找回：不管它怎么退出（正常关掉、崩溃、进程没了），都直接关掉，不列为「断了」，也不归档、不删任何文件。打过斜杠命令或 `!` 命令也算说过话；有名字的会话、对话记录查不了的会话一律保留。升级后第一次查看时，旧版本留下的这类「断了」的会话也会一并关掉。

`restore` 在原来的目录里接上同一段对话（`claude --resume <id>`），回放安全白名单中的 `--permission-mode`、`--effort`、`--add-dir`、`--agent`、`--dangerously-skip-permissions`。普通恢复不回放旧 `--model`，交给 Claude Code 恢复会话选择；只有显式 `--provider-default` 才指定当前渠道模型。看起来像密钥的参数值不会保存或回放，系统提示词也不自动带回。

配置来源必须已知且可安全回放。新捕获的 `--mcp-config`、`--strict-mcp-config`、`--settings`、`--setting-sources` 会留下仅参数名的阻断标记；参数结构无法确认也会拒绝，不是默默丢掉来源后启动。旧记录 Unknown 不猜默认，历史已污染的 Explicit 不自动纠正。保留配置来源不代表 MCP 服务连通性已通过验证。

**零信任 `[restore]` 恢复规则与外部沙箱探测。** 需要更严格控制哪些目录或参数能在恢复时重放时，可以在 `config.toml` 配置 `[restore]`（全部键名也支持 `cc-moss config get/set`）：

- **目录白/黑名单（`allowed_dirs`、`denied_dirs`）**：只接受绝对路径或 `~/...`（拒绝 `..` 与控制字符）。`allowed_dirs` 非空时，只有位于这些目录或其子目录下的会话才允许恢复；`denied_dirs` 优先级始终高于 `allowed_dirs`。被拒绝的会话返回稳定错误码 `restore_dir_denied`；常开 Mac 启用 `[host] auto_restore_on_boot` 时也会提前过滤被拒目录，不占用 `auto_restore_limit` 名额。
- **权限跳过策略（`bypass_policy`）**：
  - `allow`（默认，向后兼容）：恢复时保留原会话的 bypass 参数；
  - `strip`：恢复时总是剥离 `--dangerously-skip-permissions` 与 `--permission-mode bypassPermissions`（同时抑制 Antigravity 自动注入 bypass）；
  - `only_in_sandbox`：仅在检测到外部容器/沙箱环境时保留 bypass，在普通宿主机上自动剥离。
- **参数覆写与安全底线（`extra_keep_flags`、`drop_flags`）**：`drop_flags` 强制丢弃指定参数（优先于内置白名单与 `extra_keep_flags`）；`extra_keep_flags` 允许额外保留安全参数，但**不可绕过硬编码安全黑名单**（`--print`/`-p`、`--prompt`、`--resume`/`-r`、`--continue`/`-c`、`--session-id`、`--conversation`、`--fork-session`、`--mcp-config`、`--strict-mcp-config`、`--system-prompt*`、`--settings`、`--setting-sources`、`--name`/`-n`、`-C`/`--dir`/`--cwd`、`--dangerously-skip-permissions`、`--allow-dangerously-skip-permissions`）和密钥值过滤（含 `sk-`/`key`/`token`/`secret` 或控制字符的值一律丢弃）。
- **外部沙箱只读探测**：cc-moss 仅通过只读检查 `/.dockerenv`、`/run/.containerenv`、有界读取 `/proc/1/cgroup` 以及标准容器环境变量（`CODESPACES`、`REMOTE_CONTAINERS`、`APP_SANDBOX_CONTAINER_ID`、`KUBERNETES_SERVICE_HOST`、`container`）判断当前是否位于外部容器或沙箱内，不启动子进程、不做特权操作，结果同时以 `"sandbox": {"detected": bool, "kind": …, "signals": […]}` 暴露在 `cc-moss doctor --json` 中。

## 和其他方案比

| | 找回 Claude 对话 | 知道哪个会话在哪 | 重启之后 |
|---|:---:|:---:|:---:|
| `claude --resume` / `--continue` | 一次一个，自己挑 | 不知道 | 逐个手动 |
| tmux-resurrect / continuum | 不能（恢复的是面板和 shell） | 只有面板 | 可以 |
| **cc-moss** | 所有中断的会话，一次找回 | 知道：名字、目录、备注 | 一条命令 |

两者也能一起用：cc-moss 本身跑在 tmux 里，resurrect 照看其他面板，cc-moss 照看 Claude。

## 按说过的话找会话

会话名和备注想不起来时，按里面说过的话找：

```sh
cc-moss find 退款逻辑
cc-moss find login page --json
```

- 搜的是你打的字和回复的正文，不搜工具的输入输出，也不搜 `!` 命令和它的输出。不分大小写，中文、英文都能按任意片段找；1 个字太宽，至少打 2 个字。
- 只在本机进行，不联网，也不经过模型。守护进程在后台维护一份索引（`search.db`，见[隐私](#隐私)），新说的话几秒内就能搜到；第一次建索引要读完所有对话记录，大约几秒到一分钟。
- 每个会话给一个结果：最近一次提到它的那一小段（约 160 字，密钥一类已遮掉），最新的在前，默认 10 个。没在 1 秒内搜完或索引还没建完，会照实说「没搜完」，不当成没找到。
- 状态栏 App 的会话搜索里，名字和备注没对上时，下面会多出「在对话内容里找到」一组，就是这个。
- 让 Moss 帮你找时，它默认只看会话名、目录和备注。在设置 ›「Moss」里打开「允许 Moss 搜索对话内容」后，它会经守护进程用同样的方式去搜，并告诉你结果来自你的对话记录；它找到的几小段原话会随你的问题发给模型。Moss 自己读不到索引。

## 调试模式与诊断报告

平时不用特意开调试，cc-moss 会在后台静默记下异常线索；遇到难复现的问题时，再按需打开调试模式，用完自动关掉，不用担心日志撑爆硬盘。

- **日志放在哪**：macOS 在 `~/Library/Logs/cc-moss/`（与系统「控制台」和 `OSLogStore` 一致），Linux 在 `~/.local/state/cc-moss/logs/`（目录仅本人可读）。
- **两档容量上限**：
  - **常驻异常记录**（默认开启）：只记异常、告警与关键故障线索，上限 **5 MiB**，滚动覆盖。
  - **调试模式**（按需开启）：记下更细的模块轨迹与时间线，默认 **7 天后自动关闭**（可自定义 `--ttl`），上限 **50 MiB**，到期或手动关闭后自动回到轻量化常驻档。
- **默认自动脱敏**：所有日志、报告与导出包落盘前都会自动遮掉密钥、令牌、Authorization 标头与 URL 凭据，且默认不保存原始私信或聊天正文。本机 Web 控制台不单独重复暴露调试开关，仅在页面出现意外错误或断连时被动向本机守护进程上报脱敏后的故障线索。

### 在状态栏 App 里一键导出

在 **设置 ›「关于」** 里直接打开「协助改进与诊断记录」开关即可（所有参数已按最佳实践预设：7 天自动关闭、仅记脱敏元数据、上限 50 MiB），下方「帮助」里也提供 **导出诊断包…**；在任意页面按 **⌘⇧P** 打开全局命令面板，还可以直接执行：

- **导出诊断包**：一键生成 `.zip` 压缩包，内含 macOS `OSLogStore` 近期系统日志、飞行记录（Flight Recorder）、`cc-moss doctor` 体检结果与脱敏后的运行状态快照。
- **复制 24 小时摘要**：把最近 24 小时的异常与关键统计整理成一段可直接贴给排查工具或工单的纯文本摘要。

### 命令行用法

```sh
cc-moss debug on [--ttl 7d] [--modules slack,courier] [--include-snippets]
cc-moss debug status
cc-moss debug off
cc-moss debug tail [--component daemon] [--trace <id>] [--follow]
cc-moss debug report [--since 24h] [--save]
cc-moss debug bundle [--since 24h]
cc-moss debug collect --hosts host-a,host-b [--since 24h] [--bundles]
cc-moss debug clean [--include-bundles]
```

- `debug on` 打开调试模式：用 `--ttl` 调整自动关闭时长（默认 `7d`），用 `--modules` 只追踪指定模块（例如 `slack,courier`）；需要带短片段对照排障时再显式加 `--include-snippets`（仍会先脱敏）。
- `debug tail` 按组件（`--component`）或链路编号（`--trace`）查看日志，加 `--follow` 持续滚动。
- `debug report` 输出时间窗口内（默认 `24h`）的诊断摘要，加 `--save` 另存成文件；`debug bundle` 打包完整 `.zip` 诊断包。
- `debug collect` 通过 SSH 一次拉取多台机器（如 `--hosts host-a,host-b`）的 24 小时摘要，加 `--bundles` 连同各机诊断包一起收回汇总。
- `debug clean` 清理已轮转的调试日志，加 `--include-bundles` 一并删掉历史诊断包。
- **临时环境变量覆盖**：单次命令或进程排障可直接设 `CC_MOSS_DEBUG=1`（全部模块）或 `CC_MOSS_DEBUG=slack,courier`（指定模块），无需改配置。

## 隐私

cc-moss 只在本机运行，不往任何地方发送关于你的数据。它保存：

- `~/.local/state/cc-moss/registry.db`：每个会话的 id、名字、目录、启动参数、进程 id、复用后端句柄（tmux / 实验性 rex）、经校验的 OSC 7501 状态、你的备注，以及最近一次提问的前 200 个字符（在选择器里显示）；还有最近 7 天的会话事件，不含提示词，权限提示的说明文字最多存 200 个字符。
- `~/.local/state/cc-moss/hook.log`：钩子的错误日志，最多 1 MB。
- `~/.local/state/cc-moss/daemon/`：守护进程的状态、心跳、日志、不含凭据的 Slack 状态快照（`slack-status.json`、在途回复 `slack-pending.json`、Owner 活跃私信线索 `slack-owner-dm-thread.json` 与本机缓存的机器人头像 `bot-avatar.*`），以及仅本机可读的 Web 控制台认证令牌 `web-token`（`0600`，macOS），日志各自最多 1 MB。
- `~/Library/Logs/cc-moss/`（macOS）或 `~/.local/state/cc-moss/logs/`（Linux）：常驻异常记录（上限 5 MiB）与按需开启的调试日志及诊断包（调试模式上限 50 MiB，默认 7 天自动关闭）；写入前自动脱敏，不含密钥与原始私信正文（见[调试模式与诊断报告](#调试模式与诊断报告)）。
- `~/.local/state/cc-moss/desktop/presence.json`：状态栏 App 写入的本机在场状态（是否锁屏或空闲，供 Slack 在场路由判断，不含按键记录）。
- `~/.local/state/cc-moss/moss/`：[Moss](#moss) 的家：它的人设、角色、决策、每天的日志、记忆、知识库、通讯录、本地 FTS5 索引 `brain.db`、给它读的会话一览、对话记录 `chat.jsonl`（超过 2000 行另存一份旧的），以及任务看板 `todos/`、定时任务 `cron/`、用户托管技能 `skills-user/`、成品发件箱 `outbox/` 与入站资料箱 `media-inbox/`（macOS）。
- `~/.local/state/cc-moss/audit.jsonl`：Moss 替你做过的事和 `cc-moss adopt` 的记录：时间、动作、对象、结果，只有你自己能读。
- `~/.local/state/cc-moss/asks/`：会话正在等你回答的题目（题目原文和选项，或要批准的操作的前 300 个字符）和答案；过期一小时后删掉。
- `~/.local/state/cc-moss/update.json`：上次检查新版本的时间和结果。
- `~/.local/state/cc-moss/search.db`：按内容找会话用的索引（[`cc-moss find`](#按说过的话找会话)）：只收你打的字和回复的正文，不收工具的输入输出、`!` 命令和它的输出、思考过程和附件；存进去之前先遮掉常见格式的密钥和令牌（同[预览的规则](#替会话接住问题)），还有 `DB_PASSWORD=…`、`"api_key": "…"` 这类密码和密钥的值、网址里的密码（`postgres://用户:***@…`）和私钥块的正文（不保证认得出所有秘密）；会话被清理时一起删掉，删掉的内容在文件里也会被覆盖。

状态目录只有你自己能读。它会读取 Claude Code 和 Antigravity 自己的会话文件，并在本机运行 `claude agents`、`ps` 和 `tmux`。默认只有两处会联网，外加一项由你主动开启的可选连接：

- **检查新版本**：打开选择器或运行 `doctor` 时，每天最多一次，用 `curl` 向`https://github.com/larrykoo711/cc-moss/releases/latest` 问一下它指向哪个版本。就是一个普通的 HTTPS 请求，不带任何关于你、你的会话或你这台机器的信息；在后台进行，3 秒没回应就放弃。状态栏 App 通过 `cc-moss update --check` 问同一个问题，每 6 小时最多一次（启动后不久、打开面板时、以及每 6 小时一次）。钩子和 `ls --json` 从不联网。在配置文件里写 `[update] check = false`（App 也照做）或设置 `CC_MOSS_NO_UPDATE_CHECK=1`（只管终端）即可关闭；关闭后你自己运行`cc-moss update` 照样能用。
- **安装你同意的东西**：`cc-moss install` 里的工具，以及 `cc-moss update` 下载的新版本。
- **可选的 Slack 本机直连**：默认关闭。只有你在 设置 ›「Slack」或 `cc-moss slack connect` 填入你自己的 Slack App 凭据后，守护进程才会通过 Socket Mode 直接连接 Slack 官方接口（无第三方中转服务器；凭据只存 macOS 钥匙串）。

[Moss](#moss) 是一个由你选定后端（Claude Code 或 Antigravity）运行的常驻会话：它用你本机对应的账号登录与 Anthropic、Google 或你切换的 API 供应商通信，和你自己开的会话一样；闲着的时候不发请求。管家模式下它读不到别的会话的对话，除非你在设置 ›「Moss」里打开「允许 Moss 搜索对话内容」（`[moss] search_history = true`，默认关）：那时它按你的问题去搜，找到的每个结果的一小段原话会随你的问题发给模型。不想要它，运行 `cc-moss moss stop`。

## 配置

可选，位于 `~/.config/cc-moss/config.toml`：

```toml
[claude]
permission_mode = "bypass"   # 新会话默认 bypass；"default" 改回每一步都先问你
default_args = ["--model", "opus"]   # 每次 `cc-moss new`（claude）都会带上
# config_dir = "~/.claude-work"   # 你在 shell 里设了 CLAUDE_CONFIG_DIR 时写这里：Moss 要避开的文件夹
#                                   （守护进程启动时读不到你的 shell；两边不一致时 `cc-moss doctor` 会提醒）

[agy]
permission_mode = "bypass"   # `cc-moss new --agent agy` 默认 bypass；"default" 改回普通模式
default_args = []            # 每次 `cc-moss new --agent agy` 都会带上
# config_dir = "~/.gemini"   # 你在 shell 里设了 GEMINI_CONFIG_DIR 时写这里

[naming]
host_prefix = true        # 默认开启：tmux 会话名为 <主机名>_<名字>，在多台机器间 ssh 时更好区分

[tmux]
socket = "work"           # tmux -L 的名字或 socket 路径；不设置则用默认 server

[ui]
icons = "auto"            # Nerd Font 图标："auto"（检测到 starship 时启用）、"nerd" 或 "text"
language = "auto"         # "auto"（跟随系统语言）、"en" 或 "zh"

[update]
check = true              # 检查新版本（选择器和 doctor 每天一次，App 每 6 小时一次）；false 关闭

[ask]
enabled = true            # 会话问你问题时，别处（命令行、App、Slack）也能答；没人接手时等于没开
wait_secs = 300           # 等别处的答案最多多少秒（1–590），等的时候终端里照样能答

[moss]
enabled = true            # Moss 一直开着（macOS）；false 关掉，cc-moss moss start|stop 改的就是它
backend = "claude"        # Moss 使用的后端助手："claude" 或 "agy"（互斥，切换需重启 Moss）
mode = "steward"          # 权限模式："steward"（管家，默认）或 "host"（主人，远程托管整机）
digest = true             # 把会话动态（断了、做完了）告诉 Moss；false 不告诉
actions = true            # Moss 可以请守护进程代办体检里的事；false 只说不做
daily_checkup = true      # 每天自动体检一次
daily_brief = true        # 每天的体检简报提醒你；false 只在要你拿主意时提醒
search_history = false    # 让 Moss 按说过的话搜你的会话（找到的片段会发给模型）

[host]
prevent_sleep = false        # 守护进程运行时通过 caffeinate 防止这台 Mac 自动休眠（不需要 sudo）
auto_restore_on_boot = false # 电脑重启登录后自动找回中断的会话（面向常开 Mac，默认关闭）
auto_restore_limit = 8       # 重启后单次最多自动找回的会话数（1–32）

[restore]
allowed_dirs = []            # 非空时仅允许这些绝对路径或 ~/... 目录（及其子目录）恢复，例如 ["~/work"]
denied_dirs = []             # 禁止恢复的目录（及其子目录），优先级始终高于 allowed_dirs
bypass_policy = "allow"      # "allow"（默认）、"strip"（恢复时剥离 bypass）或 "only_in_sandbox"（仅外部容器/沙箱内保留）
extra_keep_flags = []        # 恢复时额外保留的安全参数（不可突破安全黑名单与密钥过滤）
drop_flags = []              # 恢复时强制丢弃的参数（优先于内置白名单与 extra_keep_flags）

[multiplexer]
backend = "tmux"             # 用户会话复用后端："tmux"（默认）或 "rex"（实验性 opt-in；Moss 始终留在独立 tmux）
# rex_server = ""            # 可选：对应 `rex -S <server>` 的服务标签或地址

[sessions]
default_agent = "claude"  # `cc-moss new` 未指定 `--agent` 时的默认助手："claude" 或 "agy"
archive_after_days = 30   # 结束了多少天没动静的会话自动归档；0 关掉

[slack]
enabled = false           # 默认关闭；开启前需通过 `cc-moss slack connect` 或设置页保存钥匙串凭据
owner_user_id = ""        # 绑定唯一 Owner 的 Slack 成员 ID（U…/W…）；留空默认拒绝一切
allow_dm = true           # 是否允许已授权成员与 Moss 私信
allowed_user_ids = []     # 额外允许的成员 ID 列表；留空即仅允许 Owner
allowed_channel_ids = []  # 允许 @ 提及的频道 ID 列表（C…/G…）；留空即拒绝所有频道
alert_target = ""         # 主动通知目标频道 ID；留空发往 Owner 私信
home_channel_id = ""      # 专属汇报频道 ID（C…/G…），用于日常汇报、日报与告警；留空回退到 alert_target → Owner 私信
quiet_hours = ""          # 夜间安静时段（24 小时制 HH:MM-HH:MM，如 23:00-08:00），期间暂缓主动巡检打扰；留空关闭
presence_route = true     # 管家模式下，仅在锁屏或离开 Mac 后自动转推到 Slack
away_after_minutes = 10   # 判定离开的空闲分钟数（1–240）
forward_ask = true        # 管家模式下把会话提问与审批发成 Slack Block Kit（主人模式始终自动转发）
allow_host_commands = false  # 远程主人模式独立总闸（需已绑定 Owner 且 moss.mode = "host"）
join_intro = false           # 新加入白名单频道时发送简短入群介绍

[web]
enabled = true               # 随守护进程启停本机内嵌 Web 控制台（仅绑定 127.0.0.1）
port = 17420                 # 监听端口（1024–65535）
auto_open = false            # 守护进程启动时是否自动在浏览器打开
```

界面语言和上面的常用项都可以用命令改，不用打开文件：`cc-moss config set ui.language zh`（设回 `auto` 就重新跟随系统），`cc-moss config get ui.language` 查看当前值。加上 `--json` 输出 `{"schema":1,"ok":true,"key":"ui.language","value":"zh"}`，出错时是 `{"schema":1,"ok":false,"code":"unknown_key","error":"…"}`（`code` 还可能是 `bad_value`、`config`）。

<details>
<summary>环境变量</summary>

| 变量 | 作用 |
|---|---|
| `CC_MOSS_LANG` | `en` 或 `zh`，优先于 `[ui] language` 和系统语言 |
| `CC_MOSS_CONFIG` | 配置文件路径 |
| `CC_MOSS_STATE_DIR` | 登记表所在目录（默认 `$XDG_STATE_HOME/cc-moss` 或 `~/.local/state/cc-moss`） |
| `CC_MOSS_TMUX_SOCKET` | 同 `[tmux] socket` |
| `CC_MOSS_SLOT_ID`、`CC_MOSS_SESSION_ID`、`CC_MOSS_SESSION_NAME` | 由 `new`/`restore`/`restart` 注入受管会话，供 `whoami` 与防继承劫持校验使用 |
| `CC_MOSS_REX_BIN` | 可选：实验性 `rex` 后端使用的 `rex` 可执行文件路径（默认查找 `PATH`） |
| `REX_BLOCK`、`REX_SESSION` | 在 Rex 终端内运行时，供 `hook` 与 `whoami` 定位当前会话块 |
| `CC_MOSS_NO_UPDATE_CHECK` | 设为 `1` 关闭每天的新版本检查，同 `[update] check = false` |
| `CC_MOSS_DEBUG` | 临时开启调试日志：`1` 开启全部模块，或写逗号分隔的模块名（如 `slack,courier`） |
| `CLAUDE_CONFIG_DIR` | Claude Code 的 `settings.json` 所在目录（默认 `~/.claude`） |
| `GEMINI_CONFIG_DIR` | Antigravity（`agy`）的配置目录（默认 `~/.gemini`，钩子位于 `<dir>/config/hooks.json`） |
| `ZDOTDIR`、`STARSHIP_CONFIG`、`XDG_CONFIG_HOME` | 查找 `.zshrc`、starship 配置和 `~/.config` 时会遵循 |
| `NO_COLOR` | 输出不带颜色 |

所有中文地区（包括繁体中文地区）都使用简体中文界面。

</details>

## 常见问题

**装完后提示 `t: command not found`**

`t` 在 `~/.local/bin` 里，这个目录得在 PATH 上。zsh 用户新开一个终端就行（`cc-moss install` 在 `~/.zshenv` 里加好了）；其他 shell 在启动文件里加一行 `export PATH="$HOME/.local/bin:$PATH"`。`cc-moss doctor` 会告诉你缺了什么。

**我用 bash 或 fish**

`cc-moss install` 照样会装好钩子、tmux 和 starship 配置，不会动你的 shell 配置文件；想要这个提示符的话，自己在 shell 配置里加上 starship 的 init 那一行。`t` 和其他别名是普通命令，在 bash、fish 里一样能用，只要 `~/.local/bin` 在 PATH 上。

**升级后 `doctor` 说少了几个钩子**

新版本多了钩子：用来知道会话什么时候在等你确认，以及让别处能替会话答题。运行 `cc-moss setup`，它只补上缺的那几个，别的不动。

**有会话没被登记上**

运行 `cc-moss doctor`：它会检查钩子、tmux、提示符和各个工具，并告诉你每一项怎么修。

**我有好几台机器**

每台机器各有自己的登记表。`host_prefix` 默认开启，tmux 会话名带着 `<主机名>_` 前缀，ssh 过去也分得清。
