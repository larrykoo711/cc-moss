import Foundation

/// The first-run welcome (A22): a few steps, each doing its job on the
/// spot. Steps already taken care of (hooks in place, notifications allowed)
/// are ticked; any step, or the whole thing, can be skipped. Shown once.
public struct WelcomeFlow: Equatable, Sendable {
    public enum Step: Int, CaseIterable, Sendable {
        case welcome, tools, assistant, workspace, shortcut, startup, mo, done
    }

    public enum StepState: Equatable, Sendable {
        case pending, done, skipped
    }

    public private(set) var step: Step = .welcome
    private var states: [Step: StepState] = [:]
    /// Pressed Continue on the last step.
    public private(set) var isFinished = false

    public init() {}

    public var canGoBack: Bool { step != .welcome }

    /// 1-based position and the number of steps, for the dots.
    public var progress: (Int, Int) { (step.rawValue + 1, Step.allCases.count) }

    public func state(of s: Step) -> StepState { states[s] ?? .pending }

    public mutating func next() {
        // Continuing past a step counts as doing it (unless it was skipped).
        if step != .welcome, states[step] == nil { states[step] = .done }
        guard let following = Step(rawValue: step.rawValue + 1) else {
            isFinished = true
            return
        }
        step = following
    }

    public mutating func back() {
        if let previous = Step(rawValue: step.rawValue - 1) { step = previous }
    }

    /// "Skip this step": on to the next one, marked as skipped.
    public mutating func skipStep() {
        if states[step] != .done { states[step] = .skipped }
        if let following = Step(rawValue: step.rawValue + 1) { step = following } else { isFinished = true }
    }

    /// Steps the machine already satisfies are ticked; a tick stays.
    public mutating func satisfied(_ steps: Set<Step>) {
        for s in steps { states[s] = .done }
    }

    // MARK: - Once

    public static let seenKey = "welcomeSeen"

    public static func shouldShow(_ defaults: UserDefaults) -> Bool {
        WelcomePolicy.requiresOnboarding(in: defaults)
    }

    /// Finished or skipped: record completion for the current revision and clear
    /// any one-shot force-rerun flag so subsequent launches skip Welcome.
    public static func markSeen(_ defaults: UserDefaults) {
        WelcomePolicy.markCompleted(defaults)
    }
}

/// Versioned Welcome onboarding policy and explicit force-rerun controls.
///
/// Normal minor upgrades and restarts launch the runtime immediately without
/// re-entering Welcome, even if a background dependency is momentarily settling.
/// Major releases that intentionally require re-onboarding only need to bump
/// `currentRequiredRevision`. Operators can also force Welcome on startup via
/// `UserDefaults` (`welcomeForceRerun`) or `config.toml` (`app.welcome_force_rerun`).
public enum WelcomePolicy {
    /// Current onboarding revision shipped by this build.
    /// Bump this constant (e.g. `1 -> 2`) on a major release that intentionally
    /// requires every returning installation to re-run the Welcome guide.
    public static let currentRequiredRevision: Int = 1

    /// Baseline revision assigned when auto-migrating legacy installs that only
    /// persisted `welcomeSeen = true` before `welcomeCompletedRevision` existed.
    public static let legacyMigratedRevision: Int = 1

    /// `UserDefaults` key storing the highest completed Welcome revision.
    public static let completedRevisionKey = "welcomeCompletedRevision"
    /// `UserDefaults` key for a one-shot forced Welcome rerun override.
    public static let forceRerunDefaultsKey = "welcomeForceRerun"
    /// `config.toml` key (`[app] welcome_force_rerun`) for forcing Welcome on startup.
    public static let forceRerunConfigKey = "app.welcome_force_rerun"

    /// Effective completed Welcome revision in `defaults`.
    /// Auto-migrates legacy users (`welcomeSeen == true` without a stored
    /// `welcomeCompletedRevision`) to revision `1` so minor upgrades never
    /// force existing users back into Welcome.
    public static func completedRevision(in defaults: UserDefaults) -> Int {
        if defaults.object(forKey: completedRevisionKey) != nil {
            return max(0, defaults.integer(forKey: completedRevisionKey))
        }
        if defaults.bool(forKey: WelcomeFlow.seenKey) {
            defaults.set(legacyMigratedRevision, forKey: completedRevisionKey)
            return legacyMigratedRevision
        }
        return 0
    }

