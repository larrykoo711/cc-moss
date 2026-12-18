import Foundation

/// Presentation model for the visual `moss-kube` Host Mode dashboard and
/// bottom-pinned full-width terminal guide row on the Moss page.
public struct MossHostCard: Equatable, Sendable {
    public enum Tone: Equatable, Sendable {
        case ok
        case busy
        case warn
        case error
        case off
    }

    public struct Metric: Identifiable, Equatable, Sendable {
        public let id: String
        public let icon: String
        public let label: String
        public let value: String
        public let detail: String
        public let tone: Tone

        public init(id: String, icon: String, label: String, value: String, detail: String, tone: Tone = .ok) {
            self.id = id
            self.icon = icon
            self.label = label
            self.value = value
            self.detail = detail
            self.tone = tone
        }
    }

    /// Breakdown for the segmented live-sessions visual bar.
    public struct SessionGauge: Equatable, Sendable {
        public let working: Int
        public let waiting: Int
        public let standby: Int

        public var total: Int { working + waiting + standby }

        public init(working: Int, waiting: Int, standby: Int) {
            self.working = max(0, working)
            self.waiting = max(0, waiting)
            self.standby = max(0, standby)
        }
    }

    /// Live session counts fed into the Host Mode dashboard from `AppModel.sessions`.
    public struct SessionCounts: Equatable, Sendable {
        public let live: Int
        public let working: Int
        public let waiting: Int

        public init(live: Int, working: Int, waiting: Int) {
            self.live = live
            self.working = working
            self.waiting = waiting
        }
    }

    /// Counts running sessions for the Host dashboard: `.needsYou` stays in both `live`
    /// and `waiting` without being double-counted in `working`.
    public static func sessionCounts(from sessions: [Session]) -> SessionCounts {
        let live = sessions.filter { $0.state.isRunning }
        let waiting = live.filter { $0.state == .needsYou }.count
        let working = live.filter { $0.state == .working }.count
        return SessionCounts(live: live.count, working: working, waiting: waiting)
    }

    /// 24-hour local-clock activity rhythm chart model.
    public struct Rhythm: Equatable, Sendable {
        public let hours: [Int]
        public let currentHour: Int
        public let totalEvents: Int
        public let peakEvents: Int
        public let summary: String

        public init(hours: [Int], currentHour: Int, totalEvents: Int, peakEvents: Int, summary: String) {
            self.hours = hours
            self.currentHour = currentHour
            self.totalEvents = totalEvents
            self.peakEvents = peakEvents
            self.summary = summary
        }
    }

    /// One tile in the 2×2 subsystem icon grid.
    public struct Signal: Identifiable, Equatable, Sendable {
        public let id: String
        public let icon: String
        public let name: String
        public let primary: String
        public let summary: String
        public let trailing: String
        public let tone: Tone
        /// Optional `0...1` visual meter rendered along the tile's foot.
        public let progress: Double?

        public init(
            id: String,
            icon: String,
            name: String,
            primary: String,
            summary: String,
            trailing: String,
            tone: Tone,
            progress: Double? = nil
        ) {
            self.id = id
            self.icon = icon
            self.name = name
            self.primary = primary
            self.summary = summary
            self.trailing = trailing
            self.tone = tone
            self.progress = progress.map { min(1, max(0, $0)) }
        }
    }

    public enum GuideAction: Equatable, Sendable {
        case openTerminal
        case openSettings
    }

    public struct Guide: Equatable, Sendable {
        public let action: GuideAction
        public let title: String
        public let subtitle: String
        public let cta: String

        public init(action: GuideAction, title: String, subtitle: String, cta: String) {
            self.action = action
            self.title = title
            self.subtitle = subtitle
            self.cta = cta
        }
    }

    /// Concise, non-intrusive status strip shown when the daemon is offline-hibernating or recovering.
    public struct NetworkBanner: Equatable, Sendable {
        public let phase: NetworkPhase
        public let icon: String
        public let message: String
        public let tone: Tone

