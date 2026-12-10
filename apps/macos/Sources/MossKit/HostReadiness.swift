import Foundation

/// The answer of `cc-moss host check --json` (schema 1): always-on Mac readiness,
/// sleep prevention, boot auto-restore policy, and individual readiness checks.
public struct HostReadiness: Equatable, Sendable {
    public static let preventSleepKey = "host.prevent_sleep"
    public static let autoRestoreOnBootKey = "host.auto_restore_on_boot"

    public enum CheckStatus: String, Decodable, Equatable, Sendable {
        case ok
        case warn
        case unknown
    }

    public struct Check: Equatable, Sendable, Identifiable {
        public var id: String
        public var status: CheckStatus
        public var summary: String
        public var detail: String?

        public init(id: String, status: CheckStatus, summary: String, detail: String? = nil) {
            self.id = id
            self.status = status
            self.summary = summary
            self.detail = detail
        }
    }

    public struct BootRecovery: Equatable, Sendable {
        public var at: Date?
        public var atRaw: String?
        public var attempted: Int
        public var restored: Int
        public var failed: Int

        public init(at: Date? = nil, atRaw: String? = nil, attempted: Int, restored: Int, failed: Int) {
            self.at = at
            self.atRaw = atRaw
            self.attempted = attempted
            self.restored = restored
            self.failed = failed
        }
    }

    public var schema: Int
    public var mode: MossMode
    public var preventSleep: Bool
    public var caffeinateActive: Bool
    public var autoRestoreOnBoot: Bool
    public var autoRestoreLimit: Int
    public var tuneCommand: String
    public var lastBootRecovery: BootRecovery?
    public var checks: [Check]

    public init(
        schema: Int = 1,
        mode: MossMode = .steward,
        preventSleep: Bool = false,
        caffeinateActive: Bool = false,
        autoRestoreOnBoot: Bool = false,
        autoRestoreLimit: Int = 0,
        tuneCommand: String = "",
        lastBootRecovery: BootRecovery? = nil,
        checks: [Check] = []
    ) {
        self.schema = schema
        self.mode = mode
        self.preventSleep = preventSleep
        self.caffeinateActive = caffeinateActive
        self.autoRestoreOnBoot = autoRestoreOnBoot
        self.autoRestoreLimit = autoRestoreLimit
        self.tuneCommand = tuneCommand
        self.lastBootRecovery = lastBootRecovery
        self.checks = checks
    }

    private struct Wire: Decodable {
        var schema: Int
        var mode: String?
        var prevent_sleep: Bool?
        var caffeinate_active: Bool?
        var auto_restore_on_boot: Bool?
        var auto_restore_limit: Int?
        var tune_command: String?
        var last_boot_recovery: BootRecoveryWire?
        var checks: [CheckWire]?
    }

    private struct BootRecoveryWire: Decodable {
        var at: String?
        var attempted: Int?
        var restored: Int?
        var failed: Int?
    }

    private struct CheckWire: Decodable {
        var id: String
        var status: String
        var summary: String
        var detail: String?
    }

    public static func decode(_ data: Data) throws -> HostReadiness {
        let wire: Wire
        do {
            wire = try JSONDecoder().decode(Wire.self, from: data)
        } catch {
            throw MossClient.Failure.unreadable("\(error)")
        }
        guard wire.schema <= 1 else { throw MossClient.Failure.newerSchema(wire.schema) }
        let recovery = wire.last_boot_recovery.map { r in
            BootRecovery(
                at: r.at.flatMap(parseTimestamp),
                atRaw: r.at.flatMap { $0.isEmpty ? nil : $0 },
                attempted: max(0, r.attempted ?? 0),
                restored: max(0, r.restored ?? 0),
                failed: max(0, r.failed ?? 0)
            )
        }
        let checks = (wire.checks ?? []).map { c in
            Check(
                id: c.id,
                status: CheckStatus(rawValue: c.status.lowercased()) ?? .unknown,
                summary: c.summary,
                detail: c.detail.flatMap { $0.isEmpty ? nil : $0 }
            )
        }
        return HostReadiness(
            schema: wire.schema,
            mode: MossMode(config: wire.mode),
            preventSleep: wire.prevent_sleep ?? false,
            caffeinateActive: wire.caffeinate_active ?? false,
            autoRestoreOnBoot: wire.auto_restore_on_boot ?? false,
            autoRestoreLimit: max(0, wire.auto_restore_limit ?? 0),
            tuneCommand: wire.tune_command ?? "",
            lastBootRecovery: recovery,
            checks: checks
        )
    }

