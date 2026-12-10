import Foundation
import Testing
@testable import MossKit

@Suite struct WelcomeFlowTests {
    private func defaults() -> UserDefaults { scratchDefaults("WelcomeFlowTests") }

    @Test func startsAtWelcome() {
        let flow = WelcomeFlow()
        #expect(flow.step == .welcome)
        #expect(!flow.canGoBack)
        #expect(WelcomeFlow.Step.allCases == [.welcome, .tools, .assistant, .workspace, .shortcut, .startup, .mo, .done])
        #expect(flow.progress == (1, 8))
    }

    @Test func nextAndBack() {
        var flow = WelcomeFlow()
        flow.next()
        #expect(flow.step == .tools)
        #expect(flow.canGoBack)
        flow.next()
        #expect(flow.step == .assistant)
        #expect(flow.progress == (3, 8))
        flow.back()
        #expect(flow.step == .tools)
        flow.back()
        #expect(flow.step == .welcome)
        flow.back()
        #expect(flow.step == .welcome, "nothing before the first step")
    }

    @Test func skipStepMarksSkipped() {
        var flow = WelcomeFlow()
        flow.next()
        flow.skipStep()
        #expect(flow.step == .assistant)
        #expect(flow.state(of: .tools) == .skipped)
    }

    @Test func satisfiedStepsAreTicked() {
        var flow = WelcomeFlow()
        flow.satisfied([.tools, .startup])
        #expect(flow.state(of: .tools) == .done)
        #expect(flow.state(of: .startup) == .done)
        #expect(flow.state(of: .shortcut) == .pending)
        // Something satisfied later ticks too, but never un-ticks.
        flow.satisfied([])
        #expect(flow.state(of: .tools) == .done)
    }

    @Test func lastStepFinishes() {
        var flow = WelcomeFlow()
        for _ in WelcomeFlow.Step.allCases { flow.next() }
        #expect(flow.step == .done)
        #expect(flow.isFinished)
    }

    @Test func finishedOrSkippedStaysDone() {
        let d = defaults()
        #expect(WelcomeFlow.shouldShow(d))
        WelcomeFlow.markSeen(d)
        #expect(!WelcomeFlow.shouldShow(d))
    }

    @Test func reopenFromSettingsStartsOver() {
        var flow = WelcomeFlow()
        flow.next()
        flow.next()
        flow = WelcomeFlow()
        #expect(flow.step == .welcome)
    }

    @Test func onboardingResumeRoundTripsConsumesOnceAndExpires() {
        let d = defaults()
        let base = Date(timeIntervalSince1970: 1_800_000_000)

        #expect(OnboardingResume.peek(from: d, now: base) == nil)

        // Save Welcome + Host Setup checkpoint at step 3 (.assistant).
        let saved = OnboardingResume(destination: .welcomeWithHostSetup, welcomeStep: .assistant, savedAt: base)
        saved.save(to: d)

        // Peek reads without clearing.
        let peeked = OnboardingResume.peek(from: d, now: base.addingTimeInterval(30))
        #expect(peeked == saved)

        // Consume returns once, then clears.
        let consumed = OnboardingResume.consume(from: d, now: base.addingTimeInterval(45))
        #expect(consumed == saved)
        #expect(OnboardingResume.peek(from: d, now: base.addingTimeInterval(46)) == nil)

        // Expired checkpoint (> 15 min) returns nil and gets cleaned up on consume.
        OnboardingResume(destination: .hostSetupOnly, welcomeStep: .startup, savedAt: base).save(to: d)
        let staleNow = base.addingTimeInterval(OnboardingResume.ttlSeconds + 5)
        #expect(OnboardingResume.peek(from: d, now: staleNow) == nil)
        #expect(OnboardingResume.consume(from: d, now: staleNow) == nil)

        // Explicit clear wipes immediately.
        OnboardingResume(destination: .welcome, welcomeStep: .shortcut, savedAt: base).save(to: d)
        OnboardingResume.clear(from: d)
        #expect(OnboardingResume.peek(from: d, now: base) == nil)
    }

