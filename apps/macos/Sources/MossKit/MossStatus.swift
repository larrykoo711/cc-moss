import Foundation

/// Live `moss-kube` operational snapshot attached to `moss status --json` in Host mode.
public struct MossKubeStatus: Equatable, Sendable {
    public var botName: String?
    public var botAvatarPath: String?
    public var slackEnabled: Bool
    public var slackConnected: Bool
    public var slackWorkspace: String?
    public var slackFileScopesReady: Bool
    public var slackKeychainLocked: Bool
    public var slackError: String?
    public var todosDoing: Int
    public var todosOpen: Int
    public var pendingApprovals: Int
    public var warmWorkers: Int
    public var warmWorkerMaxMins: Int
    public var patrolLastAt: Date?
    public var patrolQuietHours: Bool
    public var patrolQuietWindow: String?
    public var patrolQuotaState: String?
    public var trackedSessions: Int
    public var nudgedCount: Int
    public var archivedCount: Int
    public var hourlyActivity: [Int]
    public var hasMemoryFile: Bool
    public var memoryPct: Int
    public var indexedDocs: Int
    public var journalEntries: Int

    public init(
        botName: String? = nil,
        botAvatarPath: String? = nil,
        slackEnabled: Bool = false,
        slackConnected: Bool = false,
        slackWorkspace: String? = nil,
        slackFileScopesReady: Bool = false,
        slackKeychainLocked: Bool = false,
        slackError: String? = nil,
        todosDoing: Int = 0,
        todosOpen: Int = 0,
        pendingApprovals: Int = 0,
        warmWorkers: Int = 0,
        warmWorkerMaxMins: Int = 0,
        patrolLastAt: Date? = nil,
        patrolQuietHours: Bool = false,
        patrolQuietWindow: String? = nil,
        patrolQuotaState: String? = nil,
        trackedSessions: Int = 0,
        nudgedCount: Int = 0,
        archivedCount: Int = 0,
        hourlyActivity: [Int] = [],
        hasMemoryFile: Bool = false,
        memoryPct: Int = 0,
        indexedDocs: Int = 0,
        journalEntries: Int = 0
    ) {
        self.botName = botName?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
        self.botAvatarPath = botAvatarPath?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
        self.slackEnabled = slackEnabled
        self.slackConnected = slackConnected
        self.slackWorkspace = slackWorkspace?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
        self.slackFileScopesReady = slackFileScopesReady
        self.slackKeychainLocked = slackKeychainLocked
        self.slackError = slackError?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
        self.todosDoing = max(0, todosDoing)
        self.todosOpen = max(0, todosOpen)
        self.pendingApprovals = max(0, pendingApprovals)
        self.warmWorkers = max(0, warmWorkers)
        self.warmWorkerMaxMins = max(0, warmWorkerMaxMins)
        self.patrolLastAt = patrolLastAt
        self.patrolQuietHours = patrolQuietHours
        self.patrolQuietWindow = patrolQuietWindow?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
        self.patrolQuotaState = patrolQuotaState?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
        self.trackedSessions = max(0, trackedSessions)
        self.nudgedCount = max(0, nudgedCount)
        self.archivedCount = max(0, archivedCount)
        self.hourlyActivity = hourlyActivity.prefix(24).map { max(0, $0) }
        self.hasMemoryFile = hasMemoryFile
        self.memoryPct = min(100, max(0, memoryPct))
        self.indexedDocs = max(0, indexedDocs)
        self.journalEntries = max(0, journalEntries)
    }

    /// True when any moss-kube subsystem needs the user's attention.
    public var needsAttention: Bool {
        pendingApprovals > 0
            || slackKeychainLocked
            || (slackEnabled && !slackConnected)
            || (patrolQuotaState.map { !$0.caseInsensitiveCompare("ok").isSame } ?? false)
    }
}

private extension String {
    var nilIfEmpty: String? { isEmpty ? nil : self }
}

private extension ComparisonResult {
    var isSame: Bool { self == .orderedSame }
}