        public init(phase: NetworkPhase, icon: String, message: String, tone: Tone) {
            self.phase = phase
            self.icon = icon
            self.message = message
            self.tone = tone
        }

        public static func from(_ status: NetworkStatus, now: Date = Date(), lang: Lang = L.lang) -> NetworkBanner? {
            switch status.phase {
            case .offlineHibernating:
                guard let message = status.statusText(lang: lang) else { return nil }
                return NetworkBanner(phase: .offlineHibernating, icon: "wifi.slash", message: message, tone: .warn)
            case .recovering:
                guard let message = status.statusText(lang: lang) else { return nil }
                return NetworkBanner(phase: .recovering, icon: "arrow.triangle.2.circlepath", message: message, tone: .busy)
            case .online:
                guard let reason = status.freezeReason(now: now) else { return nil }
                return from(reason, lang: lang)
            }
        }

        public static func from(_ reason: NetworkFreezeReason, lang: Lang = L.lang) -> NetworkBanner {
            switch reason {
            case .offlineHibernating:
                return NetworkBanner(
                    phase: .offlineHibernating,
                    icon: reason.icon,
                    message: reason.hint(lang: lang),
                    tone: .warn
                )
            case .recovering, .postRecoveryCooldown:
                return NetworkBanner(
                    phase: .recovering,
                    icon: reason.icon,
                    message: reason.hint(lang: lang),
                    tone: .busy
                )
            }
        }
    }

    public let title: String
    public let botAvatarPath: String?
    public let tone: Tone
    public let breathing: Bool
    public let headline: String
    public let detail: String
    public let uptime: String?
    public let networkBanner: NetworkBanner?
    public let metrics: [Metric]
    public let sessionGauge: SessionGauge
    public let rhythm: Rhythm?
    public let signals: [Signal]
    public let guide: Guide

    public static func make(
        status: MossStatus,
        liveSessions: Int,
        busySessions: Int,
        waitingSessions: Int = 0,
        networkStatus: NetworkStatus = .online,
        now: Date = L.clock(),
        lang: Lang = L.lang
    ) -> MossHostCard {
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }
        let kube = status.kube
        let botName = kube?.botName ?? "Moss"
        let title = botName.caseInsensitiveCompare("moss") == .orderedSame
            ? t("Host Mode", "主人模式")
            : t("Host Mode · \(botName)", "主人模式 · \(botName)")

        let uptime: String? = status.running ? status.since.map {
            t("Up \(DaemonStatus.span(from: $0, to: now, lang: lang))",
              "已运行 \(DaemonStatus.span(from: $0, to: now, lang: lang))")
        } : nil

        let networkBanner = NetworkBanner.from(networkStatus, now: now, lang: lang)