    @Test func firstRunLaunchGateLocksUntilCompletedAndPrerequisitesMet() {
        let d = defaults()
        #expect(FirstRunLaunchGate.isLocked(d))
        #expect(!FirstRunLaunchGate.shouldMarkSeenOnWindowClose(
            firstRunLocked: true,
            completedOnboarding: false,
            appIsTerminating: false
        ))
        #expect(!FirstRunLaunchGate.shouldMarkSeenOnWindowClose(
            firstRunLocked: true,
            completedOnboarding: true,
            appIsTerminating: true
        ))
        #expect(FirstRunLaunchGate.shouldMarkSeenOnWindowClose(
            firstRunLocked: true,
            completedOnboarding: true,
            appIsTerminating: false
        ))
        #expect(FirstRunLaunchGate.shouldMarkSeenOnWindowClose(
            firstRunLocked: false,
            completedOnboarding: false,
            appIsTerminating: false
        ))

        WelcomeFlow.markSeen(d)
        #expect(!FirstRunLaunchGate.isLocked(d))

        let readyPlan = InstallPlan(
            schema: 1,
            parts: InstallPlan.shown.map { .init(part: $0, state: .ready, summary: nil) },
            agents: [.init(id: "agy", installed: true, ready: true)],
            missingTools: []
        )

        // Steward mode satisfied once tools, assistant, and tmux are ready.
        let stewardReady = FirstRunLaunchGate.Prerequisites.evaluate(
            cliAvailable: true,
            plan: readyPlan,
            mode: .steward,
            hostGateReady: false
        )
        #expect(stewardReady.isSatisfied)
        #expect(stewardReady.missingItems(lang: .zh).isEmpty)

        // Host mode stays blocked until Host prerequisites (FDA + Slack) are satisfied.
        let hostBlocked = FirstRunLaunchGate.Prerequisites.evaluate(
            cliAvailable: true,
            plan: readyPlan,
            mode: .host,
            hostGateReady: false
        )
        #expect(!hostBlocked.isSatisfied)
        #expect(hostBlocked.missingItems(lang: .en).map(\.id) == [.hostSetup])
        #expect(hostBlocked.missingItems(lang: .en).first?.targetStep == .assistant)

        let hostReady = FirstRunLaunchGate.Prerequisites.evaluate(
            cliAvailable: true,
            plan: readyPlan,
            mode: .host,
            hostGateReady: true
        )
        #expect(hostReady.isSatisfied)

        // Missing tools / tmux / assistant block launch and point to .tools.
        let incompletePlan = InstallPlan(
            schema: 1,
            parts: [.init(part: "hooks", state: .changes, summary: "hooks")],
            agents: [.init(id: "claude", installed: false), .init(id: "agy", installed: false)],
            missingTools: ["tmux"]
        )
        let missingAll = FirstRunLaunchGate.Prerequisites.evaluate(
            cliAvailable: true,
            plan: incompletePlan,
            mode: .steward,
            hostGateReady: false
        )
        #expect(!missingAll.isSatisfied)
        #expect(missingAll.missingItems(lang: .en).map(\.id) == [.codingAssistant, .tmux, .terminalTools])
        #expect(missingAll.missingItems(lang: .en).allSatisfy { $0.targetStep == .tools })

        // Missing CLI fails closed immediately.
        let noCli = FirstRunLaunchGate.Prerequisites.evaluate(
            cliAvailable: false,
            plan: nil,
            mode: .steward,
            hostGateReady: false
        )
        #expect(!noCli.isSatisfied)
        #expect(noCli.missingItems(lang: .en).map(\.id) == [.cliUnavailable])

        // Installed assistant that is NOT signed in blocks launch and points to .assistant.
        let loggedOutPlan = InstallPlan(
            schema: 1,
            parts: InstallPlan.shown.map { .init(part: $0, state: .ready, summary: nil) },
            agents: [
                .init(id: "claude", installed: true, loggedIn: false, ready: false),
                .init(id: "agy", installed: false, loggedIn: false, ready: false),
            ],
            missingTools: []
        )
        let loggedOut = FirstRunLaunchGate.Prerequisites.evaluate(
            cliAvailable: true,
            plan: loggedOutPlan,
            selectedAgent: .claude,
            mode: .steward,
            hostGateReady: false
        )
        #expect(!loggedOut.isSatisfied)
        #expect(loggedOut.missingItems(lang: .en).map(\.id) == [.selectedAssistantNeedsLogin])
        #expect(loggedOut.missingItems(lang: .en).first?.targetStep == .assistant)
    }

    @Test func startupPreflightGatesRestartWhenDependenciesOrLoginBreak() {
        let readyPlan = InstallPlan(
            schema: 1,
            parts: InstallPlan.shown.map { .init(part: $0, state: .ready, summary: nil) },
            agents: [.init(id: "agy", installed: true, loggedIn: true, ready: true)],
            missingTools: []
        )

        // 1. Returning healthy Host Mac -> launches runtime immediately.
        let healthy = FirstRunLaunchGate.Prerequisites.evaluate(
            cliAvailable: true,
            plan: readyPlan,
            selectedAgent: .agy,
            mode: .host,
            hostGateReady: true
        )
        #expect(StartupPreflight.evaluate(welcomeSeen: true, resume: nil, prerequisites: healthy) == .launchRuntime)

        // 2. Returning Mac after restart where AGY logged out -> blocked at .assistant (isRestartRepair = true).
        let agyLoggedOutPlan = InstallPlan(
            schema: 1,
            parts: InstallPlan.shown.map { .init(part: $0, state: .ready, summary: nil) },
            agents: [.init(id: "agy", installed: true, loggedIn: false, ready: false)],
            missingTools: []
        )
        let agyLoggedOut = FirstRunLaunchGate.Prerequisites.evaluate(
            cliAvailable: true,
            plan: agyLoggedOutPlan,
            selectedAgent: .agy,
            mode: .steward,
            hostGateReady: false
        )
        if case let .requireOnboarding(step, openHost, repair, missing) = StartupPreflight.evaluate(
            welcomeSeen: true,
            resume: nil,
            prerequisites: agyLoggedOut,
            lang: .zh
        ) {
            #expect(step == .assistant)
            #expect(!openHost)
            #expect(repair)
            #expect(missing.map(\.id) == [.selectedAssistantNeedsLogin])
        } else {
            Issue.record("Expected restart preflight to gate when selected assistant is not signed in")
        }

        // 3. Returning Host Mac where FDA or Slack broke after restart -> opens .assistant + Host setup directly.
        let hostBroken = FirstRunLaunchGate.Prerequisites.evaluate(
            cliAvailable: true,
            plan: readyPlan,
            selectedAgent: .agy,
            mode: .host,
            hostGateReady: false
        )
        if case let .requireOnboarding(step, openHost, repair, missing) = StartupPreflight.evaluate(
            welcomeSeen: true,
            resume: nil,
            prerequisites: hostBroken,
            lang: .en
        ) {
            #expect(step == .assistant)
            #expect(openHost)
            #expect(repair)
            #expect(missing.map(\.id) == [.hostSetup])
        } else {
            Issue.record("Expected restart preflight to open Host setup when FDA/Slack is missing")
        }

        // 4. Returning Mac where tmux or hooks broke -> opens .tools.
        let hooksBrokenPlan = InstallPlan(
            schema: 1,
            parts: [.init(part: "hooks", state: .changes, summary: "hooks")],
            agents: [.init(id: "agy", installed: true, loggedIn: true, ready: true)],
            missingTools: ["tmux"]
        )
        let hooksBroken = FirstRunLaunchGate.Prerequisites.evaluate(
            cliAvailable: true,
            plan: hooksBrokenPlan,
            selectedAgent: .agy,
            mode: .steward,
            hostGateReady: false
        )
        if case let .requireOnboarding(step, openHost, repair, _) = StartupPreflight.evaluate(
            welcomeSeen: true,
            resume: nil,
            prerequisites: hooksBroken,
            lang: .en
        ) {
            #expect(step == .tools)
            #expect(!openHost)
            #expect(repair)
        } else {
            Issue.record("Expected restart preflight to gate at .tools when tmux/hooks are missing")
        }

        // 5. Returning Mac where only optional skills changed (hooks & tmux still ready) -> launches runtime.
        let skillsUpdatePlan = InstallPlan(
            schema: 1,
            parts: [
                .init(part: "hooks", state: .ready, summary: nil),
                .init(part: "skills", state: .changes, summary: "SKILL.md"),
                .init(part: "tmux", state: .ready, summary: nil),
                .init(part: "starship", state: .ready, summary: nil),
                .init(part: "shell", state: .ready, summary: nil),
            ],
            agents: [.init(id: "agy", installed: true, loggedIn: true, ready: true)],
            missingTools: []
        )
        let restartWithSkillUpdate = FirstRunLaunchGate.Prerequisites.evaluate(
            cliAvailable: true,
            plan: skillsUpdatePlan,
            selectedAgent: .agy,
            mode: .host,
            hostGateReady: true,
            requireAllParts: false
        )
        #expect(StartupPreflight.evaluate(welcomeSeen: true, resume: nil, prerequisites: restartWithSkillUpdate) == .launchRuntime)

        // 6. First-run with Quit & Reopen resume checkpoint -> preserves exact step + Host setup.
        let resume = OnboardingResume(destination: .welcomeWithHostSetup, welcomeStep: .assistant)
        if case let .requireOnboarding(step, openHost, repair, _) = StartupPreflight.evaluate(
            welcomeSeen: false,
            resume: resume,
            prerequisites: healthy,
            lang: .en
        ) {
            #expect(step == .assistant)
            #expect(openHost)
            #expect(!repair)
        } else {
            Issue.record("Expected first-run to stay locked in onboarding even if tools are ready")
        }
    }

    @Test func startupPreflightWaitsForSlackBootHandshakeWithoutFalseGating() async {
        // 1. Daemon completes Socket Mode handshake on attempt #4 -> returns connected without gating.
        actor Counter {
            var count = 0
            func next() -> Int {
                count += 1
                return count
            }
        }
        let counter = Counter()
        let settled = await StartupPreflight.pollSlackStatusForBootHandshake(
            initial: SlackStatus(connected: false, workspaceName: "demo", ownerUserId: "U0123456789"),
            slackEnabled: true,
            configuredOwnerUserId: "U0123456789",
            maxWaitAttempts: 8,
            sleep: {}
        ) {
            let n = await counter.next()
            return SlackStatus(connected: n >= 4, workspaceName: "demo", ownerUserId: "U0123456789")
        }
        #expect(settled?.connected == true)
        #expect(await counter.count == 4)

        // 2. Disabled Slack / missing Owner / locked Keychain never wait (0 polls).
        let zeroCounter = Counter()
        let disabled = await StartupPreflight.pollSlackStatusForBootHandshake(
            initial: SlackStatus(connected: false),
            slackEnabled: false,
            configuredOwnerUserId: "U0123456789",
            maxWaitAttempts: 8,
            sleep: {}
        ) {
            _ = await zeroCounter.next()
            return SlackStatus(connected: true)
        }
        #expect(disabled?.connected == false)
        #expect(await zeroCounter.count == 0)

        let locked = await StartupPreflight.pollSlackStatusForBootHandshake(
            initial: SlackStatus(connected: false, keychainLocked: true),
            slackEnabled: true,
            configuredOwnerUserId: "U0123456789",
            maxWaitAttempts: 8,
            sleep: {}
        ) {
            _ = await zeroCounter.next()
            return SlackStatus(connected: true)
        }
        #expect(locked?.keychainLocked == true)
        #expect(await zeroCounter.count == 0)

        let noOwner = await StartupPreflight.pollSlackStatusForBootHandshake(
            initial: SlackStatus(connected: false),
            slackEnabled: true,
            configuredOwnerUserId: nil,
            maxWaitAttempts: 8,
            sleep: {}
        ) {
            _ = await zeroCounter.next()
            return SlackStatus(connected: true)
        }
        #expect(noOwner?.connected == false)
        #expect(await zeroCounter.count == 0)

        // 3. Stops early if Keychain becomes locked mid-poll.
        let lockMidCounter = Counter()
        let lockedMid = await StartupPreflight.pollSlackStatusForBootHandshake(
            initial: SlackStatus(connected: false, ownerUserId: "U0123456789"),
            slackEnabled: true,
            configuredOwnerUserId: "U0123456789",
            maxWaitAttempts: 8,
            sleep: {}
        ) {
            let n = await lockMidCounter.next()
            return SlackStatus(connected: false, ownerUserId: "U0123456789", keychainLocked: n == 2)
        }
        #expect(lockedMid?.keychainLocked == true)
        #expect(await lockMidCounter.count == 2)
    }
}
