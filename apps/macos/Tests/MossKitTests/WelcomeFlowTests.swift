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
}
