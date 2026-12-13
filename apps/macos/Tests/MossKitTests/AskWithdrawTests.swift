import Foundation
import Testing
@testable import MossKit

@Suite struct AskWithdrawTests {
    @Test func newQuestionsArrive() {
        var desk = AskDesk()
        let change = desk.update(asks([askJSON(id: "q1"), askJSON(id: "q2", kind: "permission")]))
        #expect(change.arrived.map(\.id) == ["q1", "q2"])
        #expect(change.gone.isEmpty)
        #expect(desk.cards.map(\.id) == ["q1", "q2"])
        // The same list again: nothing new.
        #expect(desk.update(asks([askJSON(id: "q1"), askJSON(id: "q2", kind: "permission")])) == AskDesk.Change())
    }

    /// Answered in the terminal, timed out, or the session ended: the
    /// question leaves `ask list`, and its card goes with it.
    @Test func cardWithdrawsWhenClosed() {
        var desk = AskDesk()
        desk.update(asks([askJSON(id: "q1"), askJSON(id: "q2")]))
        let change = desk.update(asks([askJSON(id: "q2")]))
        #expect(change.gone == ["q1"])
        #expect(desk.card("q1") == nil)
        #expect(desk.card("q2") != nil)
    }

    @Test func aChoosingCardGoesAtOnce() {
        var desk = AskDesk()
        desk.update(asks([askJSON(id: "q1", questions: [questionJSON("Any?", labels: ["x", "y"], multi: true)])]))
        _ = desk.edit("q1") { $0.choose("x") }
        #expect(desk.card("q1")?.phase == .choosing)
        let change = desk.update([])
        #expect(change.gone == ["q1"])
        #expect(desk.cards.isEmpty)
    }

    @Test func aSentCardStaysToSayHowItWent() {
        var desk = AskDesk()
        desk.update(asks([askJSON(id: "q1")]))
        let sent = desk.edit("q1") { $0.choose("SQLite") }
        #expect(sent == .choices([["SQLite"]]))
        // Our own answer closes it; the card waits for the outcome.
        #expect(desk.update([]).gone == ["q1"])
        #expect(desk.card("q1")?.phase == .submitting)
        desk.finish("q1", .answered)
        #expect(desk.card("q1")?.phase == .finished(.answered))
        #expect(desk.open.isEmpty)
        desk.clear("q1")
        #expect(desk.cards.isEmpty)
    }

    @Test func goneIsReportedOnce() {
        var desk = AskDesk()
        desk.update(asks([askJSON(id: "q1")]))
        _ = desk.edit("q1") { $0.choose("SQLite") }
        #expect(desk.update([]).gone == ["q1"])
        #expect(desk.update([]).gone.isEmpty)
    }

    @Test func aClearedCardDoesNotComeBack() {
        var desk = AskDesk()
        desk.update(asks([askJSON(id: "q1")]))
        _ = desk.edit("q1") { $0.choose("SQLite") }
        desk.finish("q1", .notWaiting)
        desk.clear("q1")
        // Still listed for a moment: no second card for it.
        #expect(desk.update(asks([askJSON(id: "q1")])).arrived.isEmpty)
        #expect(desk.cards.isEmpty)
    }

    /// `ask list` failed (or the feature is off): no cards, no error, and
    /// what was said about the questions is taken back.
    @Test func aFailedListShowsNothing() {
        var desk = AskDesk()
        desk.update(asks([askJSON(id: "q1")]))
        let change = desk.reset()
        #expect(desk.cards.isEmpty)
        #expect(change.gone == ["q1"])
    }

    @Test func theNameArrivesLater() {
        var desk = AskDesk()
        desk.update(asks([askJSON(id: "q1", name: nil)]))
        desk.update(asks([askJSON(id: "q1", name: "job-a")]))
        #expect(desk.card("q1")?.ask.sessionName == "job-a")
    }

    @Test func theFocusedCardComesFirstAndGoesWithIt() {
        var desk = AskDesk()
        desk.update(asks([askJSON(id: "q1"), askJSON(id: "q2")]))
        desk.focused = "q2"
        #expect(desk.ordered.map(\.id) == ["q2", "q1"])
        desk.update(asks([askJSON(id: "q1")]))
        #expect(desk.focused == nil)
    }

