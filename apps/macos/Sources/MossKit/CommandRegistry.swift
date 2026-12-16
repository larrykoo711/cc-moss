import Foundation

/// Modifier flags normalized for `PanelKeyRouter` without depending on AppKit.
public struct ShortcutModifiers: OptionSet, Sendable, Equatable {
    public let rawValue: Int

    public init(rawValue: Int) {
        self.rawValue = rawValue
    }

    public static let command = ShortcutModifiers(rawValue: 1 << 0)
    public static let shift = ShortcutModifiers(rawValue: 1 << 1)
    public static let option = ShortcutModifiers(rawValue: 1 << 2)
    public static let control = ShortcutModifiers(rawValue: 1 << 3)
}

/// Snapshot of the panel's current focus and modal state for root-level shortcut routing.
public struct PanelKeyContext: Equatable, Sendable {
    public var imeComposing: Bool
    public var textInputFocused: Bool
    public var textHasSelection: Bool
    public var paletteOpen: Bool
    public var modalFormOpen: Bool
    public var onSessionsPage: Bool
    public var phaseReady: Bool

    public init(
        imeComposing: Bool = false,
        textInputFocused: Bool = false,
        textHasSelection: Bool = false,
        paletteOpen: Bool = false,
        modalFormOpen: Bool = false,
        onSessionsPage: Bool = true,
        phaseReady: Bool = true
    ) {
        self.imeComposing = imeComposing
        self.textInputFocused = textInputFocused
        self.textHasSelection = textHasSelection
        self.paletteOpen = paletteOpen
        self.modalFormOpen = modalFormOpen
        self.onSessionsPage = onSessionsPage
        self.phaseReady = phaseReady
    }
}

/// Panel-wide keyboard commands routed at the `KeyPanel` root.
public enum PanelKeyCommand: Equatable, Sendable {
    case openContextPalette
    case openGlobalPalette
    case togglePin
    case newSession
    case refresh
    case openSettings
    case openWebConsole
    case messageOrNote
    case copyCommand
    case quit
    case selectPage(Int)
}

/// Root-level `KeyPanel.performKeyEquivalent` routing decision.
public enum PanelKeyDecision: Equatable, Sendable {
    /// Execute the routed panel command and consume the event.
    case perform(PanelKeyCommand)
    /// Do not execute any command, but consume the event so it cannot leak
    /// through `super.performKeyEquivalent` into SwiftUI `.keyboardShortcut`
    /// handlers (such as `NavRail`'s `⌘1`/`⌘2`/`⌘3`/`⌘O`/`⌘,`).
    case suppress
    /// Pass the event through to `super.performKeyEquivalent` (plain typing,
    /// IME handling, standard text editing shortcuts `⌘C/V/X/A/Z`).
    case passThrough
}

/// Pure root-level keyboard router for `KeyPanel`.
///
/// Guards IME composition, plain typing, standard text editing shortcuts (`⌘C/V/X/A/Z`),
/// and modal forms while making panel-wide shortcuts consistent across Sessions,
/// ReplyLineView, Queue, and Moss (Steward & Host).
public enum PanelKeyRouter {
    public static func decide(
        charactersIgnoringModifiers: String,
        keyCode: UInt16 = 0,
        modifiers: ShortcutModifiers,
        context: PanelKeyContext
    ) -> PanelKeyDecision {
        if let command = route(
            charactersIgnoringModifiers: charactersIgnoringModifiers,
            keyCode: keyCode,
            modifiers: modifiers,
            context: context
        ) {
            return .perform(command)
        }
        // Consume plain-Command shortcuts bound on SwiftUI views (e.g. `NavRail` `.keyboardShortcut`)
        // whenever they are blocked by IME composition, a modal form, or an open command palette,
        // so `super.performKeyEquivalent` cannot leak them through.
        if modifiers == [.command] {
            let key = normalizedKey(charactersIgnoringModifiers: charactersIgnoringModifiers, keyCode: keyCode)
            if (context.imeComposing || context.modalFormOpen || context.paletteOpen),
               key == "1" || key == "2" || key == "3" || key == "o" {
                return .suppress
            }
            if context.imeComposing && key == "," {
                return .suppress
            }
        }
        return .passThrough
    }