    /// Reads the one-shot `UserDefaults` force-rerun override (`welcomeForceRerun`).
    public static func forceRerunFlag(in defaults: UserDefaults) -> Bool {
        defaults.bool(forKey: forceRerunDefaultsKey)
    }

    /// Parses a boolean string from `config.toml` (`app.welcome_force_rerun`),
    /// accepting `"true"`, `"1"`, or `"yes"` (trimmed, case-insensitive).
    public static func parseConfigBool(_ raw: String?) -> Bool {
        guard let raw else { return false }
        switch raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
        case "true", "1", "yes":
            return true
        default:
            return false
        }
    }

    /// True if either `UserDefaults` (`welcomeForceRerun`) or `config.toml`
    /// (`app.welcome_force_rerun`) explicitly requests forcing Welcome.
    public static func isForceRerunEnabled(
        defaults: UserDefaults,
        configRawValue: String? = nil
    ) -> Bool {
        forceRerunFlag(in: defaults) || parseConfigBool(configRawValue)
    }

    /// Persists onboarding completion for `revision` (`welcomeSeen = true` and
    /// `welcomeCompletedRevision = revision`) and clears the one-shot
    /// `UserDefaults` `welcomeForceRerun` flag.
    public static func markCompleted(
        _ defaults: UserDefaults,
        revision: Int = currentRequiredRevision
    ) {
        let effective = max(1, revision)
        defaults.set(true, forKey: WelcomeFlow.seenKey)
        defaults.set(effective, forKey: completedRevisionKey)
        defaults.removeObject(forKey: forceRerunDefaultsKey)
    }

    /// Pure policy decision: true when onboarding must run automatically on startup
    /// (independent of any short-lived `OnboardingResume` checkpoint).
    public static func requiresOnboarding(
        welcomeSeen: Bool,
        completedRevision: Int,
        requiredRevision: Int = currentRequiredRevision,
        forceRerun: Bool = false
    ) -> Bool {
        if forceRerun { return true }
        if !welcomeSeen && completedRevision <= 0 { return true }
        return completedRevision < requiredRevision
    }

    /// Evaluates the Welcome onboarding policy directly from `defaults` and an
    /// optional raw `app.welcome_force_rerun` string from `config.toml`.
    public static func requiresOnboarding(
        in defaults: UserDefaults,
        requiredRevision: Int = currentRequiredRevision,
        configForceRerunRaw: String? = nil
    ) -> Bool {
        let seen = defaults.bool(forKey: WelcomeFlow.seenKey)
        let completed = completedRevision(in: defaults)
        let forceRerun = isForceRerunEnabled(defaults: defaults, configRawValue: configForceRerunRaw)
        return requiresOnboarding(
            welcomeSeen: seen,
            completedRevision: completed,
            requiredRevision: requiredRevision,
            forceRerun: forceRerun
        )
    }
}

/// Short-lived checkpoint persisted while onboarding or Host setup is active so
/// macOS System Settings' "Quit & Reopen" (triggered after granting Full Disk
/// Access) seamlessly resumes the exact step instead of dropping the user back
/// to the menu bar.
public struct OnboardingResume: Equatable, Sendable {
    public enum Destination: String, Equatable, Sendable {
        case welcome
        case welcomeWithHostSetup
        case hostSetupOnly
    }

    public static let ttlSeconds: TimeInterval = 15 * 60

    static let destinationKey = "onboardingResume.destination"
    static let stepKey = "onboardingResume.welcomeStep"
    static let savedAtKey = "onboardingResume.savedAt"

    public var destination: Destination
    public var welcomeStep: WelcomeFlow.Step
    public var savedAt: Date

    public init(
        destination: Destination,
        welcomeStep: WelcomeFlow.Step = .assistant,
        savedAt: Date = Date()
    ) {
        self.destination = destination
        self.welcomeStep = welcomeStep
        self.savedAt = savedAt
    }

    public func save(to defaults: UserDefaults) {
        defaults.set(destination.rawValue, forKey: Self.destinationKey)
        defaults.set(welcomeStep.rawValue, forKey: Self.stepKey)
        defaults.set(savedAt.timeIntervalSince1970, forKey: Self.savedAtKey)
        defaults.synchronize()
    }