    /// Parses a boolean CLI config value with a fallback when missing or unrecognized.
    public static func boolValue(_ raw: String?, default fallback: Bool) -> Bool {
        guard let v = raw?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased(), !v.isEmpty else {
            return fallback
        }
        if ["true", "1", "on", "yes"].contains(v) { return true }
        if ["false", "0", "off", "no"].contains(v) { return false }
        return fallback
    }

    /// Looks up a readiness check by its stable identifier.
    public func check(_ id: String) -> Check? {
        checks.first { $0.id == id }
    }
}

/// Human-friendly, jargon-free presentation of a single Host readiness check.
public struct HostCheckDisplay: Equatable, Sendable, Identifiable {
    public enum Action: Equatable, Sendable {
        case openFullDiskAccess
        case openFilesAndFolders
        case startDaemon
        case copyPowerCommand(String)
    }

    public var id: String
    public var status: HostReadiness.CheckStatus
    public var label: String
    /// Crisp 2–4 word status when `.ok` / `.unknown`, or a short plain sentence when `.warn`.
    public var statusText: String
    /// Optional action when a check needs user attention.
    public var action: Action?

    public init(
        id: String,
        status: HostReadiness.CheckStatus,
        label: String,
        statusText: String,
        action: Action? = nil
    ) {
        self.id = id
        self.status = status
        self.label = label
        self.statusText = statusText
        self.action = action
    }
}

/// Maps raw `cc-moss host check --json` entries into calm, jargon-free display rows.
/// Never leaks CLI flags, file paths, PIDs, or tool names like `pmset` / `LaunchAgent` / `tmux`.
public enum HostReadinessPresenter: Sendable {
    /// Returns the checks to show in `Settings › Moss › Always-On Mac`.
    /// Hides `keep_awake` because the `Keep Mac awake` toggle sits directly above the list.
    public static func visibleChecks(
        from readiness: HostReadiness,
        liveFullDiskAccess: Grant? = nil,
        lang: Lang = L.lang
    ) -> [HostCheckDisplay] {
        readiness.checks.compactMap { item in
            guard item.id != "keep_awake" else { return nil }
            return display(
                for: item,
                tuneCommand: readiness.tuneCommand,
                liveFullDiskAccess: liveFullDiskAccess,
                lang: lang
            )
        }
    }

    /// Parses installed coding assistant display names from an `agents` check without leaking paths.
    public static func installedAgentNames(from check: HostReadiness.Check) -> [String] {
        var names: [String] = []
        let detail = check.detail ?? ""
        let summaryLower = check.summary.lowercased()

        let hasClaude: Bool = if !detail.isEmpty {
            detail.contains("claude=") && !detail.contains("claude=missing")
        } else {
            check.status == .ok && summaryLower.contains("claude")
        }
        if hasClaude { names.append(AgentKind.claude.displayName) }

        let hasAgy: Bool = if !detail.isEmpty {
            (detail.contains("agy=") && !detail.contains("agy=missing"))
                || (detail.contains("antigravity=") && !detail.contains("antigravity=missing"))
        } else {
            check.status == .ok && (summaryLower.contains("agy") || summaryLower.contains("antigravity"))
        }
        if hasAgy { names.append(AgentKind.agy.displayName) }

        return names
    }

