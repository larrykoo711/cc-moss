<p align="center">
  <img src="docs/assets/banner.zh-CN.svg" alt="cc-moss：文明会延续，对话也是。" width="100%">
</p>

<p align="center">
  <b>简体中文</b> · <a href="README.en.md">English</a>
</p>

<p align="center">
  <a href="https://github.com/larrykoo711/cc-moss/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/larrykoo711/cc-moss?style=flat-square&color=FF5A3C&label=%E7%89%88%E6%9C%AC"></a>
  <img alt="macOS · Linux" src="https://img.shields.io/badge/macOS%20%C2%B7%20Linux-71717a?style=flat-square">
  <a href="LICENSE"><img alt="MIT" src="https://img.shields.io/badge/%E5%BC%80%E6%BA%90-MIT-3b82f6?style=flat-square"></a>
  <a href="https://cc-moss.larrykoo.com/"><img alt="官网" src="https://img.shields.io/badge/%E5%AE%98%E7%BD%91-cc--moss.larrykoo.com-18181b?style=flat-square"></a>
</p>

---

电脑突然重启，编辑器崩了，或者手一滑关掉了终端。

刚才开着的那几个 Claude Code 或 Antigravity（`agy`）会话，一下子都不见了。哪个在改登录页、哪个在查 bug、哪个跑到一半在等你回话？只能一份份翻记录，慢慢回忆。

**cc-moss 是个小工具，专门对付这件事**。它在后台默默记下你的每一个 Claude Code 和 Google Antigravity（`agy`）会话；出了意外，一条命令，全部回来，回到原来的目录，接上原来的对话。

<p align="center">
  <img src="docs/assets/picker.zh-CN.svg" alt="cc-moss 的会话面板" width="92%">
</p>

## 它能帮你做什么

- **什么都不用记**：你照常用 Claude Code 或 Antigravity（`agy`），cc-moss 自己会把每个会话登记好。
- **出了意外，一键找回**：崩溃、重启之后运行 `cc-moss restore`，每个会话回到原处，对话从断开的地方接着聊。
- **所有会话，一眼看清**：敲一个 `t`，Claude Code 和 `agy` 会话一起按项目排好，谁在干活、谁在等你、谁断开了，清清楚楚。
- **给会话留张便条**：写一句「在做什么、停在哪」，第二天打开就知道从哪继续。
- **常驻小助手 Moss（Mac）**：可以在 Claude Code 和 Antigravity 之间二选一运行（切换自动重启，记忆共用）；默认以**管家模式**只看会话、动手前先问你，需要远程托管时可切到**主人模式**；自带四支柱本地大脑（人设与角色、分作用域记忆 + FTS5、知识库、通讯录），私人记忆与群聊严格隔离。
- **Slack 本机直连（Mac，可选）**：用你自己的 Slack App 通过 Socket Mode 从 Mac 直连 Slack，没有中转服务器，凭据留在 macOS 钥匙串里。离开电脑时自动把提醒和问题转到 Slack；主人模式下会话提问、高危 Step-Up 与技能自进化提案全部通过原生 Slack 按钮由 Owner 审批。
- **本机内嵌 Web 控制台（零依赖单二进制）**：守护进程自带仅监听 `127.0.0.1:17420` 的观察与治理台（`cc-moss moss web` 或从状态栏齿轮菜单打开），采用浮岛内嵌画布与明暗双模，提供「概览、任务看板、知识瀑布流（含群聊换位视角镜）、通讯名片墙、纯只读审计与全机全局技能管理」六大视图；全部审批仍只走 Slack Owner，本机令牌 `0600` 隔离于 Agent 之外。
- **面向多 Agent 编排与脚本**：提供 `cc-moss wait`、零轮询实时事件流 `events --follow`、自省 `whoami` 和零漂移内置技能 `cc-moss skill`，并配有零信任 `[restore]` 恢复护栏与实验性 Rex 多路复用后端。

不用背快捷键：打字就是搜索，方向键挑，回车进去。界面跟着你的系统语言走，中文、英文都有。

## 状态栏 App（Mac）

Mac 上还多一个住在菜单栏里的小 App，连终端都不用打开，抬眼就知道会话们过得怎么样。

<p align="center">
  <img src="docs/assets/app-panel.zh-CN.png" alt="状态栏 App 的会话面板" width="420">
</p>

- **图标会动**：有会话在忙、在等你，菜单栏图标就动起来；嫌它晃眼，可以让它安安静静，只在状态变了时换个样子。
- **一个面板，全部会话**：点图标，或在哪儿都连按两下 ⌃，需要你回应的会话会自动置顶在「需要你」分诊区（清晰标出「等你同意」「有个问题」「等你回话」），配合 5 档筛选条与按项目分组；回车就在你的终端里打开（系统终端、Ghostty、Rex 等都行），断了的点一下找回来；运行中有子任务、定时任务或后台任务时，状态图标右下角自动叠角标，悬停即看明细；新建会话、写便条、给会话发句话，也都在这里。
- **键盘优先与拖拽授权**：在面板任意页面（含待处理与 Moss 主人模式页）随时按 `⌘K` 搜当前会话操作、按 `⌘⇧P` 唤出跨页全局命令面板（跳到需要你、打开控制台 `⌘O`、切换默认助手、同步助手技能等）；辅助功能与完全磁盘访问支持直接把图标拖进系统设置一键授权，欢迎引导和设置页也能随时查看并一键更新内置助手技能。
- **有事才叫你**：会话需要你确认或者突然断了，它会告诉你。通知中心和小莫二选一，同一件事不会被说两遍。
- **不进终端也能答**：会话问你选择题、或者要你同意一个操作时，在面板或小莫那里点一下就答了，会话接着往下做。
- **小莫**：一颗住在桌面角落的小石头，用表情告诉你会话们怎么样了。安静、日常、积极三种性子任选，想的话还能让它轻响一声，或者把消息念给你听。
- **Moss 与 Slack**：在面板里随时和 Moss 聊天、让它做体检或只读排查（`moss inspect`）；在 设置 ›「Moss」里切换 Claude Code / Antigravity 后端和管家/主人模式，在 设置 ›「Slack」里配置 `Owner`、私信与频道白名单、在场路由与远程审批。
- **重启之后不慌**：电脑重启后，它第一时间告诉你「有 3 个会话断了」，点一下全部回来。