    /// Reads a non-expired checkpoint without mutating `defaults`.
    public static func peek(from defaults: UserDefaults, now: Date = Date()) -> OnboardingResume? {
        guard let rawDest = defaults.string(forKey: destinationKey),
              let dest = Destination(rawValue: rawDest)
        else {
            return nil
        }
        let ts = defaults.double(forKey: savedAtKey)
        guard ts > 0 else { return nil }
        let savedAt = Date(timeIntervalSince1970: ts)
        let age = now.timeIntervalSince(savedAt)
        guard age >= -60, age <= ttlSeconds else { return nil }
        let stepRaw = defaults.integer(forKey: stepKey)
        let step = WelcomeFlow.Step(rawValue: stepRaw) ?? .assistant
        return OnboardingResume(destination: dest, welcomeStep: step, savedAt: savedAt)
    }

    /// Atomically reads and clears the checkpoint (stale checkpoints are also cleared).
    public static func consume(from defaults: UserDefaults, now: Date = Date()) -> OnboardingResume? {
        let value = peek(from: defaults, now: now)
        clear(from: defaults)
        return value
    }

    public static func clear(from defaults: UserDefaults) {
        defaults.removeObject(forKey: destinationKey)
        defaults.removeObject(forKey: stepKey)
        defaults.removeObject(forKey: savedAtKey)
        defaults.synchronize()
    }
}

/// First-run and restart launch policy: keeps the app strictly inside Welcome
/// onboarding with all background processes paused until onboarding is complete
/// AND every launch prerequisite (tools, tmux, selected coding assistant installed
/// & signed in, plus Host mode FDA + Slack when enabled) is satisfied.
public enum FirstRunLaunchGate {
    public struct MissingItem: Equatable, Sendable, Identifiable {
        public enum ID: String, Equatable, Sendable {
            case cliUnavailable
            case terminalTools
            case codingAssistant
            case selectedAssistantNotInstalled
            case selectedAssistantNeedsLogin
            case tmux
            case hostSetup
        }

        public var id: ID
        public var title: String
        public var targetStep: WelcomeFlow.Step

        public init(id: ID, title: String, targetStep: WelcomeFlow.Step) {
            self.id = id
            self.title = title
            self.targetStep = targetStep
        }
    }

    public struct Prerequisites: Equatable, Sendable {
        public var cliAvailable: Bool
        public var toolsConnected: Bool
        public var hasCodingAssistant: Bool
        public var selectedAgent: AgentKind
        public var selectedAgentInstalled: Bool
        public var selectedAgentLoggedIn: Bool
        public var hasTmux: Bool
        public var mode: MossMode
        public var hostGateReady: Bool

        public init(
            cliAvailable: Bool,
            toolsConnected: Bool,
            hasCodingAssistant: Bool,
            selectedAgent: AgentKind = .claude,
            selectedAgentInstalled: Bool = true,
            selectedAgentLoggedIn: Bool = true,
            hasTmux: Bool,
            mode: MossMode,
            hostGateReady: Bool
        ) {
            self.cliAvailable = cliAvailable
            self.toolsConnected = toolsConnected
            self.hasCodingAssistant = hasCodingAssistant
            self.selectedAgent = selectedAgent
            self.selectedAgentInstalled = selectedAgentInstalled
            self.selectedAgentLoggedIn = selectedAgentLoggedIn
            self.hasTmux = hasTmux
            self.mode = mode
            self.hostGateReady = hostGateReady
        }

        public static func evaluate(
            cliAvailable: Bool,
            plan: InstallPlan?,
            selectedAgent: AgentKind? = nil,
            mode: MossMode,
            hostGateReady: Bool,
            requireAllParts: Bool = true
        ) -> Prerequisites {
            let toolsConnected = requireAllParts ? (plan?.isReady == true) : (plan?.coreToolsReady == true)
            let effectiveAgent = selectedAgent ?? plan?.preferredAgent ?? .claude
            // Older CLIs without `agents` / `missing_tools` fields stay backward compatible.
            let hasAssistant = plan.map { $0.agents == nil || $0.hasAnyAgent } ?? false
            let selectedInstalled: Bool
            let selectedLoggedIn: Bool
            if let plan, plan.agents != nil {
                let status = plan.agentStatus(for: effectiveAgent)
                selectedInstalled = status?.installed ?? false
                selectedLoggedIn = status.map { !$0.needsLogin } ?? false
            } else {
                selectedInstalled = plan != nil
                selectedLoggedIn = plan != nil
            }
            let hasTmux = plan.map { !$0.missingTmux } ?? false
            return Prerequisites(
                cliAvailable: cliAvailable,
                toolsConnected: toolsConnected,
                hasCodingAssistant: hasAssistant,
                selectedAgent: effectiveAgent,
                selectedAgentInstalled: selectedInstalled,
                selectedAgentLoggedIn: selectedLoggedIn,
                hasTmux: hasTmux,
                mode: mode,
                hostGateReady: hostGateReady
            )
        }