    public static func route(
        charactersIgnoringModifiers: String,
        keyCode: UInt16 = 0,
        modifiers: ShortcutModifiers,
        context: PanelKeyContext
    ) -> PanelKeyCommand? {
        // First gate: never interfere with active IME composition.
        guard !context.imeComposing else { return nil }
        // Only plain Command (optionally + Shift) shortcuts belong to the panel.
        guard modifiers.contains(.command),
              !modifiers.contains(.control),
              !modifiers.contains(.option) else {
            return nil
        }

        let key = normalizedKey(charactersIgnoringModifiers: charactersIgnoringModifiers, keyCode: keyCode)
        let hasShift = modifiers.contains(.shift)

        // Settings and Quit remain reachable even when a form or palette is open.
        if !hasShift {
            switch key {
            case ",": return .openSettings
            case "q": return .quit
            default: break
            }
        }

        // Modal forms and confirm cards keep the keyboard to themselves.
        guard !context.modalFormOpen else { return nil }

        // Palette shortcuts work everywhere, including toggling/switching while open.
        if key == "p" && hasShift {
            return .openGlobalPalette
        }
        if key == "k" && !hasShift {
            return .openContextPalette
        }

        // While the command palette is open, block other panel shortcuts from leaking underneath.
        guard !context.paletteOpen else { return nil }

        // Standard editing keys (⌘C without shift, ⌘V, ⌘X, ⌘A, ⌘Z, ⌘⇧Z) never match below
        // and pass straight through to the focused NSTextView.
        if hasShift {
            if key == "c", context.onSessionsPage {
                return .copyCommand
            }
            return nil
        }

        switch key {
        case "p":
            return context.onSessionsPage ? .togglePin : nil
        case "n":
            return context.phaseReady ? .newSession : nil
        case "r":
            return .refresh
        case "o":
            return .openWebConsole
        case "1":
            return .selectPage(0)
        case "2":
            return .selectPage(1)
        case "3":
            return .selectPage(2)
        case "e":
            return (context.onSessionsPage && context.phaseReady) ? .messageOrNote : nil
        default:
            return nil
        }
    }

    private static func normalizedKey(charactersIgnoringModifiers: String, keyCode: UInt16) -> String {
        let lower = charactersIgnoringModifiers.lowercased()
        if !lower.isEmpty { return lower }
        switch keyCode {
        case 35: return "p"
        case 40: return "k"
        case 43: return ","
        case 45: return "n"
        case 15: return "r"
        case 31: return "o"
        case 14: return "e"
        case 8: return "c"
        case 12: return "q"
        case 18: return "1"
        case 19: return "2"
        case 20: return "3"
        default: return ""
        }
    }
}

/// Which mode the searchable command palette opened in.
public enum CommandPaletteMode: Equatable, Sendable {
    case context(sessionID: String)
    case global
}

/// Visual sections inside the command palette.
public enum CommandGroup: String, CaseIterable, Equatable, Sendable {
    case session
    case triage
    case actions
    case moss
    case assistant
    case navigation
    case app

    public func title(lang: Lang = L.lang) -> String {
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }
        switch self {
        case .session: return t("This Session", "当前会话")
        case .triage: return t("Needs You", "需要你")
        case .actions: return t("Actions", "快捷操作")
        case .moss: return "Moss"
        case .assistant: return t("Assistant", "助手")
        case .navigation: return t("Pages", "页面")
        case .app: return t("App", "应用")
        }
    }
}