/// The answer of `cc-moss moss status --json` (schema 1): whether Moss is
/// switched on, whether it runs, since when and how often it restarted.
public struct MossStatus: Equatable, Sendable {
    public var enabled: Bool
    public var running: Bool
    public var since: Date?
    public var restarts: Int
    public var sessionId: String?
    /// Whether the cc-moss daemon that starts Moss runs (true when an older
    /// cc-moss does not say).
    public var daemonRunning: Bool
    /// Why the last start failed, while Moss is on and not running.
    public var lastError: String?
    /// What Moss is doing right now (T2.3); worked out from the rest when an
    /// older cc-moss does not say.
    public var activity: MossActivity
    /// Messages from the panel still waiting to be handed to Moss.
    public var queued: Int
    /// When Moss last answered something sent from the panel.
    public var lastReplyAt: Date?
    /// Text from a delivery that didn't go through is still in Moss's input.
    public var inputBusy: Bool
    /// How Claude Code is paid for: some commands only make sense for one kind.
    public var account: MossAccount
    /// Moss's folder (its memory, skills and settings); nil from an older cc-moss.
    public var home: String?
    /// What Moss is stuck on, while `activity` is `.blocked`.
    public var blocked: MossBlocked?
    /// Which assistant backend runs Moss (`claude` by default on older CLIs).
    public var backend: AgentKind
    /// Current Moss permission mode (`steward` by default on older CLIs).
    public var mode: MossMode
    /// Whether macOS TCC allows enumerating `~/Documents` (`nil` when an older CLI does not report it).
    public var tccDocumentsAccess: Bool?
    /// Whether `[web] enabled` is set in config (defaults to `true` when an older CLI does not report it).
    public var webEnabled: Bool
    /// Live `moss-kube` operational snapshot (populated in Host mode; `nil` in Steward mode or older CLIs).
    public var kube: MossKubeStatus?

    public init(enabled: Bool, running: Bool, since: Date? = nil, restarts: Int = 0, sessionId: String? = nil,
                daemonRunning: Bool = true, lastError: String? = nil, activity: MossActivity? = nil,
                queued: Int = 0, lastReplyAt: Date? = nil, inputBusy: Bool = false, account: MossAccount = .unknown,
                home: String? = nil, blocked: MossBlocked? = nil,
                backend: AgentKind = .claude, mode: MossMode = .steward, tccDocumentsAccess: Bool? = nil,
                webEnabled: Bool = true, kube: MossKubeStatus? = nil) {
        self.enabled = enabled
        self.running = running
        self.since = since
        self.restarts = restarts
        self.sessionId = sessionId
        self.daemonRunning = daemonRunning
        self.lastError = lastError
        self.activity = activity ?? MossActivity.derived(enabled: enabled, running: running, daemonRunning: daemonRunning)
        self.queued = queued
        self.lastReplyAt = lastReplyAt
        self.inputBusy = inputBusy
        self.account = account
        self.home = home
        self.blocked = blocked
        self.backend = backend
        self.mode = mode
        self.tccDocumentsAccess = tccDocumentsAccess
        self.webEnabled = webEnabled
        self.kube = kube
    }

    private struct Wire: Decodable {
        var schema: Int
        var enabled: Bool
        var running: Bool
        var since: String?
        var restarts: Int?
        var session_id: String?
        var daemon_running: Bool?
        var last_error: String?
        var activity: String?
        var queued: Int?
        var last_reply_at: String?
        var input_busy: Bool?
        var account: String?
        var home: String?
        var blocked: BlockedWire?
        var backend: String?
        var mode: String?
        var tcc_documents_access: Bool?
        var web_enabled: Bool?
        var kube: KubeWire?
    }