    public static func display(
        for item: HostReadiness.Check,
        tuneCommand: String = "",
        liveFullDiskAccess: Grant? = nil,
        lang: Lang = L.lang
    ) -> HostCheckDisplay {
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }
        let cleanCmd = tuneCommand.trimmingCharacters(in: .whitespacesAndNewlines)

        switch item.id {
        case "power":
            let statusText: String = switch item.status {
            case .ok: t("Set for always-on", "已设为常开")
            case .warn: t("Auto-sleep is on", "建议关闭自动休眠")
            case .unknown: t("Not checked", "暂未检测")
            }
            let action: HostCheckDisplay.Action? = (item.status == .warn && !cleanCmd.isEmpty)
                ? .copyPowerCommand(cleanCmd)
                : nil
            return HostCheckDisplay(
                id: item.id,
                status: item.status,
                label: t("Power & sleep", "电源与休眠"),
                statusText: statusText,
                action: action
            )

        case "daemon_launchd":
            let statusText: String = switch item.status {
            case .ok: t("Running", "运行中")
            case .warn: t("Not running", "未运行")
            case .unknown: t("Not checked", "暂未检测")
            }
            return HostCheckDisplay(
                id: item.id,
                status: item.status,
                label: t("Background service", "后台服务"),
                statusText: statusText,
                action: item.status == .warn ? .startDaemon : nil
            )

        case "filevault_autologin":
            let statusText: String = switch item.status {
            case .ok: t("Ready", "已就绪")
            case .warn: t("Manual unlock needed after restart", "重启后需先手动解锁登录")
            case .unknown: t("Not checked", "暂未检测")
            }
            return HostCheckDisplay(
                id: item.id,
                status: item.status,
                label: t("Restart & login", "重启与登录"),
                statusText: statusText,
                action: nil
            )

        case "full_disk_access":
            let effective: HostReadiness.CheckStatus = if item.status == .unknown, let live = liveFullDiskAccess {
                switch live {
                case .allowed: .ok
                case .denied: .warn
                case .notAsked, .unknown: .unknown
                }
            } else {
                item.status
            }
            let statusText: String = switch effective {
            case .ok: t("Allowed", "已允许")
            case .warn: t("Not allowed", "未允许")
            case .unknown: t("Not checked", "暂未检测")
            }
            return HostCheckDisplay(
                id: item.id,
                status: effective,
                label: t("Full Disk Access", "完全磁盘访问权限"),
                statusText: statusText,
                action: effective == .ok ? nil : .openFullDiskAccess
            )

        case "documents_access":
            let statusText: String = switch item.status {
            case .ok: t("Allowed", "已允许")
            case .warn: t("Not allowed", "未允许")
            case .unknown: t("Not checked", "暂未检测")
            }
            return HostCheckDisplay(
                id: item.id,
                status: item.status,
                label: t("Documents folder", "文稿文件夹"),
                statusText: statusText,
                action: item.status == .warn ? .openFilesAndFolders : nil
            )

        case "agents":
            let names = installedAgentNames(from: item)
            let joined = names.joined(separator: lang == .zh ? "、" : ", ")
            let statusText: String = switch item.status {
            case .ok: joined.isEmpty ? t("Ready", "已就绪") : joined
            case .warn: t("No coding assistant installed", "还没安装编码助手")
            case .unknown: t("Not checked", "暂未检测")
            }
            return HostCheckDisplay(
                id: item.id,
                status: item.status,
                label: t("Coding assistant", "编码助手"),
                statusText: statusText,
                action: nil
            )

        default:
            let label = item.id.replacingOccurrences(of: "_", with: " ").capitalized
            let statusText: String = switch item.status {
            case .ok: t("Ready", "已就绪")
            case .warn: t("Needs attention", "需要处理")
            case .unknown: t("Not checked", "暂未检测")
            }
            return HostCheckDisplay(
                id: item.id,
                status: item.status,
                label: label,
                statusText: statusText,
                action: nil
            )
        }
    }
}

