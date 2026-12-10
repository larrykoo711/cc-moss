import Foundation

/// What `cc-moss install --dry-run --json` says about each part: ready, or
/// what installing would change. The welcome's "terminal tools" step.
public struct InstallPlan: Decodable, Equatable, Sendable {
    public struct Part: Decodable, Equatable, Sendable, Identifiable {
        public enum State: String, Decodable, Sendable {
            case ready, changes, skipped, unsupported
        }

        public var part: String
        public var state: State
        public var summary: String?
        public var id: String { part }

        public init(part: String, state: State, summary: String?) {
            self.part = part
            self.state = state
            self.summary = summary
        }
    }

    public struct AgentStatus: Decodable, Equatable, Sendable, Identifiable {
        public var id: String        // "claude" | "agy"
        public var installed: Bool
        public var path: String?
        /// `nil` when the CLI is older or couldn't verify auth (e.g. offline);
        /// `false` when explicitly signed out; `true` when verified signed in.
        public var loggedIn: Bool?
        public var ready: Bool?

        private enum CodingKeys: String, CodingKey {
            case id
            case installed
            case path
            case loggedIn = "logged_in"
            case ready
        }

        public init(
            id: String,
            installed: Bool,
            path: String? = nil,
            loggedIn: Bool? = nil,
            ready: Bool? = nil
        ) {
            self.id = id
            self.installed = installed
            self.path = path
            self.loggedIn = loggedIn
            self.ready = ready
        }

        /// Installed and not known to be signed out.
        public var isReady: Bool {
            installed && loggedIn != false && ready != false
        }

        /// Installed, but explicitly detected as not signed in yet.
        public var needsLogin: Bool {
            installed && (loggedIn == false || ready == false)
        }
    }

    public var schema: Int
    public var parts: [Part]
    public var agents: [AgentStatus]?
    public var missingTools: [String]?

    private enum CodingKeys: String, CodingKey {
        case schema
        case parts
        case agents
        case missingTools = "missing_tools"
    }

    public init(schema: Int, parts: [Part], agents: [AgentStatus]? = nil, missingTools: [String]? = nil) {
        self.schema = schema
        self.parts = parts
        self.agents = agents
        self.missingTools = missingTools
    }

    /// The parts the welcome shows, in this order (the app installs itself).
    public static let shown = ["hooks", "skills", "tmux", "starship", "shell"]

    public var visible: [Part] { Self.shown.compactMap { name in parts.first { $0.part == name } } }

    /// Nothing left to do.
    public var isReady: Bool { visible.allSatisfy { $0.state != .changes } }

    /// Core terminal prerequisites (`hooks` and `tmux`) are ready and `tmux` is installed.
    /// Used by restart preflight so a minor bundled skill/prompt template update on upgrade
    /// does not block a healthy returning Mac from launching.
    public var coreToolsReady: Bool {
        guard !missingTmux else { return false }
        return ["hooks", "tmux"].allSatisfy { id in
            parts.first(where: { $0.part == id }).map { $0.state != .changes } ?? true
        }
    }

    public func agentStatus(for kind: AgentKind) -> AgentStatus? {
        agents?.first(where: { $0.id == kind.rawValue })
    }

    public var hasClaude: Bool {
        agentStatus(for: .claude)?.installed ?? false
    }

    public var hasAgy: Bool {
        agentStatus(for: .agy)?.installed ?? false
    }

    public var hasAnyAgent: Bool {
        hasClaude || hasAgy || (agents?.contains(where: \.installed) ?? false)
    }

    /// True when at least one coding assistant is installed and not known to be signed out.
    /// Older CLIs without `agents` default to true for backward compatibility.
    public var hasAnyReadyAgent: Bool {
        guard let agents else { return true }
        return agents.contains(where: \.isReady)
    }

    /// True when at least one installed coding assistant is explicitly detected as signed out.
    public var anyAgentNeedsLogin: Bool {
        agents?.contains(where: \.needsLogin) ?? false
    }

    public var missingTmux: Bool {
        missingTools?.contains("tmux") ?? false
    }

