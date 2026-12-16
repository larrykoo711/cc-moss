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

    @Test func welcomePolicyRevisionMigrationForceRerunAndMarkCompleted() {
        let d = defaults()

        // 1. Fresh install: no keys set -> completedRevision = 0, requires onboarding.
        #expect(WelcomePolicy.completedRevision(in: d) == 0)
        #expect(WelcomePolicy.requiresOnboarding(in: d))
        #expect(WelcomeFlow.shouldShow(d))
        #expect(FirstRunLaunchGate.isLocked(d))

        // 2. Legacy returning user (`welcomeSeen = true`, no `welcomeCompletedRevision`):
        //    auto-migrated to revision 1 so minor upgrades never force Welcome.
        let legacy = defaults()
        legacy.set(true, forKey: WelcomeFlow.seenKey)
        #expect(legacy.object(forKey: WelcomePolicy.completedRevisionKey) == nil)
        #expect(WelcomePolicy.completedRevision(in: legacy) == WelcomePolicy.legacyMigratedRevision)
        #expect(legacy.integer(forKey: WelcomePolicy.completedRevisionKey) == 1)
        #expect(!WelcomePolicy.requiresOnboarding(in: legacy))
        #expect(!WelcomeFlow.shouldShow(legacy))
        #expect(!FirstRunLaunchGate.isLocked(legacy))
        // Future major bump (requiredRevision = 2) still triggers re-onboarding for legacy rev 1.
        #expect(WelcomePolicy.requiresOnboarding(in: legacy, requiredRevision: 2))

        // 3. Explicit force-rerun via UserDefaults (`welcomeForceRerun`).
        legacy.set(true, forKey: WelcomePolicy.forceRerunDefaultsKey)
        #expect(WelcomePolicy.forceRerunFlag(in: legacy))
        #expect(WelcomePolicy.isForceRerunEnabled(defaults: legacy))
        #expect(WelcomePolicy.requiresOnboarding(in: legacy))
        #expect(WelcomeFlow.shouldShow(legacy))

        // 4. markCompleted / markSeen persists welcomeSeen = true, completedRevision = current,
        //    and clears the one-shot UserDefaults welcomeForceRerun flag.
        WelcomeFlow.markSeen(legacy)
        #expect(legacy.bool(forKey: WelcomeFlow.seenKey))
        #expect(legacy.integer(forKey: WelcomePolicy.completedRevisionKey) == WelcomePolicy.currentRequiredRevision)
        #expect(legacy.object(forKey: WelcomePolicy.forceRerunDefaultsKey) == nil)
        #expect(!WelcomePolicy.forceRerunFlag(in: legacy))
        #expect(!WelcomePolicy.requiresOnboarding(in: legacy))

        // 5. Explicit force-rerun via config.toml (`app.welcome_force_rerun`) parser.
        for truthy in ["true", "TRUE", " 1 ", "yes", "Yes"] {
            #expect(WelcomePolicy.parseConfigBool(truthy))
            #expect(WelcomePolicy.isForceRerunEnabled(defaults: legacy, configRawValue: truthy))
            #expect(WelcomePolicy.requiresOnboarding(in: legacy, configForceRerunRaw: truthy))
        }
        for falsy in [nil, "", "false", "0", "no", "off", "random"] {
            #expect(!WelcomePolicy.parseConfigBool(falsy))
            #expect(!WelcomePolicy.isForceRerunEnabled(defaults: legacy, configRawValue: falsy))
            #expect(!WelcomePolicy.requiresOnboarding(in: legacy, configForceRerunRaw: falsy))
        }
    }

    @Test func startupPreflightPolicyForFirstRunUpgradesMajorBumpForceRerunAndResume() {
        let readyPlan = InstallPlan(
            schema: 1,
            parts: InstallPlan.shown.map { .init(part: $0, state: .ready, summary: nil) },
            agents: [.init(id: "agy", installed: true, loggedIn: true, ready: true)],
            missingTools: []
        )
        let healthy = FirstRunLaunchGate.Prerequisites.evaluate(
            cliAvailable: true,
            plan: readyPlan,
            selectedAgent: .agy,
            mode: .host,
            hostGateReady: true
        )

        // 1. True first run (`welcomeSeen = false`, `completedRevision = 0`) -> `.requireOnboarding`.
        if case let .requireOnboarding(step, openHost, repair, _) = StartupPreflight.evaluate(
            welcomeSeen: false,
            completedRevision: 0,
            requiredRevision: WelcomePolicy.currentRequiredRevision,
            forceRerun: false,
            resume: nil,
            prerequisites: healthy,
            lang: .en
        ) {
            #expect(step == .welcome)
            #expect(!openHost)
            #expect(!repair)
        } else {
            Issue.record("Expected first run to require onboarding")
        }

        // 2. Legacy returning user (`welcomeSeen = true`, no completedRevision key):
        //    auto-migrated to rev 1 -> normal restart launches runtime EVEN IF a transient
        //    restart prerequisite (e.g. Slack/FDA/agent login/tmux/hooks) is not ready!
        let legacyDefaults = defaults()
        legacyDefaults.set(true, forKey: WelcomeFlow.seenKey)
        let migratedRev = WelcomePolicy.completedRevision(in: legacyDefaults)
        #expect(migratedRev == 1)

        let transientHostBlip = FirstRunLaunchGate.Prerequisites.evaluate(
            cliAvailable: true,
            plan: readyPlan,
            selectedAgent: .agy,
            mode: .host,
            hostGateReady: false
        )
        #expect(!transientHostBlip.isSatisfied)
        #expect(
            StartupPreflight.evaluate(
                welcomeSeen: true,
                completedRevision: migratedRev,
                requiredRevision: WelcomePolicy.currentRequiredRevision,
                forceRerun: false,
                resume: nil,
                prerequisites: transientHostBlip,
                lang: .en
            ) == .launchRuntime
        )

        let transientLoginBlipPlan = InstallPlan(
            schema: 1,
            parts: [.init(part: "hooks", state: .changes, summary: "hooks")],
            agents: [.init(id: "agy", installed: true, loggedIn: false, ready: false)],
            missingTools: ["tmux"]
        )
        let transientLoginBlip = FirstRunLaunchGate.Prerequisites.evaluate(
            cliAvailable: true,
            plan: transientLoginBlipPlan,
            selectedAgent: .agy,
            mode: .steward,
            hostGateReady: false
        )
        #expect(
            StartupPreflight.evaluate(
                welcomeSeen: true,
                completedRevision: migratedRev,
                requiredRevision: WelcomePolicy.currentRequiredRevision,
                forceRerun: false,
                resume: nil,
                prerequisites: transientLoginBlip,
                lang: .zh
            ) == .launchRuntime
        )

        // 3. Major release bump (`completedRevision = 1`, `requiredRevision = 2`) -> `.requireOnboarding`.
        if case let .requireOnboarding(step, openHost, repair, _) = StartupPreflight.evaluate(
            welcomeSeen: true,
            completedRevision: 1,
            requiredRevision: 2,
            forceRerun: false,
            resume: nil,
            prerequisites: healthy,
            lang: .en
        ) {
            #expect(step == .welcome)
            #expect(!openHost)
            #expect(!repair)
        } else {
            Issue.record("Expected major release revision bump to require onboarding")
        }

        // 4. Explicit `forceRerun = true` (from config.toml or UserDefaults) -> `.requireOnboarding`.
        if case let .requireOnboarding(step, openHost, repair, _) = StartupPreflight.evaluate(
            welcomeSeen: true,
            completedRevision: 1,
            requiredRevision: 1,
            forceRerun: true,
            resume: nil,
            prerequisites: healthy,
            lang: .en
        ) {
            #expect(step == .welcome)
            #expect(!openHost)
            #expect(!repair)
        } else {
            Issue.record("Expected explicit forceRerun override to require onboarding")
        }

        // 5. Active `OnboardingResume` checkpoints respect resume destination & step:
        // 5a. First-run with Quit & Reopen checkpoint -> preserves step + Host setup.
        let welcomeHostResume = OnboardingResume(destination: .welcomeWithHostSetup, welcomeStep: .assistant)
        if case let .requireOnboarding(step, openHost, repair, _) = StartupPreflight.evaluate(
            welcomeSeen: false,
            completedRevision: 0,
            resume: welcomeHostResume,
            prerequisites: healthy,
            lang: .en
        ) {
            #expect(step == .assistant)
            #expect(openHost)
            #expect(!repair)
        } else {
            Issue.record("Expected first-run resume to preserve step and Host setup")
        }

        // 5b. Returning user with active Welcome FDA Quit & Reopen checkpoint -> resumes Welcome step.
        let welcomeOnlyResume = OnboardingResume(destination: .welcome, welcomeStep: .startup)
        if case let .requireOnboarding(step, openHost, repair, _) = StartupPreflight.evaluate(
            welcomeSeen: true,
            completedRevision: 1,
            requiredRevision: 1,
            forceRerun: false,
            resume: welcomeOnlyResume,
            prerequisites: healthy,
            lang: .en
        ) {
            #expect(step == .startup)
            #expect(!openHost)
            #expect(!repair)
        } else {
            Issue.record("Expected active Welcome resume checkpoint to reopen Welcome at saved step")
        }

        // 5c. Returning user with Welcome + Host setup checkpoint -> resumes Welcome + Host setup.
        if case let .requireOnboarding(step, openHost, repair, _) = StartupPreflight.evaluate(
            welcomeSeen: true,
            completedRevision: 1,
            requiredRevision: 1,
            forceRerun: false,
            resume: welcomeHostResume,
            prerequisites: healthy,
            lang: .en
        ) {
            #expect(step == .assistant)
            #expect(openHost)
            #expect(!repair)
        } else {
            Issue.record("Expected active Welcome+Host resume checkpoint to reopen Host setup in Welcome")
        }

        // 5d. Returning user with standalone Host setup checkpoint (Settings › Moss) -> launches runtime
        //     so AppDelegate can reopen standalone HostModeSetupWindow without locking inside Welcome.
        let hostOnlyResume = OnboardingResume(destination: .hostSetupOnly, welcomeStep: .assistant)
        #expect(
            StartupPreflight.evaluate(
                welcomeSeen: true,
                completedRevision: 1,
                requiredRevision: 1,
                forceRerun: false,
                resume: hostOnlyResume,
                prerequisites: healthy,
                lang: .en
            ) == .launchRuntime
        )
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