/// Pure readiness gate enforcing all mandatory prerequisites before Host mode can be enabled.
public struct HostModeGate: Equatable, Sendable {
    public enum RequirementID: String, CaseIterable, Equatable, Sendable, Identifiable {
        case codingAssistant
        case fullDiskAccess
        case backgroundService
        case slackConnected

        public var id: String { rawValue }
    }

    public struct Requirement: Equatable, Sendable, Identifiable {
        public var id: RequirementID
        public var satisfied: Bool
        public var title: String
        public var statusText: String
        /// Plain 1-line explanation shown only when `satisfied == false`.
        public var reason: String?

        public init(
            id: RequirementID,
            satisfied: Bool,
            title: String,
            statusText: String,
            reason: String? = nil
        ) {
            self.id = id
            self.satisfied = satisfied
            self.title = title
            self.statusText = statusText
            self.reason = reason
        }
    }

    public struct Advisory: Equatable, Sendable, Identifiable {
        public var id: String
        public var text: String
        public var powerCommand: String?

        public init(id: String, text: String, powerCommand: String? = nil) {
            self.id = id
            self.text = text
            self.powerCommand = powerCommand
        }
    }

    public var requirements: [Requirement]
    public var advisories: [Advisory]

    public init(requirements: [Requirement], advisories: [Advisory] = []) {
        self.requirements = requirements
        self.advisories = advisories
    }

    public var missingRequirements: [Requirement] {
        requirements.filter { !$0.satisfied }
    }

    public var isReady: Bool {
        missingRequirements.isEmpty
    }

    public func footerSummary(lang: Lang = L.lang) -> String {
        let missing = missingRequirements.count
        if missing == 0 {
            return lang == .zh ? "已全部就绪，可以开启" : "All set, ready to turn on"
        }
        return lang == .zh
            ? "还有 \(missing) 项未就绪"
            : (missing == 1 ? "1 item still needed" : "\(missing) items still needed")
    }

    /// Evaluates mandatory Host-mode prerequisites and optional always-on advisories.
    /// When `deferBackgroundService` is true (first-run onboarding), the background
    /// daemon is intentionally deferred until onboarding finishes and is treated as
    /// ready-on-finish rather than blocking Host mode selection mid-wizard.
    public static func evaluate(
        readiness: HostReadiness?,
        liveFullDiskAccess: Grant,
        daemonRunning: Bool? = nil,
        installedAgents: [AgentKind]? = nil,
        slackStatus: SlackStatus? = nil,
        slackOwnerUserId: String? = nil,
        deferBackgroundService: Bool = false,
        lang: Lang = L.lang
    ) -> HostModeGate {
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }

        // 1. Coding assistant: at least one of Claude Code / Antigravity installed.
        let agentsCheck = readiness?.check("agents")
        let agentOk: Bool
        let agentStatus: String
        if let agentsCheck, agentsCheck.status != .unknown {
            agentOk = agentsCheck.status == .ok
            if agentOk {
                let names = HostReadinessPresenter.installedAgentNames(from: agentsCheck)
                agentStatus = names.isEmpty
                    ? t("Ready", "已就绪")
                    : names.joined(separator: lang == .zh ? "、" : ", ")
            } else {
                agentStatus = t("Not installed", "未安装")
            }
        } else if let installedAgents {
            agentOk = !installedAgents.isEmpty
            agentStatus = agentOk
                ? installedAgents.map(\.displayName).joined(separator: lang == .zh ? "、" : ", ")
                : t("Not installed", "未安装")
        } else {
            agentOk = false
            agentStatus = t("Not installed", "未安装")
        }
        let assistantReq = Requirement(
            id: .codingAssistant,
            satisfied: agentOk,
            title: t("Coding assistant", "编码助手"),
            statusText: agentStatus,
            reason: agentOk ? nil : t("Install Claude Code or Antigravity first.", "先安装 Claude Code 或 Antigravity。")
        )