    /// Auto-selects the ready assistant when only one is installed or signed in.
    public var preferredAgent: AgentKind {
        let claudeReady = agentStatus(for: .claude)?.isReady ?? false
        let agyReady = agentStatus(for: .agy)?.isReady ?? false
        if !claudeReady && agyReady { return .agy }
        if !hasClaude && hasAgy { return .agy }
        return .claude
    }

    public static func decode(_ data: Data) throws -> InstallPlan {
        let plan = try JSONDecoder().decode(InstallPlan.self, from: data)
        if plan.schema > 1 { throw SnapshotError.newerSchema(plan.schema) }
        return plan
    }
}

extension MossClient {
    /// What installing would change; changes nothing.
    public func installPlan() async throws -> InstallPlan {
        let out = try await plain(["install", "--dry-run", "--json"], timeout: 30)
        do {
            return try InstallPlan.decode(Data(out.utf8))
        } catch {
            throw Failure.unreadable("\(error)")
        }
    }

    /// Install everything but the app itself (it is already running).
    /// When `deferDaemon` is true (first-run onboarding), skips setting up and
    /// starting the background daemon + Moss home until onboarding finishes.
    public func installTools(deferDaemon: Bool = false) async throws {
        var args = ["install", "--yes", "--skip", "app"]
        if deferDaemon {
            args.append(contentsOf: ["--skip", "daemon"])
        }
        _ = try await plain(args, timeout: 120)
    }

    /// Completes deferred first-run daemon setup: lays out Moss's home for the
    /// user's chosen assistant & mode, installs the LaunchAgent, and starts it.
    public func finalizeFirstRunDaemon() async throws {
        _ = try await plain(
            [
                "install", "--yes",
                "--skip", "app",
                "--skip", "hooks",
                "--skip", "skills",
                "--skip", "tmux",
                "--skip", "starship",
                "--skip", "shell",
            ],
            timeout: 60
        )
        try await startDaemon()
    }

    /// Reads the built-in assistant skill status:
    /// 1. Runs `cc-moss doctor --json` and decodes stdout JSON even on non-zero exit
    ///    (other failing doctor checks set exit 1 while stdout remains valid JSON).
    /// 2. Falls back to `install --dry-run --json` on older CLIs without `doctor --json`.
    /// 3. Returns `.unavailable` on timeout, cancellation, or a newer schema.
    public func toolkitSkillStatus(timeout: Double = 15) async -> ToolkitSkillStatus {
        guard !Task.isCancelled else { return .unavailable }
        do {
            let r = try await runner.run(executable, ["doctor", "--json"], timeout: timeout)
            if !r.stdout.isEmpty {
                do {
                    return try ToolkitSkillStatus.decodeDoctor(r.stdout)
                } catch Failure.newerSchema {
                    return .unavailable
                } catch {
                    // Older CLI that doesn't know `doctor --json` prints plain text or usage.
                }
            }
        } catch RunError.timedOut {
            return .unavailable
        } catch RunError.launchFailed {
            return .unavailable
        } catch is CancellationError {
            return .unavailable
        } catch {
            // Fall through to installPlan fallback.
        }
        guard !Task.isCancelled else { return .unavailable }
        guard let plan = try? await installPlan() else { return .unavailable }
        return ToolkitSkillStatus.fromInstallPlan(plan)
    }

    /// Updates cc-moss's managed assistant skills without overwriting user-customized versions.
    public func updateToolkitSkills(timeout: Double = 30) async throws {
        _ = try await plain(["setup", "--skills-only", "--yes"], timeout: timeout)
    }
}

/// Sync state of cc-moss's built-in assistant skill, exposed in Settings › General.
public enum ToolkitSkillStatus: Equatable, Sendable {
    /// Installed and up to date for all detected assistants.
    case current
    /// Missing or out of date for at least one assistant; one-click update applies cleanly.
    case needsUpdate
    /// User maintains their own customized skill; never overwrite automatically.
    case custom
    /// No supported assistant detected yet, so nothing needs to be installed.
    case notApplicable
    /// CLI unavailable, timed out, or returned an unreadable / newer-schema response.
    case unavailable