/// Stable identifier for every command shown in `⌘K` and `⌘⇧P`.
public enum CommandID: Equatable, Hashable, Sendable {
    case sessionAction(RowAction)
    case sessionPin
    case nextNeedsYou
    case newSession
    case restoreAll
    case endAndArchive
    case openWebConsole
    case openMossTerminal
    case switchDefaultAgent
    case syncSkills
    case refresh
    case goSessions
    case goQueue
    case goMoss
    case openSettings
    case exportDiagnostics
    case copyDiagnosticSummary
    case openLogsFolder
    case openDiagnosticsSettings
}

/// Pure, view-independent description of one command palette item.
public struct CommandDescriptor: Identifiable, Equatable, Sendable {
    public var id: CommandID
    public var group: CommandGroup
    public var title: String
    public var subtitle: String?
    public var icon: String
    public var shortcut: String
    public var keywords: [String]
    public var disabled: Bool
    public var blocksInteraction: Bool
    public var help: String?

    public init(
        id: CommandID,
        group: CommandGroup,
        title: String,
        subtitle: String? = nil,
        icon: String,
        shortcut: String = "",
        keywords: [String] = [],
        disabled: Bool = false,
        blocksInteraction: Bool = false,
        help: String? = nil
    ) {
        self.id = id
        self.group = group
        self.title = title
        self.subtitle = subtitle
        self.icon = icon
        self.shortcut = shortcut
        self.keywords = keywords
        self.disabled = disabled
        self.blocksInteraction = blocksInteraction
        self.help = help
    }
}

/// Live application snapshot distilled into value inputs for building the global command catalog.
public struct CommandCatalogContext: Equatable, Sendable {
    public var phaseReady: Bool
    public var cliAvailable: Bool
    public var needsYouCount: Int
    public var restorableCount: Int
    public var restoreInFlight: Bool
    public var endArchivableSessionTitle: String?
    public var webConsoleEnabled: Bool
    public var webConsoleReason: String?
    public var isHostMode: Bool
    public var canOpenMoss: Bool
    public var currentDefaultAgent: AgentKind
    public var switchingDefaultAgent: Bool
    public var syncingToolkitSkills: Bool
    public var queueCount: Int
    public var currentPage: Int

    public init(
        phaseReady: Bool = true,
        cliAvailable: Bool = true,
        needsYouCount: Int = 0,
        restorableCount: Int = 0,
        restoreInFlight: Bool = false,
        endArchivableSessionTitle: String? = nil,
        webConsoleEnabled: Bool = false,
        webConsoleReason: String? = nil,
        isHostMode: Bool = false,
        canOpenMoss: Bool = false,
        currentDefaultAgent: AgentKind = .claude,
        switchingDefaultAgent: Bool = false,
        syncingToolkitSkills: Bool = false,
        queueCount: Int = 0,
        currentPage: Int = 0
    ) {
        self.phaseReady = phaseReady
        self.cliAvailable = cliAvailable
        self.needsYouCount = needsYouCount
        self.restorableCount = restorableCount
        self.restoreInFlight = restoreInFlight
        self.endArchivableSessionTitle = endArchivableSessionTitle
        self.webConsoleEnabled = webConsoleEnabled
        self.webConsoleReason = webConsoleReason
        self.isHostMode = isHostMode
        self.canOpenMoss = canOpenMoss
        self.currentDefaultAgent = currentDefaultAgent
        self.switchingDefaultAgent = switchingDefaultAgent
        self.syncingToolkitSkills = syncingToolkitSkills
        self.queueCount = queueCount
        self.currentPage = currentPage
    }
}