        let (tone, breathing, headline, detail): (Tone, Bool, String, String) = {
            // When the daemon detected a network outage and is hibernating or recovering,
            // replace outage-induced offline / login-blocked / Slack-disconnected alerts
            // with calm hibernation copy instead of falsely blaming login or backend errors.
            if status.enabled,
               let netHeadline = networkStatus.shortHeadline(lang: lang),
               let netDetail = networkStatus.statusText(lang: lang) {
                let outageInducedState: Bool = switch status.activity {
                case .offline:
                    status.daemonRunning
                case .blocked:
                    status.blocked?.kind == .login
                case .idle:
                    kube.map { $0.slackEnabled && !$0.slackConnected && !$0.slackKeychainLocked } ?? false
                default:
                    false
                }
                if outageInducedState {
                    let netTone: Tone = networkStatus.phase == .recovering ? .busy : .warn
                    let netBreathing = networkStatus.phase == .recovering
                    return (netTone, netBreathing, netHeadline, netDetail)
                }
            }

            switch status.activity {
            case .off:
                return (.off, false,
                        t("Off", "已关闭"),
                        t("Turn on Moss in Settings to run Host mode.", "在设置中开启 Moss 即可启动主人模式。"))
            case .offline:
                return (.error, false,
                        t("Offline", "未运行"),
                        status.problem(lang: lang) ?? status.activityLine(now: now, lang: lang))
            case .blocked:
                return (.warn, false,
                        t("Needs attention", "等待确认"),
                        t("Paused on a prompt in its terminal. Open Terminal below to continue.",
                          "停在终端确认框上，点下方进入终端继续。"))
            case .waiting:
                return (.warn, false,
                        t("Waiting for confirmation", "等待你的确认"),
                        t("Moss paused for approval in its terminal.", "Moss 在终端里等你确认后继续。"))
            case .thinking:
                let sub = status.queued > 0
                    ? t("Working on a turn · \(status.queued) in line", "正在执行当前轮次 · 排队 \(status.queued) 条")
                    : t("Running a turn — open Terminal to watch live output.", "正在处理任务，完整输出可在终端实时查看。")
                return (.busy, true, t("Working", "正在处理任务"), sub)
            case .idle:
                if let k = kube {
                    if k.pendingApprovals > 0 {
                        return (.warn, false,
                                t(enCount(k.pendingApprovals, "pending approval"), "\(k.pendingApprovals) 项待审批"),
                                t("Review pending confirmations in your Slack DM.", "请在 Slack 私信中确认待批事项。"))
                    }
                    if k.slackKeychainLocked {
                        return (.warn, false,
                                t("Slack Keychain locked", "Slack 钥匙串已锁"),
                                t("Unlock macOS Keychain to reconnect Slack.", "解锁系统钥匙串后自动恢复 Slack 连接。"))
                    }
                    if k.slackEnabled && !k.slackConnected {
                        return (.warn, false,
                                t("Slack disconnected", "Slack 连接已断开"),
                                k.slackError ?? t("Reconnecting to Slack…", "正在重新连接 Slack…"))
                    }
                    if let quotaState = k.patrolQuotaState,
                       quotaState.caseInsensitiveCompare("ok") != .orderedSame {
                        return (.warn, false,
                                t("Quota warning", "配额预警"),
                                t("Proactive patrol detected a quota warning.", "定时巡检检测到配额异常。"))
                    }
                    if let ws = k.slackWorkspace, k.slackConnected {
                        return (.ok, false,
                                t("All systems ready", "运行平稳"),
                                t("\(status.backend.shortName) Host · \(ws) connected",
                                  "\(status.backend.shortName) 主人模式 · \(ws) 在线"))
                    }
                }
                return (.ok, false,
                        t("All systems ready", "运行平稳"),
                        t("\(status.backend.shortName) Host mode is standing by.",
                          "\(status.backend.shortName) 主人模式正在后台待命。"))
            }
        }()

        let doing = kube?.todosDoing ?? 0
        let open = kube?.todosOpen ?? 0
        let approvals = kube?.pendingApprovals ?? 0
        let taskDetail: String = if open > doing {
            t("\(open) open total", "共 \(open) 项待办")
        } else if doing > 0 {
            t("In progress", "正在推进")
        } else {
            t("Queue clear", "暂无积压")
        }
        let workingOnly = max(0, busySessions - waitingSessions)
        let clampedWait = max(0, min(waitingSessions, liveSessions - workingOnly))
        let standby = max(0, liveSessions - workingOnly - clampedWait)
        let sessionGauge = SessionGauge(working: workingOnly, waiting: clampedWait, standby: standby)