    private struct DoctorWire: Decodable {
        struct Check: Decodable {
            var status: String
            var name: String
            var detail: String?
            var fix: String?
        }

        struct ToolkitSkill: Decodable {
            struct Target: Decodable {
                var agent: String?
                var state: String?
                var status: String?
            }

            var status: String?
            var error: String?
            var targets: [Target]?
        }

        enum ToolkitSkillField {
            case absent
            case valid(ToolkitSkill)
            case malformed
        }

        var hasChecks: Bool
        var checks: [Check]
        var toolkitSkill: ToolkitSkillField

        enum CodingKeys: String, CodingKey {
            case checks
            case toolkitSkill = "toolkit_skill"
        }

        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            hasChecks = c.contains(.checks)
            checks = hasChecks ? try c.decode([Check].self, forKey: .checks) : []
            if c.contains(.toolkitSkill) {
                if (try? c.decodeNil(forKey: .toolkitSkill)) == true {
                    toolkitSkill = .absent
                } else if let decoded = try? c.decode(ToolkitSkill.self, forKey: .toolkitSkill) {
                    toolkitSkill = .valid(decoded)
                } else {
                    toolkitSkill = .malformed
                }
            } else {
                toolkitSkill = .absent
            }
        }
    }

    public static func decodeDoctor(_ data: Data) throws -> ToolkitSkillStatus {
        struct Head: Decodable { var schema: Int }
        let head: Head
        do {
            head = try JSONDecoder().decode(Head.self, from: data)
        } catch {
            throw MossClient.Failure.unreadable("\(error)")
        }
        guard head.schema <= 1 else { throw MossClient.Failure.newerSchema(head.schema) }
        let wire: DoctorWire
        do {
            wire = try JSONDecoder().decode(DoctorWire.self, from: data)
        } catch {
            throw MossClient.Failure.unreadable("\(error)")
        }

        switch wire.toolkitSkill {
        case .malformed:
            return .unavailable
        case let .valid(structured):
            return decodeStructuredToolkitSkill(structured, checks: wire.checks)
        case .absent:
            guard wire.hasChecks else {
                throw MossClient.Failure.unreadable("missing checks")
            }
            return decodeLegacyToolkitSkillCheck(from: wire.checks)
        }
    }

    private static func decodeStructuredToolkitSkill(
        _ skill: DoctorWire.ToolkitSkill,
        checks: [DoctorWire.Check]
    ) -> ToolkitSkillStatus {
        if let error = skill.error, !error.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return .unavailable
        }
        if let rawStatus = skill.status?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased(),
           !rawStatus.isEmpty
        {
            switch rawStatus {
            case "error", "unavailable", "failed", "unreadable":
                return .unavailable
            case "ok", "current", "needs_update", "custom", "not_applicable":
                break
            default:
                return .unavailable
            }
        }
        guard let targets = skill.targets else {
            return .unavailable
        }
        if targets.isEmpty {
            if let item = checks.first(where: { $0.name == "toolkit skill" }),
               ["warn", "fail"].contains(item.status.lowercased())
            {
                return .unavailable
            }
            return .notApplicable
        }

        var hasNeedsUpdate = false
        var hasCurrent = false
        var hasForeign = false
        for target in targets {
            guard let raw = (target.state ?? target.status)?
                .trimmingCharacters(in: .whitespacesAndNewlines)
                .lowercased(),
                !raw.isEmpty
            else {
                return .unavailable
            }
            switch raw {
            case "missing", "outdated":
                hasNeedsUpdate = true
            case "current":
                hasCurrent = true
            case "foreign", "unsafe_foreign":
                hasForeign = true
            case "unsupported":
                break
            default:
                return .unavailable
            }
        }

        if hasNeedsUpdate { return .needsUpdate }
        if hasCurrent { return .current }
        if hasForeign { return .custom }
        return .notApplicable
    }

    private static func decodeLegacyToolkitSkillCheck(from checks: [DoctorWire.Check]) -> ToolkitSkillStatus {
        guard let item = checks.first(where: { $0.name == "toolkit skill" }) else {
            return .notApplicable
        }
        switch item.status.lowercased() {
        case "ok":
            return .current
        case "note":
            return .custom
        case "warn", "fail":
            if looksLikeReadFailure(item.detail) {
                return .unavailable
            }
            return .needsUpdate
        default:
            return .unavailable
        }
    }

    private static func looksLikeReadFailure(_ detail: String?) -> Bool {
        guard let detail = detail?.trimmingCharacters(in: .whitespacesAndNewlines), !detail.isEmpty else {
            return false
        }
        let lower = detail.lowercased()
        let updateHints = ["not installed", "out of date", "missing", "还没装", "不是最新版本", "缺失"]
        if updateHints.contains(where: { lower.contains($0) }) {
            return false
        }
        let failureHints = [
            "home is not set",
            "permission denied",
            "operation not permitted",
            "os error",
            "input/output error",
            "i/o error",
            "failed to read",
            "cannot read",
            "unreadable",
        ]
        return failureHints.contains(where: { lower.contains($0) })
    }

    public static func fromInstallPlan(_ plan: InstallPlan) -> ToolkitSkillStatus {
        guard let part = plan.parts.first(where: { $0.part == "skills" }) else {
            return .unavailable
        }
        switch part.state {
        case .ready: return .current
        case .changes: return .needsUpdate
        case .skipped, .unsupported: return .notApplicable
        }
    }

    public static func rowTitle(lang: Lang = L.lang) -> String {
        lang == .zh ? "助手内置技能" : "Assistant skills"
    }

    public static func rowDetail(lang: Lang = L.lang) -> String {
        lang == .zh
            ? "让助手知道怎么开、看和结束会话。"
            : "Lets assistants open, view, and end sessions."
    }

    public static func updateButtonTitle(lang: Lang = L.lang) -> String {
        lang == .zh ? "更新" : "Update"
    }

    public static func updateTimedOutMessage(lang: Lang = L.lang) -> String {
        lang == .zh ? "cc-moss 太久没回话了。" : "cc-moss took too long to respond."
    }

    public static func updateFailedMessage(lang: Lang = L.lang) -> String {
        lang == .zh ? "没更新上，稍后再试一次。" : "Couldn't update right now. Try again in a moment."
    }

    public static func updateErrorSummary(for error: Error, lang: Lang = L.lang) -> String {
        switch error {
        case MossClient.Failure.timedOut, RunError.timedOut:
            updateTimedOutMessage(lang: lang)
        default:
            updateFailedMessage(lang: lang)
        }
    }

    public static func welcomePartLabel(lang: Lang = L.lang) -> String {
        lang == .zh ? "让助手会自己管会话" : "Let assistants manage sessions"
    }

    public func statusText(lang: Lang = L.lang) -> String {
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }
        switch self {
        case .current: return t("Up to date", "已是最新")
        case .needsUpdate: return t("Update available", "可更新")
        case .custom: return t("Kept your version", "已保留你的版本")
        case .notApplicable: return t("Not needed yet", "暂不需要")
        case .unavailable: return t("Unavailable", "暂不可用")
        }
    }

    /// Honest status-bar message shown after `cc-moss setup --skills-only --yes` exits 0
    /// and the refreshed status is verified.
    public func syncOutcomeMessage(lang: Lang = L.lang) -> String {
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }
        switch self {
        case .current:
            return t("Assistant skills are up to date.", "助手技能已同步到最新。")
        case .custom:
            return t("Kept your custom assistant skill.", "已保留你的自定义技能。")
        case .notApplicable:
            return t("No supported assistant found.", "当前未检测到可用助手。")
        case .needsUpdate:
            return t("Some assistant skills still need an update.", "部分助手技能仍需更新，稍后再试。")
        case .unavailable:
            return t("Sync ran, but status couldn't be verified yet.", "已运行同步，暂时无法确认最新状态。")
        }
    }
}