    private struct KubeWire: Decodable {
        var bot_name: String?
        var bot_avatar_path: String?
        var slack_enabled: Bool?
        var slack_connected: Bool?
        var slack_workspace: String?
        var slack_file_scopes_ready: Bool?
        var slack_keychain_locked: Bool?
        var slack_error: String?
        var todos_doing: Int?
        var todos_open: Int?
        var pending_approvals: Int?
        var warm_workers: Int?
        var warm_worker_max_mins: Int?
        var patrol_last_at: String?
        var patrol_quiet_hours: Bool?
        var patrol_quiet_window: String?
        var patrol_quota_state: String?
        var tracked_sessions: Int?
        var nudged_count: Int?
        var archived_count: Int?
        var hourly_activity: [Int]?
        var has_memory_file: Bool?
        var memory_pct: Int?
        var indexed_docs: Int?
        var journal_entries: Int?
    }

    private struct BlockedWire: Decodable {
        var kind: String?
        var since: String?
    }

    public static func decode(_ data: Data) throws -> MossStatus {
        let wire: Wire
        do {
            wire = try MossWire.decode(Wire.self, from: data)
        } catch {
            throw MossClient.Failure.unreadable("\(error)")
        }
        guard wire.schema <= 1 else { throw MossClient.Failure.newerSchema(wire.schema) }
        return MossStatus(enabled: wire.enabled, running: wire.running,
                          since: wire.since.flatMap(parseTimestamp),
                          restarts: wire.restarts ?? 0, sessionId: wire.session_id,
                          daemonRunning: wire.daemon_running ?? true,
                          lastError: wire.last_error.flatMap { $0.isEmpty ? nil : $0 },
                          activity: wire.activity.flatMap(MossActivity.init(rawValue:)),
                          queued: max(0, wire.queued ?? 0),
                          lastReplyAt: wire.last_reply_at.flatMap(parseTimestamp),
                          inputBusy: wire.input_busy ?? false,
                          account: wire.account.flatMap(MossAccount.init(rawValue:)) ?? .unknown,
                          home: wire.home.flatMap { $0.isEmpty ? nil : $0 },
                          blocked: wire.blocked.map {
                              MossBlocked(kind: $0.kind.flatMap(MossBlocked.Kind.init(rawValue:)) ?? .unknownDialog,
                                          since: $0.since.flatMap(parseTimestamp))
                          },
                          backend: AgentKind(config: wire.backend),
                          mode: MossMode(config: wire.mode),
                          tccDocumentsAccess: wire.tcc_documents_access,
                          webEnabled: wire.web_enabled ?? true,
                          kube: wire.kube.map {
                              MossKubeStatus(
                                  botName: $0.bot_name,
                                  botAvatarPath: $0.bot_avatar_path,
                                  slackEnabled: $0.slack_enabled ?? false,
                                  slackConnected: $0.slack_connected ?? false,
                                  slackWorkspace: $0.slack_workspace,
                                  slackFileScopesReady: $0.slack_file_scopes_ready ?? false,
                                  slackKeychainLocked: $0.slack_keychain_locked ?? false,
                                  slackError: $0.slack_error,
                                  todosDoing: $0.todos_doing ?? 0,
                                  todosOpen: $0.todos_open ?? 0,
                                  pendingApprovals: $0.pending_approvals ?? 0,
                                  warmWorkers: $0.warm_workers ?? 0,
                                  warmWorkerMaxMins: $0.warm_worker_max_mins ?? 0,
                                  patrolLastAt: $0.patrol_last_at.flatMap(parseTimestamp),
                                  patrolQuietHours: $0.patrol_quiet_hours ?? false,
                                  patrolQuietWindow: $0.patrol_quiet_window,
                                  patrolQuotaState: $0.patrol_quota_state,
                                  trackedSessions: $0.tracked_sessions ?? 0,
                                  nudgedCount: $0.nudged_count ?? 0,
                                  archivedCount: $0.archived_count ?? 0,
                                  hourlyActivity: $0.hourly_activity ?? [],
                                  hasMemoryFile: $0.has_memory_file ?? false,
                                  memoryPct: $0.memory_pct ?? 0,
                                  indexedDocs: $0.indexed_docs ?? 0,
                                  journalEntries: $0.journal_entries ?? 0
                              )
                          })
    }