    @Test func waitingForInputSkipsQuestionsAndMossButIncludesOutsideTmuxForParity() {
        let list = sessions([
            sessionJSON(id: "A", name: "typing", attention: "input"),
            sessionJSON(id: "B", name: "asking", attention: "input"),
            sessionJSON(id: "C", name: "plain"),
            sessionJSON(id: "D", name: "no-tmux", tmux: false, attention: "input"),
            with(sessionJSON(id: "M", name: "moss", attention: "input"), ["role": "moss"]),
        ])
        let open = asks([askJSON(session: "B-sid-0000")])
        #expect(AskDesk.waitingForInput(list, asks: open).map(\.id) == ["A", "D"])
    }

    @Test func waitingForInputIncludesTimedOutPermissionAndQuestionSessions() {
        let list = sessions([
            sessionJSON(id: "A", name: "typing", attention: "input"),
            sessionJSON(id: "P", name: "perm-fallback", attention: "permission"),
            sessionJSON(id: "Q", name: "question-fallback", attention: "question"),
            sessionJSON(id: "P_OPEN", name: "perm-with-card", attention: "permission"),
        ])
        let open = asks([askJSON(session: "P_OPEN-sid-0000")])
        // Ordered by attentionRank: permission (0) < question (1) < input (2), skipping P_OPEN which has an active card.
        #expect(AskDesk.waitingForInput(list, asks: open).map(\.id) == ["P", "Q", "A"])
    }

    @Test func effectiveAttentionUnifiesHookAndOsc7501BlockedAndDeskCardsDeduplicateSubmitting() {
        let oscPerm = with(sessionJSON(id: "OSC_P", name: "osc-perm"), [
            "activity": ["state": "blocked", "source": "osc7501", "reason": "permission", "detail": "Approve Bash"],
        ])
        let oscQ = with(sessionJSON(id: "OSC_Q", name: "osc-q"), [
            "activity": ["state": "blocked", "source": "osc7501", "reason": "question"],
        ])
        let hookInput = sessionJSON(id: "HK_I", name: "hook-input", attention: "input")
        let list = sessions([hookInput, oscQ, oscPerm])

        #expect(list[2].effectiveAttention == "permission")
        #expect(list[2].needsYou)
        #expect(list[2].attentionRank == 0)
        #expect(list[2].attentionHint(lang: .en) == "Needs your OK")
        #expect(list[1].effectiveAttention == "question")
        #expect(list[1].attentionRank == 1)

        // Ordered by effectiveAttention rank: permission < question < input.
        #expect(AskDesk.waitingForInput(list, asks: []).map(\.id) == ["OSC_P", "OSC_Q", "HK_I"])

        // A card in `.submitting` / `.finished` phase still lives in `desk.cards`, so passing
        // `desk.cards.map(\.ask)` prevents a duplicate `.reply` row while `ls --json` catches up.
        var desk = AskDesk()
        desk.update(asks([askJSON(id: "a1", kind: "permission", session: "OSC_P-sid-0000")]))
        _ = desk.edit("a1") { $0.allow() }
        #expect(desk.card("a1")?.phase == .submitting)
        _ = desk.update([]) // ask left `ask list`, card remains in `.submitting`
        #expect(AskDesk.waitingForInput(list, asks: desk.cards.map(\.ask)).map(\.id) == ["OSC_Q", "HK_I"])

        desk.finish("a1", .answered)
        #expect(AskDesk.waitingForInput(list, asks: desk.cards.map(\.ask)).map(\.id) == ["OSC_Q", "HK_I"])
    }

    @Test func titlesComeFromThePanel() {
        let list = sessions([sessionJSON(id: "01A", name: "renamed")])
        #expect(AskDesk.sessionTitle(ask(askJSON(name: "job-a")), sessions: list) == "renamed")
        #expect(AskDesk.sessionTitle(ask(askJSON(session: "zz-unknown-id", name: "job-a")), sessions: list) == "job-a")
        #expect(AskDesk.sessionTitle(ask(askJSON(session: "zz-unknown-id", name: nil)), sessions: list) == "zz-unkno")
        #expect(AskDesk.slot(ask(), sessions: list) == "01A")
    }
}