        let activeSessions = workingOnly + max(0, waitingSessions)
        let sessionValue = liveSessions > 0 ? "\(activeSessions)/\(liveSessions)" : "0"
        let sessionDetail: String = if workingOnly > 0 && waitingSessions > 0 {
            t("\(workingOnly) busy · \(waitingSessions) waiting", "\(workingOnly) 忙碌 · \(waitingSessions) 待确认")
        } else if waitingSessions > 0 {
            t("\(waitingSessions) waiting", "\(waitingSessions) 个待确认")
        } else if workingOnly > 0 {
            t("\(workingOnly) busy now", "\(workingOnly) 个忙碌")
        } else if liveSessions > 0 {
            t("All standing by", "均在待命")
        } else {
            t("No live sessions", "暂无会话")
        }
        let sessionTone: Tone = if waitingSessions > 0 {
            .warn
        } else if workingOnly > 0 {
            .busy
        } else {
            .ok
        }
        let approvalDetail = approvals > 0
            ? t("Confirm in Slack", "去 Slack 确认")
            : t("Nothing pending", "无待批")

        let metrics: [Metric] = [
            Metric(id: "tasks", icon: "checklist", label: t("Active Tasks", "进行中任务"), value: "\(doing)",
                   detail: taskDetail, tone: doing > 0 ? .busy : .ok),
            Metric(id: "sessions", icon: "square.stack.3d.up", label: t("Sessions", "活跃会话"), value: sessionValue,
                   detail: sessionDetail, tone: sessionTone),
            Metric(id: "approvals", icon: "checkmark.shield", label: t("Approvals", "待审批"), value: "\(approvals)",
                   detail: approvalDetail, tone: approvals > 0 ? .warn : .ok),
        ]

        let rhythm = buildRhythm(kube: kube, now: now, lang: lang)
        let signals = buildSignals(
            status: status,
            kube: kube,
            liveSessions: liveSessions,
            networkStatus: networkStatus,
            lang: lang
        )

        let guide: Guide = if status.running {
            Guide(
                action: .openTerminal,
                title: t("Open Moss in Terminal", "在终端中打开 Moss 会话"),
                subtitle: t("Click to view full chat, files, and live output",
                            "主人模式对话较复杂，点此在终端查看完整输出"),
                cta: t("Open", "打开")
            )
        } else {
            Guide(
                action: .openSettings,
                title: t("Open Settings to start Moss", "前往设置启动 Moss"),
                subtitle: t("Start Moss first to open its session in Terminal",
                            "Moss 当前未运行，启动后可直接在终端打开会话"),
                cta: t("Settings", "去设置")
            )
        }