        // 2. Full Disk Access: unified daemon-CLI priority (falling back to live app probe
        //    only when CLI probe is absent/unknown), plus documents_access != .warn.
        let docsCheck = readiness?.check("documents_access")
        let fdaOk = FullDiskAccess.resolve(readiness: readiness, fallback: liveFullDiskAccess).grant == .allowed
        let docsBlocked = docsCheck?.status == .warn
        let diskOk = fdaOk && !docsBlocked
        let diskReq = Requirement(
            id: .fullDiskAccess,
            satisfied: diskOk,
            title: t("Full Disk Access", "完全磁盘访问权限"),
            statusText: diskOk ? t("Allowed", "已允许") : t("Not allowed", "未允许"),
            reason: diskOk ? nil : t(
                "Lets Moss reach Documents and Desktop without system popups.",
                "让 Moss 顺畅访问文稿和桌面，不卡系统弹窗。"
            )
        )

        // 3. Background service: daemon_launchd == .ok (or daemonRunning fallback).
        //    During first-run onboarding (`deferBackgroundService`), the daemon is
        //    intentionally held back until the user completes onboarding.
        let daemonCheck = readiness?.check("daemon_launchd")
        let daemonRunningNow: Bool = if let daemonCheck, daemonCheck.status != .unknown {
            daemonCheck.status == .ok
        } else {
            daemonRunning == true
        }
        let daemonOk = daemonRunningNow || deferBackgroundService
        let daemonStatusText: String = if daemonRunningNow {
            t("Running", "运行中")
        } else if deferBackgroundService {
            t("Starts on finish", "完成引导后启动")
        } else {
            t("Not running", "未运行")
        }
        let daemonReq = Requirement(
            id: .backgroundService,
            satisfied: daemonOk,
            title: t("Background service", "后台服务"),
            statusText: daemonStatusText,
            reason: daemonOk ? nil : t(
                "Keeps Moss and your sessions alive in the background.",
                "在后台替你守着 Moss 和会话。"
            )
        )

        // 4. Slack & Owner: Slack online AND valid Owner Member ID bound (fail-closed).
        let trimmedConfiguredOwner = slackOwnerUserId?.trimmingCharacters(in: .whitespacesAndNewlines)
        let effectiveOwner: String? = (trimmedConfiguredOwner?.isEmpty == false)
            ? trimmedConfiguredOwner
            : slackStatus?.ownerUserId
        let hasValidOwner = effectiveOwner.map(SlackPolicyGuard.isValidUserId) ?? false
        let slackOnline = slackStatus?.connected == true
        let slackOk = slackOnline && hasValidOwner
        let slackStatusText: String
        let slackReason: String?
        if slackOk {
            slackStatusText = slackStatus?.workspaceName ?? t("Connected", "已连接")
            slackReason = nil
        } else if slackStatus?.keychainLocked == true {
            slackStatusText = t("Keychain locked", "钥匙串已锁定")
            slackReason = t(
                "Unlock your login Keychain so Slack can reconnect.",
                "先解锁本机登录钥匙串，Slack 会自动恢复连接。"
            )
        } else if slackOnline && !hasValidOwner {
            slackStatusText = t("Owner needed", "需绑定 Owner")
            slackReason = t(
                "Bind your Slack Owner ID so Moss knows who to talk to.",
                "先绑定 Owner 成员 ID，Moss 才知道和谁沟通。"
            )
        } else {
            slackStatusText = t("Not connected", "未连接")
            slackReason = t(
                "Host mode talks to you and asks for approvals in Slack.",
                "主人模式需要通过 Slack 与你沟通和审批。"
            )
        }
        let slackReq = Requirement(
            id: .slackConnected,
            satisfied: slackOk,
            title: t("Slack & Owner", "Slack 与 Owner"),
            statusText: slackStatusText,
            reason: slackReason
        )

