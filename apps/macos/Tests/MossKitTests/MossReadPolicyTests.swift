import Foundation
import Testing
@testable import MossKit

private actor ConcurrencyProbe {
    private(set) var current = 0
    private(set) var maxInFlight = 0
    private(set) var statusCalls = 0
    private(set) var chatCalls = 0
    private(set) var overlapped = false
    private var arrived = 0
    private var waiters: [CheckedContinuation<Void, Never>] = []

    func beginStatus() {
        statusCalls += 1
        current += 1
        maxInFlight = max(maxInFlight, current)
    }

    func endStatus() {
        current -= 1
    }

    func beginChat() {
        chatCalls += 1
        current += 1
        maxInFlight = max(maxInFlight, current)
    }

    func endChat() {
        current -= 1
    }

    /// Waits until two tasks are simultaneously inside the barrier (or times out if serialized).
    func waitForPeer(timeoutMillis: Int = 400) async {
        arrived += 1
        if arrived >= 2 {
            overlapped = true
            let pending = waiters
            waiters.removeAll()
            pending.forEach { $0.resume() }
            return
        }
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            waiters.append(continuation)
            Task {
                try? await Task.sleep(for: .milliseconds(timeoutMillis))
                self.releaseTimedOutWaiters()
            }
        }
    }

    private func releaseTimedOutWaiters() {
        guard !waiters.isEmpty else { return }
        let pending = waiters
        waiters.removeAll()
        pending.forEach { $0.resume() }
    }
}

@Suite struct MossReadPolicyTests {
    @Test func coldStartPrimesStatusAndChatEvenWhileHidden() {
        let plan = MossReadPolicy.plan(
            panelShown: false,
            onMossPage: false,
            hasLoaded: false,
            chatDirty: false,
            awaitingPanelReply: false
        )
        #expect(plan == MossReadPolicy.Plan(status: true, chat: true))
    }

