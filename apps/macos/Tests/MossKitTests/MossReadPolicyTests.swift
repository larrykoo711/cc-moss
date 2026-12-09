import Testing
@testable import MossKit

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
}
