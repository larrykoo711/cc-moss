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