        public func missingItems(lang: Lang = L.lang) -> [MissingItem] {
            let t = { (en: String, zh: String) in lang == .zh ? zh : en }
            var items: [MissingItem] = []
            if !cliAvailable {
                items.append(MissingItem(
                    id: .cliUnavailable,
                    title: t("cc-moss command-line helper isn't available.", "找不到 cc-moss 命令行组件。"),
                    targetStep: .tools
                ))
                return items
            }
            if !hasCodingAssistant {
                items.append(MissingItem(
                    id: .codingAssistant,
                    title: t("Install Claude Code or Antigravity first.", "请先安装 Claude Code 或 Antigravity。"),
                    targetStep: .tools
                ))
            } else if !selectedAgentInstalled {
                items.append(MissingItem(
                    id: .selectedAssistantNotInstalled,
                    title: t("\(selectedAgent.displayName) isn't installed yet. Install it or pick another assistant.",
                             "\(selectedAgent.displayName) 尚未安装，请先安装或切换到已就绪的助手。"),
                    targetStep: .assistant
                ))
            } else if !selectedAgentLoggedIn {
                items.append(MissingItem(
                    id: .selectedAssistantNeedsLogin,
                    title: t("Sign in to \(selectedAgent.displayName) before starting.",
                             "\(selectedAgent.displayName) 尚未登录，请先完成登录再启动。"),
                    targetStep: .assistant
                ))
            }
            if !hasTmux {
                items.append(MissingItem(
                    id: .tmux,
                    title: t("Install tmux so sessions can be kept alive.", "请先安装 tmux，用于保活与恢复会话。"),
                    targetStep: .tools
                ))
            }
            if !toolsConnected {
                items.append(MissingItem(
                    id: .terminalTools,
                    title: t("Connect your terminal setup before starting.", "启动前请先完成终端连接配置。"),
                    targetStep: .tools
                ))
            }
            if mode == .host, !hostGateReady {
                items.append(MissingItem(
                    id: .hostSetup,
                    title: t("Finish Full Disk Access and Slack setup for Host mode.", "主人模式启动前需完成完全磁盘访问权限与 Slack 连接。"),
                    targetStep: .assistant
                ))
            }
            return items
        }

        public var isSatisfied: Bool {
            missingItems(lang: .en).isEmpty
        }
    }

    /// True while first-run onboarding has not been completed yet.
    public static func isLocked(_ defaults: UserDefaults) -> Bool {
        WelcomeFlow.shouldShow(defaults)
    }

    /// While locked in onboarding (first-run or restart preflight gate), closing
    /// the Welcome window mid-way does NOT mark onboarding seen and does NOT
    /// unlock background processes.
    public static func shouldMarkSeenOnWindowClose(
        firstRunLocked: Bool,
        completedOnboarding: Bool,
        appIsTerminating: Bool
    ) -> Bool {
        guard !appIsTerminating else { return false }
        if firstRunLocked {
            return completedOnboarding
        }
        return true
    }
}

/// Evaluates whether the app launches its background runtime immediately on
/// startup / upgrade or enters the Welcome onboarding wizard.
///
/// Welcome opens automatically ONLY when:
/// 1. True first run (`!welcomeSeen` and `completedRevision == 0`), OR
/// 2. A major release explicitly bumped `requiredRevision` above `completedRevision`, OR
/// 3. An explicit force-rerun override is enabled (`UserDefaults` or `config.toml`), OR
/// 4. An active Welcome-originated `OnboardingResume` checkpoint exists (e.g. macOS
///    "Quit & Reopen" after granting Full Disk Access inside Welcome).
///
/// Normal returning upgrades and restarts always launch the runtime directly so
/// transient post-restart probe blips never trap users inside Welcome.
public enum StartupPreflight {
    public enum Verdict: Equatable, Sendable {
        /// Onboarding is already satisfied for the current revision: start background
        /// runtime immediately.
        case launchRuntime
        /// Stay locked inside onboarding (zero background processes) until completed.
        case requireOnboarding(
            startStep: WelcomeFlow.Step,
            openHostSetup: Bool,
            isRestartRepair: Bool,
            missing: [FirstRunLaunchGate.MissingItem]
        )
    }