        // Optional always-on advisories (never block enabling Host mode).
        var advisories: [Advisory] = []
        if let readiness {
            if readiness.check("power")?.status == .warn {
                let cmd = readiness.tuneCommand.trimmingCharacters(in: .whitespacesAndNewlines)
                advisories.append(Advisory(
                    id: "power",
                    text: t(
                        "Auto-sleep is still on. Turn it off for an always-on Mac.",
                        "这台 Mac 还会自动休眠，常开建议关闭。"
                    ),
                    powerCommand: cmd.isEmpty ? nil : cmd
                ))
            }
            if readiness.check("filevault_autologin")?.status == .warn {
                advisories.append(Advisory(
                    id: "filevault_autologin",
                    text: t(
                        "After a restart, unlock and sign in once before Moss resumes.",
                        "重启后需先手动解锁登录，Moss 才会恢复运行。"
                    ),
                    powerCommand: nil
                ))
            }
        }

        return HostModeGate(
            requirements: [assistantReq, diskReq, daemonReq, slackReq],
            advisories: advisories
        )
    }
}

extension MossClient {
    /// `cc-moss host check --json`.
    public func hostCheck() async throws -> HostReadiness {
        let out = try await plain(["host", "check", "--json"], timeout: 30)
        return try HostReadiness.decode(Data(out.utf8))
    }
}

/// Unified Full Disk Access verdict together with which probe produced it.
public struct FullDiskAccessResolution: Equatable, Sendable {
    public enum Source: Equatable, Sendable {
        case daemonCLI
        case appFallback
    }

    public var grant: Grant
    public var source: Source

    public init(grant: Grant, source: Source) {
        self.grant = grant
        self.source = source
    }
}

/// Pure read-only probe for macOS Full Disk Access.
/// Tests directory listing on `~/Library/Safari` without ever touching `TCC.db`.
public enum FullDiskAccess {
    /// Resolves effective Full Disk Access status: prefers the daemon CLI's
    /// `host check --json` `full_disk_access` verdict when definitive (`ok`/`warn`),
    /// falling back to the app's own probe only when absent or `.unknown`.
    public static func resolve(
        readiness: HostReadiness?,
        fallback: Grant
    ) -> FullDiskAccessResolution {
        if let check = readiness?.check("full_disk_access") {
            switch check.status {
            case .ok:
                return FullDiskAccessResolution(grant: .allowed, source: .daemonCLI)
            case .warn:
                return FullDiskAccessResolution(grant: .denied, source: .daemonCLI)
            case .unknown:
                break
            }
        }
        return FullDiskAccessResolution(grant: fallback, source: .appFallback)
    }

    /// Probes effective Full Disk Access from an already-fetched `HostReadiness`,
    /// invoking `fallback` only when the CLI check is missing or `.unknown`.
    /// Returns `nil` when the enclosing task is cancelled without invoking `fallback`.
    public static func probeEffective(
        readiness: HostReadiness?,
        fallback: @Sendable () async -> Grant = { await statusAsync() }
    ) async -> FullDiskAccessResolution? {
        guard !Task.isCancelled else { return nil }
        if let check = readiness?.check("full_disk_access") {
            switch check.status {
            case .ok:
                return FullDiskAccessResolution(grant: .allowed, source: .daemonCLI)
            case .warn:
                return FullDiskAccessResolution(grant: .denied, source: .daemonCLI)
            case .unknown:
                break
            }
        }
        guard !Task.isCancelled else { return nil }
        let grant = await fallback()
        guard !Task.isCancelled else { return nil }
        return FullDiskAccessResolution(grant: grant, source: .appFallback)
    }