    /// `Moss · running for 2 hours (restarted once)` / `Moss · off`: the
    /// Moss card's status line.
    public func line(now: Date = L.clock(), lang: Lang = L.lang) -> String {
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }
        guard enabled else { return t("Moss · off", "Moss · 已关闭") }
        guard running else {
            // On but not running: say what it is waiting for, not "starting"
            // for ever.
            if !daemonRunning { return t("Moss · waiting for the daemon", "Moss · 在等守护进程") }
            if lastError != nil { return t("Moss · couldn't start", "Moss · 没能启动") }
            return t("Moss · starting…", "Moss · 正在启动…")
        }
        let base = if let since {
            t("Moss · running for \(DaemonStatus.span(from: since, to: now, lang: lang))",
              "Moss · 运行中 \(DaemonStatus.span(from: since, to: now, lang: lang))")
        } else {
            t("Moss · running", "Moss · 运行中")
        }
        return switch restarts {
        case 0: base
        case 1: base + t(" (restarted once)", "（重启过 1 次）")
        default: base + t(" (restarted \(restarts) times)", "（重启过 \(restarts) 次）")
        }
    }
}

extension MossStatus {
    /// Recognizes calm, user-actionable start errors (missing backend binary or sign-in needed)
    /// without exposing raw CLI paths or stack traces.
    func friendlyBackendError(lang: Lang) -> String? {
        guard let raw = lastError?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else {
            return nil
        }
        let lower = raw.lowercased()
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }
        let name = backend.displayName

        let mentionsLogin = lower.contains("not logged in")
            || lower.contains("sign in")
            || lower.contains("login required")
            || lower.contains("unauthenticated")
            || lower.contains("please log in")
        if mentionsLogin {
            return t("Sign in to \(name) first.", "需要先登录 \(name)。")
        }

        let missingSignals = ["not found", "no such file", "not installed", "enoent", "command not found"]
        let backendTokens: [String] = switch backend {
        case .claude: ["claude"]
        case .agy: ["agy", "antigravity"]
        }
        let mentionsMissing = missingSignals.contains { lower.contains($0) }
        let mentionsBackend = backendTokens.contains { lower.contains($0) }
        if mentionsMissing && mentionsBackend {
            return t("\(name) isn't installed on this Mac yet.", "这台 Mac 还没安装 \(name)。")
        }
        return nil
    }

    /// The line under the Moss card's status, when there is something to
    /// say about why it isn't running or is waiting on you.
    public func problem(lang: Lang = L.lang) -> String? {
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }
        guard enabled else { return nil }
        if activity == .blocked {
            if blocked?.kind == .login {
                return t("Sign in to \(backend.displayName) first.", "需要先登录 \(backend.displayName)。")
            }
            return blockedNotice(lang: lang)?.title
        }
        guard !running else { return nil }
        if !daemonRunning {
            return t("The background service isn't running. Start it below.",
                     "后台服务还没启动，点下面的「启动」就好。")
        }
        if let friendly = friendlyBackendError(lang: lang) { return friendly }
        if let lastError { return t("Last try: \(lastError)", "上次尝试：\(lastError)") }
        return nil
    }

    /// Network-aware version of `problem(lang:)`: while the daemon reports
    /// offline hibernation or post-outage recovery, surface that calm status
    /// instead of false login prompts or stale backend errors.
    public func effectiveProblem(
        networkStatus: NetworkStatus = .online,
        lang: Lang = L.lang
    ) -> String? {
        guard enabled else { return nil }
        if let networkText = networkStatus.statusText(lang: lang) {
            return networkText
        }
        return problem(lang: lang)
    }

    /// Network-aware version of `activityLine(now:lang:)`: suppresses misleading
    /// login or restart messages while the daemon is hibernating or recovering.
    public func effectiveActivityLine(
        networkStatus: NetworkStatus = .online,
        now: Date = L.clock(),
        lang: Lang = L.lang
    ) -> String {
        if enabled, let networkText = networkStatus.statusText(lang: lang) {
            return networkText
        }
        return activityLine(now: now, lang: lang)
    }

    /// Suppress false "Sign in to <backend> first" banners while offline or recovering
    /// from a network outage so the user sees the calm hibernation indicator instead.
    public func shouldSuppressBlockedBanner(networkStatus: NetworkStatus) -> Bool {
        guard networkStatus.isOfflineOrRecovering, activity == .blocked else { return false }
        return blocked?.kind == .login
    }
}

