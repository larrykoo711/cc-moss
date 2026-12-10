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

    static let seenKey = "welcomeSeen"

    public static func shouldShow(_ defaults: UserDefaults) -> Bool { !defaults.bool(forKey: seenKey) }

    /// Finished or skipped: don't show it at launch again.
    public static func markSeen(_ defaults: UserDefaults) { defaults.set(true, forKey: seenKey) }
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

/// Evaluates whether the app may launch its background runtime on startup / restart
/// or must stay gated inside the onboarding guide until every prerequisite is ready.
public enum StartupPreflight {
    public enum Verdict: Equatable, Sendable {
        /// Onboarding was already completed and every dependency, assistant login,
        /// and permission check passed: start background runtime immediately.
        case launchRuntime
        /// Stay locked inside onboarding (zero background processes) until fixed.
        case requireOnboarding(
            startStep: WelcomeFlow.Step,
            openHostSetup: Bool,
            isRestartRepair: Bool,
            missing: [FirstRunLaunchGate.MissingItem]
        )
    }

    public static func evaluate(
        welcomeSeen: Bool,
        resume: OnboardingResume?,
        prerequisites: FirstRunLaunchGate.Prerequisites,
        lang: Lang = L.lang
    ) -> Verdict {
        let missing = prerequisites.missingItems(lang: lang)

        if !welcomeSeen {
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

        if missing.isEmpty {
            return .launchRuntime
        }

        if let resume {
            let openHost = resume.destination == .welcomeWithHostSetup
                || resume.destination == .hostSetupOnly
            return .requireOnboarding(
                startStep: resume.welcomeStep,
                openHostSetup: openHost,
                isRestartRepair: true,
                missing: missing
            )
        }

        // Jump straight to the first step that resolves the blocking item.
        let first = missing[0]
        let openHost = first.id == .hostSetup
        return .requireOnboarding(
            startStep: first.targetStep,
            openHostSetup: openHost,
            isRestartRepair: true,
            missing: missing
        )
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