    @Test func backgroundSlackChatterSkipsStatusAndChatReads() {
        // Hidden panel on Sessions tab.
        #expect(MossReadPolicy.plan(
            panelShown: false,
            onMossPage: false,
            hasLoaded: true,
            chatDirty: true,
            awaitingPanelReply: false
        ) == .none)

        // Hidden panel whose last active tab was Moss still hibernates completely.
        #expect(MossReadPolicy.plan(
            panelShown: false,
            onMossPage: true,
            hasLoaded: true,
            chatDirty: true,
            awaitingPanelReply: false
        ) == .none)

        #expect(!MossReadPolicy.shouldReadOnChatFileChange(
            panelShown: false,
            onMossPage: true,
            awaitingPanelReply: false
        ))
    }

    @Test func pendingPanelReplyKeepsBackgroundSyncAlive() {
        #expect(MossReadPolicy.shouldReadOnChatFileChange(
            panelShown: false,
            onMossPage: false,
            awaitingPanelReply: true
        ))
        #expect(MossReadPolicy.plan(
            panelShown: false,
            onMossPage: false,
            hasLoaded: true,
            chatDirty: false,
            awaitingPanelReply: true
        ) == MossReadPolicy.Plan(status: true, chat: true))
    }

    @Test func panelOpenOnAnotherTabHydratesOnlyOnOpeningEdgeWhenDirty() {
        // Already open on Sessions: registry refreshes update status, not 10-message chat.
        #expect(MossReadPolicy.plan(
            panelShown: true,
            onMossPage: false,
            hasLoaded: true,
            chatDirty: true,
            awaitingPanelReply: false,
            panelJustOpened: false
        ) == MossReadPolicy.Plan(status: true, chat: false))

        // Chat file events while looking at Sessions only mark dirty.
        #expect(!MossReadPolicy.shouldReadOnChatFileChange(
            panelShown: true,
            onMossPage: false,
            awaitingPanelReply: false
        ))

        // Opening the panel with dirty chat hydrates once so the rail unread dot is accurate.
        #expect(MossReadPolicy.plan(
            panelShown: true,
            onMossPage: false,
            hasLoaded: true,
            chatDirty: true,
            awaitingPanelReply: false,
            panelJustOpened: true
        ) == MossReadPolicy.Plan(status: true, chat: true))

        // Opening the panel when nothing changed skips chat.
        #expect(MossReadPolicy.plan(
            panelShown: true,
            onMossPage: false,
            hasLoaded: true,
            chatDirty: false,
            awaitingPanelReply: false,
            panelJustOpened: true
        ) == MossReadPolicy.Plan(status: true, chat: false))
    }

    @Test func mossPageOnScreenAndExplicitForceAlwaysReadBoth() {
        #expect(MossReadPolicy.shouldReadOnChatFileChange(
            panelShown: true,
            onMossPage: true,
            awaitingPanelReply: false
        ))
        #expect(MossReadPolicy.plan(
            panelShown: true,
            onMossPage: true,
            hasLoaded: true,
            chatDirty: false,
            awaitingPanelReply: false
        ) == MossReadPolicy.Plan(status: true, chat: true))

        #expect(MossReadPolicy.plan(
            panelShown: false,
            onMossPage: false,
            hasLoaded: true,
            chatDirty: false,
            awaitingPanelReply: false,
            forceChat: true
        ) == MossReadPolicy.Plan(status: true, chat: true))
    }

    @Test func hostModeNeverReadsChatUnlessForced() {
        // On-screen Host mode reads status (including kube snapshot), never mossChat.
        #expect(MossReadPolicy.plan(
            panelShown: true,
            onMossPage: true,
            hasLoaded: false,
            hasStatus: true,
            chatDirty: true,
            awaitingPanelReply: false,
            isHostMode: true
        ) == MossReadPolicy.Plan(status: true, chat: false))

        // Hidden Host mode after initial status skips both status and chat.
        #expect(MossReadPolicy.plan(
            panelShown: false,
            onMossPage: true,
            hasLoaded: false,
            hasStatus: true,
            chatDirty: true,
            awaitingPanelReply: false,
            isHostMode: true
        ) == .none)

        // Cold start in Host mode without status still fetches status once.
        #expect(MossReadPolicy.plan(
            panelShown: false,
            onMossPage: false,
            hasLoaded: false,
            hasStatus: false,
            chatDirty: false,
            awaitingPanelReply: false,
            isHostMode: true
        ) == MossReadPolicy.Plan(status: true, chat: false))

        // Slack writing chat.jsonl in Host mode never schedules a chat read.
        #expect(!MossReadPolicy.shouldReadOnChatFileChange(
            panelShown: true,
            onMossPage: true,
            awaitingPanelReply: false,
            isHostMode: true
        ))
    }

    @Test func hostModeReadsChatWhileAwaitingPanelReply() {
        #expect(MossReadPolicy.plan(
            panelShown: false,
            onMossPage: false,
            hasLoaded: false,
            hasStatus: true,
            chatDirty: true,
            awaitingPanelReply: true,
            isHostMode: true
        ) == MossReadPolicy.Plan(status: true, chat: true))

        #expect(MossReadPolicy.plan(
            panelShown: true,
            onMossPage: true,
            hasLoaded: true,
            hasStatus: true,
            chatDirty: false,
            awaitingPanelReply: true,
            isHostMode: true
        ) == MossReadPolicy.Plan(status: true, chat: true))

        #expect(MossReadPolicy.shouldReadOnChatFileChange(
            panelShown: false,
            onMossPage: false,
            awaitingPanelReply: true,
            isHostMode: true
        ))

        #expect(MossReadPolicy.shouldReadOnChatFileChange(
            panelShown: true,
            onMossPage: true,
            awaitingPanelReply: true,
            isHostMode: true
        ))
    }

    // MARK: - Conditional parallel execution & dynamic polling (T3.2)

    @Test func stewardSteadyStateRunsStatusAndChatConcurrently() async {
        let probe = ConcurrencyProbe()
        let expectedStatus = MossStatus(enabled: true, running: true, daemonRunning: true, mode: .steward)
        let expectedChat = MossChat(messages: [
            MossMessage(id: "m1", at: Date(timeIntervalSince1970: 1_700_000_000), from: .moss, text: "Hello"),
        ])

        let input = MossReadInput(
            panelShown: true,
            onMossPage: true,
            hasLoaded: true,
            hasStatus: true,
            chatDirty: true,
            awaitingPanelReply: false,
            panelJustOpened: false,
            isHostMode: false,
            forceStatus: false,
            forceChat: false
        )

        let started = Date()
        let outcome = await MossReadPolicy.execute(
            input: input,
            fetchStatus: {
                await probe.beginStatus()
                await probe.waitForPeer()
                await probe.endStatus()
                return .success(expectedStatus)
            },
            fetchChat: {
                await probe.beginChat()
                await probe.waitForPeer()
                await probe.endChat()
                return expectedChat
            }
        )
        let elapsed = Date().timeIntervalSince(started)

        #expect(await probe.maxInFlight == 2)
        #expect(await probe.overlapped == true)
        #expect(await probe.statusCalls == 1)
        #expect(await probe.chatCalls == 1)
        #expect(elapsed < 0.35)
        #expect(outcome.didRun == true)
        #expect(outcome.status == expectedStatus)
        #expect(outcome.appliedChat == expectedChat)
        #expect(outcome.nextChatDirty == false)
    }

    @Test func hostSteadyStateSkipsChatAndStewardToHostDiscardsParallelChat() async {
        // 1. Host steady state: prePlan.chat == false and status stays .host -> zero chat calls.
        let hostProbe = ConcurrencyProbe()
        let hostStatus = MossStatus(enabled: true, running: true, daemonRunning: true, mode: .host)
        let hostInput = MossReadInput(
            panelShown: true,
            onMossPage: true,
            hasLoaded: false,
            hasStatus: true,
            chatDirty: true,
            awaitingPanelReply: false,
            panelJustOpened: false,
            isHostMode: true,
            forceStatus: false,
            forceChat: false
        )
        let hostOutcome = await MossReadPolicy.execute(
            input: hostInput,
            fetchStatus: {
                await hostProbe.beginStatus()
                await hostProbe.endStatus()
                return .success(hostStatus)
            },
            fetchChat: {
                await hostProbe.beginChat()
                await hostProbe.endChat()
                return MossChat(messages: [])
            }
        )
        #expect(await hostProbe.statusCalls == 1)
        #expect(await hostProbe.chatCalls == 0)
        #expect(hostOutcome.status == hostStatus)
        #expect(hostOutcome.appliedChat == nil)

        // 2. Steward -> Host transition during parallel fetch: chat fetched concurrently is silently discarded.
        let transitionProbe = ConcurrencyProbe()
        let transitionInput = MossReadInput(
            panelShown: true,
            onMossPage: true,
            hasLoaded: true,
            hasStatus: true,
            chatDirty: true,
            awaitingPanelReply: false,
            panelJustOpened: false,
            isHostMode: false,
            forceStatus: false,
            forceChat: false
        )
        let discardedChat = MossChat(messages: [
            MossMessage(id: "m2", at: Date(timeIntervalSince1970: 1_700_000_001), from: .moss, text: "Stale Steward reply"),
        ])
        let transitionOutcome = await MossReadPolicy.execute(
            input: transitionInput,
            fetchStatus: {
                await transitionProbe.beginStatus()
                await transitionProbe.endStatus()
                return .success(hostStatus)
            },
            fetchChat: {
                await transitionProbe.beginChat()
                await transitionProbe.endChat()
                return discardedChat
            }
        )
        #expect(await transitionProbe.statusCalls == 1)
        #expect(await transitionProbe.chatCalls == 1)
        #expect(transitionOutcome.status == hostStatus)
        #expect(transitionOutcome.appliedChat == nil)
        #expect(transitionOutcome.nextChatDirty == true)
    }

    @Test func hostToStewardTransitionHydratesChatInSameTick() async {
        let probe = ConcurrencyProbe()
        let stewardStatus = MossStatus(enabled: true, running: true, daemonRunning: true, mode: .steward)
        let hydratedChat = MossChat(messages: [
            MossMessage(id: "m3", at: Date(timeIntervalSince1970: 1_700_000_002), from: .moss, text: "Back in Steward"),
        ])
        let input = MossReadInput(
            panelShown: true,
            onMossPage: true,
            hasLoaded: true,
            hasStatus: true,
            chatDirty: true,
            awaitingPanelReply: false,
            panelJustOpened: false,
            isHostMode: true,
            forceStatus: false,
            forceChat: false
        )
        let outcome = await MossReadPolicy.execute(
            input: input,
            fetchStatus: {
                await probe.beginStatus()
                await probe.endStatus()
                return .success(stewardStatus)
            },
            fetchChat: {
                await probe.beginChat()
                await probe.endChat()
                return hydratedChat
            }
        )
        #expect(await probe.statusCalls == 1)
        #expect(await probe.chatCalls == 1)
        #expect(outcome.status == stewardStatus)
        #expect(outcome.appliedChat == hydratedChat)
        #expect(outcome.nextChatDirty == false)
    }

    @Test func chatFailureRestoresDirtyFlag() async {
        let stewardStatus = MossStatus(enabled: true, running: true, daemonRunning: true, mode: .steward)
        let input = MossReadInput(
            panelShown: true,
            onMossPage: true,
            hasLoaded: true,
            hasStatus: true,
            chatDirty: false,
            awaitingPanelReply: false,
            panelJustOpened: false,
            isHostMode: false,
            forceStatus: false,
            forceChat: false
        )
        let outcome = await MossReadPolicy.execute(
            input: input,
            fetchStatus: { .success(stewardStatus) },
            fetchChat: { nil }
        )
        #expect(outcome.status == stewardStatus)
        #expect(outcome.appliedChat == nil)
        #expect(outcome.nextChatDirty == true)
    }

    @Test func pagePollIntervalBacksOffWhenIdleAndHostMode() {
        #expect(MossReadPolicy.pagePollInterval(activity: .thinking, hasPendingPanelReplies: false, isHostMode: false, eventStreamActive: true) == 3)
        #expect(MossReadPolicy.pagePollInterval(activity: .idle, hasPendingPanelReplies: true, isHostMode: false, eventStreamActive: true) == 3)
        #expect(MossReadPolicy.pagePollInterval(activity: .idle, hasPendingPanelReplies: false, isHostMode: false, eventStreamActive: true) == 15)
        #expect(MossReadPolicy.pagePollInterval(activity: .idle, hasPendingPanelReplies: false, isHostMode: false, eventStreamActive: false) == 10)
        #expect(MossReadPolicy.pagePollInterval(activity: .idle, hasPendingPanelReplies: false, isHostMode: true, eventStreamActive: true) == 15)
        #expect(MossReadPolicy.pagePollInterval(activity: .off, hasPendingPanelReplies: false, isHostMode: false, eventStreamActive: true) == 30)
    }

    @Test func hostSetupPollPolicyDecouplesReadyAndUnfocusedStates() {
        #expect(HostSetupPollPolicy.interval(hasLoaded: false, gateReady: false, appActive: true) == 3)
        #expect(HostSetupPollPolicy.interval(hasLoaded: true, gateReady: false, appActive: true) == 3)
        #expect(HostSetupPollPolicy.interval(hasLoaded: true, gateReady: false, appActive: false) == 5)
        #expect(HostSetupPollPolicy.interval(hasLoaded: true, gateReady: true, appActive: true) == 15)
        #expect(HostSetupPollPolicy.interval(hasLoaded: true, gateReady: true, appActive: false) == nil)
    }

    @Test func resolveChatDirtyPreservesConcurrentWriteAcrossInFlightRead() {
        let chat = MossChat(messages: [
            MossMessage(id: "m1", at: Date(timeIntervalSince1970: 1_700_000_010), from: .moss, text: "Done"),
        ])
        let appliedOutcome = MossReadOutcome(
            didRun: true,
            status: MossStatus(enabled: true, running: true, daemonRunning: true, mode: .steward),
            statusAttempted: true,
            statusError: nil,
            appliedChat: chat,
            nextChatDirty: false
        )

        // 1. Clean read with no concurrent write: clears dirty flag.
        #expect(MossReadPolicy.resolveChatDirty(
            currentDirty: true,
            capturedVersion: 4,
            currentVersion: 4,
            outcome: appliedOutcome
        ) == false)

        // 2. Chat file changed while `readMoss()` was in flight: version bumped -> dirty MUST stay true.
        #expect(MossReadPolicy.resolveChatDirty(
            currentDirty: true,
            capturedVersion: 4,
            currentVersion: 5,
            outcome: appliedOutcome
        ) == true)

        // 3. Status-only read (`postPlan.chat == false`, `appliedChat == nil`, `nextChatDirty == false`)
        //    must NEVER clobber a concurrent `chatDirty = true` set while the read was running.
        let statusOnlyOutcome = MossReadOutcome(
            didRun: true,
            status: MossStatus(enabled: true, running: true, daemonRunning: true, mode: .host),
            statusAttempted: true,
            statusError: nil,
            appliedChat: nil,
            nextChatDirty: false
        )
        #expect(MossReadPolicy.resolveChatDirty(
            currentDirty: true,
            capturedVersion: 7,
            currentVersion: 8,
            outcome: statusOnlyOutcome
        ) == true)
        #expect(MossReadPolicy.resolveChatDirty(
            currentDirty: false,
            capturedVersion: 7,
            currentVersion: 7,
            outcome: statusOnlyOutcome
        ) == false)

        // 4. Failed chat read (`nextChatDirty == true`) always keeps/sets dirty true.
        let failedChatOutcome = MossReadOutcome(
            didRun: true,
            status: MossStatus(enabled: true, running: true, daemonRunning: true, mode: .steward),
            statusAttempted: true,
            statusError: nil,
            appliedChat: nil,
            nextChatDirty: true
        )
        #expect(MossReadPolicy.resolveChatDirty(
            currentDirty: false,
            capturedVersion: 9,
            currentVersion: 9,
            outcome: failedChatOutcome
        ) == true)
    }
}