想细看？[使用手册里的状态栏 App 一章](docs/guide.md#状态栏-app)把快捷键、Moss 和 Slack 设置都讲清楚了。

## 三步装好

```sh
brew install larrykoo711/tap/cc-moss
cc-moss install
cc-moss doctor
```

`install` 会先把要改的每一处给你看，你同意了才动手。它只在你的配置里**追加**，不会覆盖你原来的设置，改过的文件都留了备份。缺什么工具（比如 tmux），它会告诉你，问过你再帮你装上。最后的 `doctor` 会逐项检查，哪里没弄好就告诉你怎么修。

Mac 上，`install` 还会问你要不要把状态栏 App 放进「应用程序」文件夹，点头它就出现在菜单栏里了；以后 `cc-moss update` 会让命令行和 App 一起升级。Linux 上是纯终端版，上面这些终端功能一样不少。

需要：一台 Mac 或 Linux 电脑，装好了 [Claude Code](https://code.claude.com/docs) 或 Google Antigravity（`agy`）（也可同时使用）。没有 Homebrew？也可以[下载安装包或从源码安装](docs/guide.md#安装)。

## 平时怎么用

记住这几条就够了：

| 你想… | 就这样 |
|---|---|
| 看看都有哪些会话 | 敲 `t` |
| 开一个新会话 | `cc-moss new 名字`，例如 `cc-moss new 登录页`（加 `--agent agy` 启动 Antigravity） |
| 意外之后全部找回 | `cc-moss restore` |
| 给指定助手装钩子 | `cc-moss setup --agent all`（或 `claude` / `agy`） |
| 查看或维护 Moss 大脑 | `cc-moss moss brain status` / `recall` / `record` / `kb` / `contact` |
| 打开本机 Web 控制台 / 管理任务看板 | `cc-moss moss web` · `cc-moss moss todo list` / `add` / `move` |
| 等待会话空闲或订阅实时事件 | `cc-moss wait 名字 --until idle` · `cc-moss events --follow --json` |
| 识别当前会话 / 管理助手内置技能 | `cc-moss whoami` · `cc-moss skill status` / `setup` / `show` |

<table>
  <tr>
    <td width="50%"><img src="docs/assets/picker-restore.zh-CN.svg" alt="一个中断了的会话"></td>
    <td width="50%"><img src="docs/assets/picker-menu.zh-CN.svg" alt="会话菜单"></td>
  </tr>
  <tr>
    <td align="center"><sub>断开的会话还留着你的便条和最后一句话，回车就能接着聊</sub></td>
    <td align="center"><sub>按 → 打开菜单：进入、写便条、结束会话</sub></td>
  </tr>
</table>

有新版本时，面板最上面会提醒你，选中回车就能升级。

## 你的数据

所有记录（包括 Moss 的本地大脑和记忆索引）只存在你自己的电脑上，不上传，也没有任何统计。默认唯一的联网，是每天最多一次去 GitHub 问一句「有没有新版本」，不带任何关于你的信息，[随时可以关掉](docs/guide.md#隐私)。如果你主动连接了自己的 Slack App，守护进程会通过 Socket Mode 从本机直连 Slack（无中转服务器，凭据保存在 macOS 钥匙串里）。

## 不想用了

```sh
cc-moss install --uninstall
brew uninstall cc-moss
```

第一步把它加过的东西全部拿掉（Mac 上连状态栏 App 一起），改过的文件恢复原样；第二步再删掉程序本身。

## 想了解更多

- [使用手册](docs/guide.md)：全部命令、配置项、工作原理，以及它和其他做法有什么不同
- [状态栏 App](docs/guide.md#状态栏-app)：面板快捷键、通知、小莫和它的声音
- [常见问题](docs/guide.md#常见问题)：装完敲 `t` 没反应？用的是 bash？这里都有
- [更新记录](CHANGELOG.md)
- 想一起改进它？欢迎看看[参与指南](CONTRIBUTING.zh-CN.md)

## 为什么叫 MOSS？

MOSS 是《流浪地球》里的人工智能，它的使命是让人类文明延续下去。cc-moss 的使命小得多：不管你的电脑遇到了什么，让你和 AI 助手的对话延续下去。

---

<sub>[MIT](LICENSE) 开源。cc-moss 是个人独立项目，与 Anthropic 或 Google 没有关联。</sub>