    /// Queries `cc-moss host check --json` first and resolves effective Full Disk
    /// Access status, invoking `fallback` only when the client is unavailable,
    /// the command fails (for a non-cancellation reason), or an older CLI omits
    /// a definitive `full_disk_access` item. Returns `nil` on cancellation without
    /// ever invoking `fallback`.
    public static func probeEffective(
        client: MossClient?,
        fallback: @Sendable () async -> Grant = { await statusAsync() }
    ) async -> FullDiskAccessResolution? {
        guard !Task.isCancelled else { return nil }
        let readiness: HostReadiness?
        if let client {
            do {
                readiness = try await client.hostCheck()
            } catch is CancellationError {
                return nil
            } catch {
                guard !Task.isCancelled else { return nil }
                readiness = nil
            }
        } else {
            readiness = nil
        }
        guard !Task.isCancelled else { return nil }
        return await probeEffective(readiness: readiness, fallback: fallback)
    }

    /// Dedicated background queue so a macOS TCC stall (10–15s on macOS 27 when denied)
    /// can never block `@MainActor` or starve Swift concurrency's cooperative thread pool.
    private static let probeQueue = DispatchQueue(
        label: "cc-moss.fda-probe",
        qos: .utility,
        attributes: .concurrent
    )

    /// Synchronous probe — ONLY call from tests or off-main-thread background work.
    /// NEVER call this on `@MainActor`.
    public static func status(
        home: String = NSHomeDirectory(),
        fileManager: FileManager = .default
    ) -> Grant {
        let safariPath = (home as NSString).appendingPathComponent("Library/Safari")
        do {
            _ = try fileManager.contentsOfDirectory(atPath: safariPath)
            return .allowed
        } catch let error as NSError {
            if isNotFound(error) { return .unknown }
            if isPermissionDenied(error) { return .denied }
            return .unknown
        }
    }

    /// Non-blocking Full Disk Access probe executed off `@MainActor` with a bounded timeout.
    /// Returns immediately (<1 ms) when granted, or `.denied` if macOS TCC stalls past `timeout`.
    public static func statusAsync(
        home: String = NSHomeDirectory(),
        timeout: TimeInterval = 1.5
    ) async -> Grant {
        await statusAsync(timeout: timeout) {
            status(home: home, fileManager: FileManager())
        }
    }

    static func statusAsync(
        timeout: TimeInterval = 1.5,
        probe: @escaping @Sendable () -> Grant
    ) async -> Grant {
        await withCheckedContinuation { continuation in
            final class OnceGate: @unchecked Sendable {
                private let lock = NSLock()
                private var resumed = false

                func claim() -> Bool {
                    lock.lock()
                    defer { lock.unlock() }
                    if resumed { return false }
                    resumed = true
                    return true
                }
            }

            let gate = OnceGate()
            let boundedTimeout = max(0.05, timeout)

            probeQueue.asyncAfter(deadline: .now() + boundedTimeout) {
                if gate.claim() {
                    continuation.resume(returning: .denied)
                }
            }

            probeQueue.async {
                let result = probe()
                if gate.claim() {
                    continuation.resume(returning: result)
                }
            }
        }
    }

    private static func isPermissionDenied(_ error: NSError) -> Bool {
        if error.domain == NSCocoaErrorDomain && error.code == NSFileReadNoPermissionError {
            return true
        }
        if error.domain == NSPOSIXErrorDomain
            && (error.code == Int(EPERM) || error.code == Int(EACCES) || error.code == Int(EINTR))
        {
            return true
        }
        if let underlying = error.userInfo[NSUnderlyingErrorKey] as? NSError {
            return isPermissionDenied(underlying)
        }
        return false
    }

    private static func isNotFound(_ error: NSError) -> Bool {
        if error.domain == NSCocoaErrorDomain && error.code == NSFileReadNoSuchFileError {
            return true
        }
        if error.domain == NSPOSIXErrorDomain && error.code == Int(ENOENT) {
            return true
        }
        if let underlying = error.userInfo[NSUnderlyingErrorKey] as? NSError {
            return isNotFound(underlying)
        }
        return false
    }
}