        return MossHostCard(
            title: title,
            botAvatarPath: kube?.botAvatarPath,
            tone: tone,
            breathing: breathing,
            headline: headline,
            detail: detail,
            uptime: uptime,
            networkBanner: networkBanner,
            metrics: metrics,
            sessionGauge: sessionGauge,
            rhythm: rhythm,
            signals: signals,
            guide: guide
        )
    }

    private static func buildRhythm(kube: MossKubeStatus?, now: Date, lang: Lang) -> Rhythm? {
        guard let k = kube else { return nil }
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }
        let hours: [Int] = if k.hourlyActivity.count == 24 {
            k.hourlyActivity
        } else {
            Array(repeating: 0, count: 24)
        }
        let currentHour = max(0, min(23, Calendar.current.component(.hour, from: now)))
        let total = hours.reduce(0, +)
        let peak = hours.max() ?? 0
        let summary: String = if k.archivedCount > 0 {
            t("\(enCount(total, "event")) · \(k.archivedCount) archived", "\(total) 次活跃 · 归档 \(k.archivedCount)")
        } else if total > 0 {
            t("\(enCount(total, "event")) today", "今日 \(total) 次活跃")
        } else {
            t("Quiet over 24h", "近 24h 静默")
        }
        return Rhythm(hours: hours, currentHour: currentHour, totalEvents: total, peakEvents: peak, summary: summary)
    }

    private static func buildSignals(
        status: MossStatus,
        kube: MossKubeStatus?,
        liveSessions: Int,
        networkStatus: NetworkStatus,
        lang: Lang
    ) -> [Signal] {
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }
        guard let k = kube else {
            return [
                Signal(
                    id: "runtime",
                    icon: "cpu",
                    name: t("Runtime", "运行后端"),
                    primary: status.backend.displayName,
                    summary: status.mode.shortLabel(lang: lang),
                    trailing: status.running ? t("Running", "运行中") : t("Stopped", "未运行"),
                    tone: status.running ? .ok : .off
                ),
                Signal(
                    id: "console",
                    icon: "globe",
                    name: t("Web Console", "本地控制台"),
                    primary: status.webEnabled ? t("Enabled", "已启用") : t("Off", "未启用"),
                    summary: status.webEnabled ? t("Local service ready", "本机服务就绪") : t("Turned off in Settings", "已在设置中关闭"),
                    trailing: status.webEnabled && status.running ? t("Ready", "就绪") : t("Off", "未启用"),
                    tone: status.webEnabled && status.running ? .ok : .off
                ),
            ]
        }

        // 1. Slack bridge
        let slackSignal: Signal = {
            let icon = "bubble.left.and.text.bubble.right.fill"
            if !k.slackEnabled {
                return Signal(id: "slack", icon: icon, name: t("Slack", "Slack 通道"),
                              primary: t("Not connected", "未接入"),
                              summary: t("Enable in Settings › Slack", "在 设置 › Slack 中开启"),
                              trailing: t("Off", "未启用"), tone: .off)
            }
            if k.slackConnected {
                let ws = k.slackWorkspace ?? "Slack"
                let scopes = k.slackFileScopesReady
                    ? t("Files & messages ready", "文件与消息权限就绪")
                    : t("Messages ready", "基础消息权限就绪")
                return Signal(id: "slack", icon: icon, name: t("Slack", "Slack 通道"),
                              primary: ws, summary: scopes,
                              trailing: t("Online", "在线"), tone: .ok)
            }
            if k.slackKeychainLocked {
                return Signal(id: "slack", icon: icon, name: t("Slack", "Slack 通道"),
                              primary: t("Keychain locked", "钥匙串已锁"),
                              summary: t("Unlock macOS Keychain", "解锁系统钥匙串以恢复"),
                              trailing: t("Locked", "需解锁"), tone: .error)
            }
            if networkStatus.phase == .offlineHibernating {
                return Signal(id: "slack", icon: icon, name: t("Slack", "Slack 通道"),
                              primary: k.slackWorkspace ?? t("Hibernating", "已休眠"),
                              summary: t("Paused while offline", "离线休眠待命中"),
                              trailing: t("Standby", "休眠"), tone: .warn)
            }
            if networkStatus.phase == .recovering {
                return Signal(id: "slack", icon: icon, name: t("Slack", "Slack 通道"),
                              primary: k.slackWorkspace ?? t("Reconnecting", "重连中"),
                              summary: t("Reconnecting after outage…", "联网后正在恢复连接…"),
                              trailing: t("Recovering", "恢复中"), tone: .busy)
            }
            return Signal(id: "slack", icon: icon, name: t("Slack", "Slack 通道"),
                          primary: k.slackWorkspace ?? t("Reconnecting", "重连中"),
                          summary: k.slackError ?? t("Slack disconnected", "Slack 连接已断开"),
                          trailing: t("Offline", "离线"), tone: .warn)
        }()

        // 2. Plane B channel isolation pool
        let poolSignal: Signal = {
            let icon = "bolt.horizontal.circle.fill"
            if !k.slackEnabled {
                return Signal(id: "pool", icon: icon, name: t("Workspace Pool", "独立工作区"),
                              primary: t("Disabled", "未启用"),
                              summary: t("Needs Slack connected", "接入 Slack 后启用"),
                              trailing: t("Off", "未启用"), tone: .off)
            }
            if k.warmWorkers > 0 {
                return Signal(id: "pool", icon: icon, name: t("Workspace Pool", "独立工作区"),
                              primary: t("\(k.warmWorkers) active", "\(k.warmWorkers) 个活跃"),
                              summary: t("\(k.warmWorkerMaxMins)m remaining", "剩余 \(k.warmWorkerMaxMins) 分钟"),
                              trailing: t("Active", "活跃"), tone: .busy)
            }
            return Signal(id: "pool", icon: icon, name: t("Workspace Pool", "独立工作区"),
                          primary: t("0 active", "0 个活跃"),
                          summary: t("Starts on demand", "按需自动启动"),
                          trailing: t("Standby", "待命"), tone: .ok)
        }()

        // 3. Proactive patrol
        let quotaWarn = k.patrolQuotaState.map { $0.caseInsensitiveCompare("ok") != .orderedSame } ?? false
        let patrolTrailing: String = if !status.running {
            t("Stopped", "未运行")
        } else if k.patrolQuietHours {
            t("Quiet", "静默")
        } else if quotaWarn {
            t("Check", "注意")
        } else if let at = k.patrolLastAt {
            shortClock(at)
        } else {
            t("Standby", "待命")
        }
        let tracked = max(k.trackedSessions, liveSessions)
        let patrolPrimary = tracked > 0
            ? t("\(tracked) tracked", "追踪 \(tracked) 会话")
            : t("Standing by", "巡检待命")
        let patrolSummary: String = if !status.running {
            t("Patrol paused (Moss offline)", "巡检已暂停（Moss 离线）")
        } else if k.patrolQuietHours {
            k.patrolQuietWindow.map { t("Quiet \($0)", "静默窗口 \($0)") } ?? t("Quiet hours active", "静默窗口生效")
        } else if quotaWarn {
            t("Quota warning detected", "检测到配额异常")
        } else if k.nudgedCount > 0 {
            t("\(enCount(k.nudgedCount, "check")) · \(k.archivedCount) archived", "巡检 \(k.nudgedCount) 次 · 归档 \(k.archivedCount)")
        } else if let qh = k.patrolQuietWindow {
            t("Nightly quiet \(qh)", "夜间 \(qh) 静默")
        } else {
            t("Background patrol active", "后台巡检运行中")
        }
        let patrolSignal = Signal(
            id: "patrol",
            icon: "waveform.path.ecg",
            name: t("Patrol", "定时巡检"),
            primary: patrolPrimary,
            summary: patrolSummary,
            trailing: patrolTrailing,
            tone: !status.running ? .off : (quotaWarn ? .warn : .ok)
        )

        // 4. Memory & Knowledge
        let memHigh = k.hasMemoryFile && k.memoryPct >= 85
        let memPrimary = t(enCount(k.indexedDocs, "doc"), "\(k.indexedDocs) 篇文档")
        let memSummary: String = if k.hasMemoryFile {
            k.journalEntries > 0
                ? t("Memory \(k.memoryPct)% · \(enCount(k.journalEntries, "journal"))", "记忆空间 \(k.memoryPct)% · \(k.journalEntries) 篇日志")
                : t("Memory \(k.memoryPct)%", "记忆空间 \(k.memoryPct)%")
        } else if k.journalEntries > 0 {
            t("\(enCount(k.journalEntries, "journal")) · index ready", "\(k.journalEntries) 篇日志 · 索引就绪")
        } else {
            t("Knowledge index ready", "知识库索引就绪")
        }
        let memProgress: Double? = k.hasMemoryFile ? Double(k.memoryPct) / 100.0 : nil
        let memSignal = Signal(
            id: "memory",
            icon: "brain.head.profile",
            name: t("Knowledge", "记忆与知识"),
            primary: memPrimary,
            summary: memSummary,
            trailing: memHigh ? t("High", "偏高") : t("Healthy", "健康"),
            tone: memHigh ? .warn : .ok,
            progress: memProgress
        )

        return [slackSignal, poolSignal, patrolSignal, memSignal]
    }

    private static func enCount(_ count: Int, _ singular: String, _ plural: String? = nil) -> String {
        "\(count) \(count == 1 ? singular : (plural ?? singular + "s"))"
    }

    private static func shortClock(_ date: Date) -> String {
        let f = DateFormatter()
        f.dateFormat = "HH:mm"
        return f.string(from: date)
    }
}