/// What the Moss card knows: not asked yet, the answer, or why there is none.
public enum MossCheck: Equatable, Sendable {
    case checking
    case known(MossStatus)
    case failed(String)

    public var status: MossStatus? {
        if case .known(let s) = self { s } else { nil }
    }

    public func line(now: Date = L.clock(), lang: Lang = L.lang) -> String {
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }
        return switch self {
        case .checking: t("Moss · checking…", "Moss · 正在查看…")
        case .known(let s): s.line(now: now, lang: lang)
        case .failed: t("Moss · couldn't check", "Moss · 查不到状态")
        }
    }
}

extension MossClient {
    /// `cc-moss moss status --json`.
    public func mossStatus() async throws -> MossStatus {
        try MossStatus.decode(Data(try await plain(["moss", "status", "--json"]).utf8))
    }

    /// `cc-moss moss start` / `moss stop`: switch Moss on or off.
    public func setMoss(_ on: Bool) async throws {
        _ = try await plain(["moss", on ? "start" : "stop"], timeout: 20)
    }
}

/// Fail-closed availability gate for the embedded Web Console entry points in the macOS client.
/// Mirrors `Config::is_web_console_enabled()` on the Rust side: requires `moss-kube`
/// (`moss.enabled && moss.mode == .host`), a running daemon, and `web.enabled == true`.
public struct WebConsoleAvailability: Equatable, Sendable {
    public let enabled: Bool
    public let reason: String?

    public init(enabled: Bool, reason: String?) {
        self.enabled = enabled
        self.reason = reason
    }

    public static func evaluate(
        status: MossStatus?,
        cliAvailable: Bool = true,
        lang: Lang = L.lang
    ) -> WebConsoleAvailability {
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }
        guard cliAvailable else {
            return WebConsoleAvailability(
                enabled: false,
                reason: t(
                    "cc-moss CLI not found. Finish setup before opening Web Console.",
                    "未找到 cc-moss，请先完成安装后再打开控制台。"
                )
            )
        }
        guard let status else {
            return WebConsoleAvailability(
                enabled: false,
                reason: t(
                    "Checking Moss status…",
                    "正在检查 Moss 状态…"
                )
            )
        }
        guard status.enabled else {
            return WebConsoleAvailability(
                enabled: false,
                reason: t(
                    "Requires Moss Host mode (moss-kube). Turn on Moss and switch to Host mode in Settings › Moss.",
                    "仅在开启 Moss 主人模式（moss-kube）后可用。请先在 设置 › Moss 中开启 Moss 并切换为主人模式。"
                )
            )
        }
        guard status.mode == .host else {
            return WebConsoleAvailability(
                enabled: false,
                reason: t(
                    "Requires Moss Host mode (moss-kube). Switch Permission mode to Host in Settings › Moss.",
                    "仅在开启 Moss 主人模式（moss-kube）后可用。请在 设置 › Moss › 权限模式 中切换为主人模式。"
                )
            )
        }
        guard status.daemonRunning else {
            return WebConsoleAvailability(
                enabled: false,
                reason: t(
                    "Background service is not running. Start it in Settings › Moss first.",
                    "后台服务未运行，请先在 设置 › Moss 中启动后再打开控制台。"
                )
            )
        }
        guard status.webEnabled else {
            return WebConsoleAvailability(
                enabled: false,
                reason: t(
                    "Web Console is disabled in config (web.enabled = false).",
                    "Web 控制台已在配置中关闭（web.enabled = false）。"
                )
            )
        }
        return WebConsoleAvailability(enabled: true, reason: nil)
    }
}