    public static func evaluate(
        welcomeSeen: Bool,
        completedRevision: Int? = nil,
        requiredRevision: Int = WelcomePolicy.currentRequiredRevision,
        forceRerun: Bool = false,
        resume: OnboardingResume?,
        prerequisites: FirstRunLaunchGate.Prerequisites? = nil,
        lang: Lang = L.lang
    ) -> Verdict {
        let effectiveCompletedRevision = completedRevision.map { max(0, $0) }
            ?? (welcomeSeen ? WelcomePolicy.legacyMigratedRevision : 0)
        let missing = prerequisites?.missingItems(lang: lang) ?? []

        if WelcomePolicy.requiresOnboarding(
            welcomeSeen: welcomeSeen,
            completedRevision: effectiveCompletedRevision,
            requiredRevision: requiredRevision,
            forceRerun: forceRerun
        ) {
            if let resume {
                let openHost = resume.destination == .welcomeWithHostSetup
                    || resume.destination == .hostSetupOnly
                return .requireOnboarding(
                    startStep: resume.welcomeStep,
                    openHostSetup: openHost,
                    isRestartRepair: false,
                    missing: missing
                )
            }
            return .requireOnboarding(
                startStep: .welcome,
                openHostSetup: false,
                isRestartRepair: false,
                missing: missing
            )
        }

        if let resume {
            switch resume.destination {
            case .welcome:
                return .requireOnboarding(
                    startStep: resume.welcomeStep,
                    openHostSetup: false,
                    isRestartRepair: false,
                    missing: missing
                )
            case .welcomeWithHostSetup:
                return .requireOnboarding(
                    startStep: resume.welcomeStep,
                    openHostSetup: true,
                    isRestartRepair: false,
                    missing: missing
                )
            case .hostSetupOnly:
                // Standalone Host setup (from Settings › Moss) resumes after runtime starts.
                return .launchRuntime
            }
        }

        return .launchRuntime
    }

    /// True when a returning Host-mode Mac has Slack configured (enabled, valid
    /// Owner ID, and Keychain unlocked) while the daemon may still be completing
    /// its post-boot / post-restart Slack Socket Mode handshake (typically 2–6s).
    public static func shouldWaitForSlackHandshake(
        slackEnabled: Bool,
        slackStatus: SlackStatus?,
        configuredOwnerUserId: String?
    ) -> Bool {
        guard slackEnabled else { return false }
        if slackStatus?.connected == true { return false }
        if slackStatus?.keychainLocked == true { return false }
        let trimmedConfigured = configuredOwnerUserId?.trimmingCharacters(in: .whitespacesAndNewlines)
        let effectiveOwner = (trimmedConfigured?.isEmpty == false)
            ? trimmedConfigured
            : slackStatus?.ownerUserId
        guard let effectiveOwner, SlackPolicyGuard.isValidUserId(effectiveOwner) else { return false }
        return true
    }

    /// Polls `fetchStatus` briefly during restart preflight so a healthy Host-mode
    /// Mac is never falsely gated into onboarding while `daemon` finishes its initial
    /// Slack Socket Mode handshake. Stops immediately once connected, Keychain-locked,
    /// disabled, or `maxWaitAttempts` elapses.
    public static func pollSlackStatusForBootHandshake(
        initial: SlackStatus?,
        slackEnabled: Bool,
        configuredOwnerUserId: String?,
        maxWaitAttempts: Int = 10,
        sleep: @Sendable () async throws -> Void = { try await Task.sleep(for: .seconds(1)) },
        fetchStatus: @Sendable () async -> SlackStatus?
    ) async -> SlackStatus? {
        var latest = initial
        guard maxWaitAttempts > 0,
              shouldWaitForSlackHandshake(
                  slackEnabled: slackEnabled,
                  slackStatus: latest,
                  configuredOwnerUserId: configuredOwnerUserId
              )
        else {
            return latest
        }

        for _ in 0..<maxWaitAttempts {
            do {
                try await sleep()
            } catch {
                return latest
            }
            guard !Task.isCancelled else { return latest }
            if let fresh = await fetchStatus() {
                latest = fresh
                if !shouldWaitForSlackHandshake(
                    slackEnabled: slackEnabled,
                    slackStatus: latest,
                    configuredOwnerUserId: configuredOwnerUserId
                ) {
                    return latest
                }
            }
        }
        return latest
    }
}