/// Global command catalog builder and pinyin-aware fuzzy search ranker.
public enum CommandRegistry {
    /// Plain-language short unavailability reason for the command palette's Web Console entry,
    /// avoiding legacy technical strings from `WebConsoleAvailability`.
    public static func plainWebConsoleReason(
        status: MossStatus?,
        cliAvailable: Bool,
        lang: Lang = L.lang
    ) -> String? {
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }
        guard cliAvailable else {
            return t("Finish installing cc-moss in Terminal first.", "先装好终端里的 cc-moss。")
        }
        guard let status else {
            return t("Checking Moss status…", "正在查看 Moss 状态…")
        }
        guard status.enabled else {
            return t("Turn on Moss and Host mode in Settings.", "先在设置里开启 Moss 主人模式。")
        }
        guard status.mode == .host else {
            return t("Available when Moss runs in Host mode.", "开启主人模式后可用。")
        }
        guard status.daemonRunning else {
            return t("Start the background service in Settings first.", "先在设置里启动后台服务。")
        }
        guard status.webEnabled else {
            return t("Web Console is turned off in settings.", "控制台已在设置中关闭。")
        }
        return nil
    }

    public static func globalCommands(
        context: CommandCatalogContext,
        lang: Lang = L.lang
    ) -> [CommandDescriptor] {
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }

        let nextNeedsBlocked = context.needsYouCount == 0
        let nextNeedsSubtitle: String? = context.needsYouCount > 0
            ? t(
                context.needsYouCount == 1 ? "1 waiting" : "\(context.needsYouCount) waiting",
                "\(context.needsYouCount) 个在等你"
            )
            : nil

        let newSessionBlocked = !context.phaseReady

        let restoreBlocked = !context.phaseReady || context.restorableCount == 0 || context.restoreInFlight
        let restoreSubtitle: String? = if context.restoreInFlight {
            t("Bringing back…", "正在找回…")
        } else if context.restorableCount > 0 {
            t("\(context.restorableCount) stopped", "\(context.restorableCount) 个断了")
        } else {
            nil
        }
        let restoreHelp: String = if context.restoreInFlight {
            t("Bringing stopped sessions back now.", "正在把断了的会话找回来。")
        } else if context.restorableCount > 0 {
            t("Bring back recently stopped sessions.", "把最近断了的会话一起找回来。")
        } else {
            t("No stopped sessions to bring back.", "没有断了的会话需要找回。")
        }

        let endArchiveBlocked = !context.phaseReady || context.endArchivableSessionTitle == nil

        let webBlocked = !context.webConsoleEnabled
        let webHelp: String = if context.webConsoleEnabled {
            t("View Moss tasks, memory, and activity in browser.", "在浏览器查看 Moss 的任务、记忆和记录。")
        } else if let reason = context.webConsoleReason, !reason.isEmpty {
            reason
        } else {
            t("Available when Moss runs in Host mode.", "开启主人模式后可用。")
        }

        let mossTerminalBlocked = !context.cliAvailable || (!context.isHostMode && !context.canOpenMoss)

        let nextAgent: AgentKind = context.currentDefaultAgent == .claude ? .agy : .claude
        let cliBlocked = !context.cliAvailable

        let switchAgentBlocked = cliBlocked || context.switchingDefaultAgent
        let switchAgentSubtitle: String = context.switchingDefaultAgent
            ? t("Switching…", "切换中…")
            : t("Switch to \(nextAgent.displayName)", "切到 \(nextAgent.displayName)")
        let switchAgentHelp: String = if cliBlocked {
            t("Install cc-moss in Terminal to switch assistants.", "装好终端里的 cc-moss 后就能切换。")
        } else if context.switchingDefaultAgent {
            t("Switching default assistant now.", "正在切换默认助手。")
        } else {
            t("Use \(nextAgent.displayName) by default for new sessions.", "新建会话时默认改用 \(nextAgent.displayName)。")
        }

        let syncSkillsBlocked = cliBlocked || context.syncingToolkitSkills
        let syncSkillsSubtitle: String? = context.syncingToolkitSkills
            ? t("Syncing…", "同步中…")
            : nil
        let syncSkillsHelp: String = if cliBlocked {
            t("Install cc-moss in Terminal to sync skills.", "装好终端里的 cc-moss 后就能同步。")
        } else if context.syncingToolkitSkills {
            t("Syncing built-in assistant skills now.", "正在同步内置助手技能。")
        } else {
            t("Update built-in skills without overwriting yours.", "更新内置助手技能，不会覆盖你改过的版本。")
        }

        let queueSubtitle: String? = if context.queueCount > 0 {
            t("\(context.queueCount) waiting", "\(context.queueCount) 件在等你")
        } else if context.currentPage == 1 {
            t("Current", "当前页面")
        } else {
            nil
        }

        return [
            CommandDescriptor(
                id: .nextNeedsYou,
                group: .triage,
                title: t("Jump to Needs You", "跳到需要你"),
                subtitle: nextNeedsSubtitle,
                icon: "hand.raised",
                keywords: ["needs you", "attention", "waiting", "permission", "question", "需要你", "待处理", "等你", "同意", "问题"],
                disabled: nextNeedsBlocked,
                blocksInteraction: nextNeedsBlocked,
                help: nextNeedsBlocked
                    ? t("No sessions are waiting on you.", "没有需要你的会话。")
                    : t("Jump to the next session waiting on you.", "跳到下一个在等你的会话。")
            ),
            CommandDescriptor(
                id: .newSession,
                group: .actions,
                title: t("New Session", "新建会话"),
                icon: "plus",
                shortcut: "⌘N",
                keywords: ["new", "create", "start", "session", "新建", "创建", "开会话"],
                disabled: newSessionBlocked,
                blocksInteraction: newSessionBlocked,
                help: newSessionBlocked
                    ? t("Available once sessions finish loading.", "列表准备好后就可以新建。")
                    : t("Start a new session in a folder.", "在选定文件夹里开一个新会话。")
            ),
            CommandDescriptor(
                id: .restoreAll,
                group: .actions,
                title: t("Bring All Back", "全部找回"),
                subtitle: restoreSubtitle,
                icon: "arrow.counterclockwise",
                keywords: ["restore", "bring back", "recover", "interrupted", "找回", "恢复", "断了", "中断"],
                disabled: restoreBlocked,
                blocksInteraction: restoreBlocked,
                help: restoreHelp
            ),
            CommandDescriptor(
                id: .endAndArchive,
                group: .actions,
                title: t("End and Archive", "结束并归档"),
                subtitle: context.endArchivableSessionTitle,
                icon: "archivebox",
                keywords: ["end", "archive", "finish", "stop", "结束", "归档", "收起"],
                disabled: endArchiveBlocked,
                blocksInteraction: endArchiveBlocked,
                help: endArchiveBlocked
                    ? t("Select an idle running session first.", "先选中一个空闲运行中的会话。")
                    : t("End this idle session and archive it after confirming.", "结束当前空闲会话并收进归档，会先向你确认。")
            ),
            CommandDescriptor(
                id: .refresh,
                group: .actions,
                title: t("Refresh List", "刷新列表"),
                icon: "arrow.clockwise",
                shortcut: "⌘R",
                keywords: ["refresh", "reload", "sync", "刷新", "重载", "列表"],
                help: t("Reload sessions and Moss status now.", "立刻重新读取会话与 Moss 状态。")
            ),
            CommandDescriptor(
                id: .openWebConsole,
                group: .moss,
                title: t("Open Web Console", "打开控制台"),
                icon: "globe",
                shortcut: context.webConsoleEnabled ? "⌘O" : "",
                keywords: ["web", "console", "browser", "dashboard", "moss", "控制台", "网页", "浏览器"],
                disabled: webBlocked,
                blocksInteraction: webBlocked,
                help: webHelp
            ),
            CommandDescriptor(
                id: .openMossTerminal,
                group: .moss,
                title: t("Open Moss in Terminal", "在终端打开 Moss"),
                subtitle: context.isHostMode ? t("Host mode", "主人模式") : nil,
                icon: "terminal",
                keywords: ["moss", "terminal", "open", "attach", "host", "终端", "打开", "小莫"],
                disabled: mossTerminalBlocked,
                blocksInteraction: mossTerminalBlocked,
                help: mossTerminalBlocked
                    ? t("Turn on Moss to open it in Terminal.", "开启 Moss 后就能在终端里打开。")
                    : t("Open Moss directly in your terminal.", "在终端里直接打开 Moss 窗口。")
            ),
            CommandDescriptor(
                id: .switchDefaultAgent,
                group: .assistant,
                title: t("Switch Assistant", "切换默认助手"),
                subtitle: switchAgentSubtitle,
                icon: "arrow.left.arrow.right",
                keywords: ["switch", "agent", "assistant", "claude", "antigravity", "agy", "default", "切换", "助手", "默认"],
                disabled: switchAgentBlocked,
                blocksInteraction: switchAgentBlocked,
                help: switchAgentHelp
            ),
            CommandDescriptor(
                id: .syncSkills,
                group: .assistant,
                title: t("Sync Assistant Skills", "同步助手技能"),
                subtitle: syncSkillsSubtitle,
                icon: "arrow.triangle.2.circlepath",
                keywords: ["sync", "skills", "update", "assistant", "toolkit", "同步", "更新", "技能", "助手"],
                disabled: syncSkillsBlocked,
                blocksInteraction: syncSkillsBlocked,
                help: syncSkillsHelp
            ),
            CommandDescriptor(
                id: .goSessions,
                group: .navigation,
                title: t("Show Sessions", "查看会话"),
                subtitle: context.currentPage == 0 ? t("Current", "当前页面") : nil,
                icon: "rectangle.stack",
                shortcut: "⌘1",
                keywords: ["sessions", "list", "home", "会话", "列表", "首页"],
                help: t("Switch to the Sessions page.", "切换到会话列表页。")
            ),
            CommandDescriptor(
                id: .goQueue,
                group: .navigation,
                title: t("Show To Do", "查看待处理"),
                subtitle: queueSubtitle,
                icon: "tray.full",
                shortcut: "⌘2",
                keywords: ["todo", "queue", "asks", "pending", "待处理", "排队", "问题"],
                help: t("Switch to the To Do page.", "切换到待处理页，逐件回应。")
            ),
            CommandDescriptor(
                id: .goMoss,
                group: .navigation,
                title: t("Open Moss", "打开 Moss"),
                subtitle: context.currentPage == 2 ? t("Current", "当前页面") : nil,
                icon: "bubble.left.and.text.bubble.right",
                shortcut: "⌘3",
                keywords: ["moss", "page", "steward", "host", "小莫", "页面"],
                help: t("Switch to the Moss page.", "切换到 Moss 页面。")
            ),
            CommandDescriptor(
                id: .openSettings,
                group: .app,
                title: t("Open Settings", "打开设置"),
                icon: "gearshape",
                shortcut: "⌘,",
                keywords: ["settings", "preferences", "options", "设置", "偏好", "选项"],
                help: t("Open the cc-moss Settings window.", "打开 cc-moss 设置窗口。")
            ),
            CommandDescriptor(
                id: .exportDiagnostics,
                group: .app,
                title: t("Export Diagnostic Bundle…", "导出诊断包…"),
                icon: "archivebox",
                keywords: ["debug", "diagnostics", "export", "bundle", "zip", "log", "诊断", "导出", "日志", "排障"],
                disabled: cliBlocked,
                blocksInteraction: cliBlocked,
                help: cliBlocked
                    ? t("Finish installing cc-moss in Terminal first.", "先装好终端里的 cc-moss。")
                    : t("Save a redacted ZIP of recent logs and reveal it in Finder.", "导出脱敏日志压缩包并在访达中显示。")
            ),
            CommandDescriptor(
                id: .copyDiagnosticSummary,
                group: .app,
                title: t("Copy Diagnostic Summary", "复制诊断摘要"),
                icon: "doc.on.clipboard",
                keywords: ["debug", "diagnostics", "report", "summary", "copy", "诊断", "摘要", "报告", "复制"],
                disabled: cliBlocked,
                blocksInteraction: cliBlocked,
                help: cliBlocked
                    ? t("Finish installing cc-moss in Terminal first.", "先装好终端里的 cc-moss。")
                    : t("Copy a redacted 24-hour diagnostic digest.", "复制最近 24 小时的脱敏诊断摘要。")
            ),
            CommandDescriptor(
                id: .openLogsFolder,
                group: .app,
                title: t("Open Logs Folder", "打开日志目录"),
                icon: "folder",
                keywords: ["logs", "finder", "debug", "diagnostics", "日志", "目录", "访达"],
                help: t("Reveal the local cc-moss logs folder in Finder.", "在访达中打开本地日志目录。")
            ),
            CommandDescriptor(
                id: .openDiagnosticsSettings,
                group: .app,
                title: t("Diagnostics Settings…", "诊断设置…"),
                icon: "stethoscope",
                keywords: ["debug", "diagnostics", "settings", "调试", "诊断", "设置"],
                help: t("Open Debug Mode and diagnostics settings.", "打开调试模式与诊断设置。")
            ),
        ]
    }

    /// Multi-word AND fuzzy search across command titles, pinyin / initials, subtitles, keywords, and shortcuts.
    ///
    /// Rank tiers:
    /// - 0: title prefix
    /// - 1: word start, word/pinyin initials, or contiguous pinyin prefix
    /// - 2: title substring
    /// - 3: subtitle, keyword, or shortcut hit
    /// - 4: ordered fuzzy subsequence on title / title pinyin
    ///
    /// Within the same tier, interactive commands rank ahead of `blocksInteraction` items,
    /// preserving registration order on ties.
    public static func search(_ query: String, in commands: [CommandDescriptor]) -> [CommandDescriptor] {
        let terms = query.lowercased().split(whereSeparator: \.isWhitespace).map(String.init)
        guard !terms.isEmpty else { return commands }

        struct Scored {
            let command: CommandDescriptor
            let worstRank: Int
            let totalRank: Int
            let index: Int
        }

        var scored: [Scored] = []
        scored.reserveCapacity(commands.count)

        for (index, command) in commands.enumerated() {
            let prepared = PreparedText(command: command)
            var worst = 0
            var total = 0
            var matchedAll = true
            for term in terms {
                guard let rank = Self.rank(term, against: prepared) else {
                    matchedAll = false
                    break
                }
                worst = max(worst, rank)
                total += rank
            }
            if matchedAll {
                scored.append(Scored(command: command, worstRank: worst, totalRank: total, index: index))
            }
        }

        return scored.sorted { a, b in
            if a.worstRank != b.worstRank { return a.worstRank < b.worstRank }
            if a.command.blocksInteraction != b.command.blocksInteraction {
                return !a.command.blocksInteraction
            }
            if a.totalRank != b.totalRank { return a.totalRank < b.totalRank }
            return a.index < b.index
        }.map(\.command)
    }

    /// First command index that can be highlighted and executed with Return.
    public static func firstInteractiveIndex(in commands: [CommandDescriptor]) -> Int? {
        commands.firstIndex { !$0.blocksInteraction }
    }

    /// Next command index when stepping with ↑ / ↓, skipping `blocksInteraction` entries.
    public static func nextInteractiveIndex(
        from current: Int?,
        step: Int,
        in commands: [CommandDescriptor]
    ) -> Int? {
        let count = commands.count
        guard count > 0 else { return nil }
        let dir = step >= 0 ? 1 : -1
        var next = ((current ?? (dir > 0 ? -1 : count)) + dir + count) % count
        for _ in 0..<count {
            if !commands[next].blocksInteraction {
                return next
            }
            next = (next + dir + count) % count
        }
        return nil
    }

    private struct PreparedKeyword {
        let lower: String
        let words: [SearchIndex.Word]
        let initials: String
    }

    private struct PreparedText {
        let titleLower: String
        let titleWords: [SearchIndex.Word]
        let titleInitials: String
        let titlePinyinJoined: String
        let subtitleLower: String?
        let subtitleWords: [SearchIndex.Word]
        let subtitleInitials: String
        let keywords: [PreparedKeyword]
        let shortcutLower: String

        init(command: CommandDescriptor) {
            self.titleLower = command.title.lowercased()
            let words = SearchIndex.words(command.title)
            self.titleWords = words
            self.titleInitials = String(words.compactMap(\.text.first))
            self.titlePinyinJoined = words.map(\.text).joined()
            if let subtitle = command.subtitle, !subtitle.isEmpty {
                self.subtitleLower = subtitle.lowercased()
                let subWords = SearchIndex.words(subtitle)
                self.subtitleWords = subWords
                self.subtitleInitials = String(subWords.compactMap(\.text.first))
            } else {
                self.subtitleLower = nil
                self.subtitleWords = []
                self.subtitleInitials = ""
            }
            self.keywords = command.keywords.map { raw in
                let lower = raw.lowercased()
                let kwWords = SearchIndex.words(lower)
                return PreparedKeyword(
                    lower: lower,
                    words: kwWords,
                    initials: String(kwWords.compactMap(\.text.first))
                )
            }
            self.shortcutLower = command.shortcut.lowercased()
        }
    }

    private static func rank(_ term: String, against item: PreparedText) -> Int? {
        if item.titleLower.hasPrefix(term) {
            return 0
        }
        if matchesWordStartOrPinyin(term, words: item.titleWords, initials: item.titleInitials) {
            return 1
        }
        if item.titleLower.contains(term) {
            return 2
        }
        if let sub = item.subtitleLower {
            if sub.contains(term) || matchesWordStartOrPinyin(term, words: item.subtitleWords, initials: item.subtitleInitials) {
                return 3
            }
        }
        if !item.shortcutLower.isEmpty, item.shortcutLower.contains(term) {
            return 3
        }
        for keyword in item.keywords {
            if keyword.lower.contains(term) {
                return 3
            }
            if matchesWordStartOrPinyin(term, words: keyword.words, initials: keyword.initials) {
                return 3
            }
        }
        if isSubsequence(term, of: item.titleLower)
            || (term.count >= 2 && isSubsequence(term, of: item.titlePinyinJoined))
        {
            return 4
        }
        return nil
    }

    private static func matchesWordStartOrPinyin(
        _ term: String,
        words: [SearchIndex.Word],
        initials: String
    ) -> Bool {
        guard !words.isEmpty else { return false }
        if words.contains(where: { $0.text.hasPrefix(term) }) {
            return true
        }
        if term.count >= 2, initials.contains(term) {
            return true
        }
        for startIdx in words.indices {
            var rest = Substring(term)
            var matchedAny = false
            for w in words[startIdx...] {
                guard !rest.isEmpty else { break }
                if rest.hasPrefix(w.text) {
                    rest = rest.dropFirst(w.text.count)
                    matchedAny = true
                } else if w.text.hasPrefix(rest) {
                    rest = ""
                    matchedAny = true
                } else {
                    matchedAny = false
                    break
                }
            }
            if rest.isEmpty && matchedAny {
                return true
            }
        }
        return false
    }

    private static func isSubsequence(_ needle: String, of haystack: String) -> Bool {
        var idx = haystack.startIndex
        for ch in needle {
            guard let found = haystack[idx...].firstIndex(of: ch) else { return false }
            idx = haystack.index(after: found)
        }
        return !needle.isEmpty
    }
}
