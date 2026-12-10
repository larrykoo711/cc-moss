import Foundation
import Testing
@testable import MossKit

@Suite struct StateTests {
    // The same rules as the picker's State::of (crates/cc-moss/src/pick/app.rs).
    @Test func statesFollowThePicker() {
        let list = sessions([
            sessionJSON(id: "A", status: "running", busy: true),
            sessionJSON(id: "B", status: "running", busy: false),
            sessionJSON(id: "C", status: "interrupted"),
            sessionJSON(id: "D", status: "closed"),
        ])
        #expect(list.map(\.state) == [.working, .waiting, .interrupted, .closed])
    }

    @Test func unnamedSessionsFallBackLikeThePicker() {
        let inTmux = sessions([sessionJSON(id: "A", name: nil)])[0]
        #expect(inTmux.title == "x")
        let outside = sessions([sessionJSON(id: "B", name: nil, tmux: false)])[0]
        #expect(outside.title == "B-sid-00")
        #expect(!outside.inTmux)
    }

    @Test func noteWinsOverLastPrompt() {
        let withNote = sessions([sessionJSON(note: "stopped at the invoice script", lastPrompt: "run it")])[0]
        #expect(withNote.subtitle == "stopped at the invoice script")
        #expect(withNote.subtitleIsNote)
        let withoutNote = sessions([sessionJSON(lastPrompt: "run it")])[0]
        #expect(withoutNote.subtitle == "run it")
        #expect(!withoutNote.subtitleIsNote)
    }

    @Test func busyWithAttentionIsNeedsYou() {
        let list = sessions([
            sessionJSON(id: "P", status: "running", busy: true, attention: "permission"),
            sessionJSON(id: "Q", status: "running", busy: true, attention: "question"),
            sessionJSON(id: "I", status: "running", busy: true, attention: "input"),
            sessionJSON(id: "E", status: "running", busy: true, attention: ""),
            sessionJSON(id: "W", status: "running", busy: false, attention: ""),
            sessionJSON(id: "X", status: "interrupted", busy: false, attention: "permission"),
            sessionJSON(id: "Z", status: "closed", busy: false, attention: "question"),
        ])
        #expect(list.map(\.state) == [.needsYou, .needsYou, .needsYou, .working, .waiting, .interrupted, .closed])
    }

    @Test func stateIsRunningCoversLiveStatesOnly() {
        #expect(SessionState.needsYou.isRunning)
        #expect(SessionState.working.isRunning)
        #expect(SessionState.waiting.isRunning)
        #expect(!SessionState.interrupted.isRunning)
        #expect(!SessionState.closed.isRunning)
    }

    @Test func attentionRankAndHintOrder() {
        let list = sessions([
            sessionJSON(id: "P", status: "running", busy: true, attention: "permission"),
            sessionJSON(id: "Q", status: "running", busy: false, attention: "question"),
            sessionJSON(id: "I", status: "running", busy: false, attention: "input"),
            sessionJSON(id: "O", status: "running", busy: false, attention: "approval"),
            sessionJSON(id: "N", status: "running", busy: false, attention: nil),
            sessionJSON(id: "E", status: "running", busy: false, attention: ""),
        ])
        #expect(list[0].attentionRank < list[1].attentionRank)
        #expect(list[1].attentionRank < list[2].attentionRank)
        #expect(list[2].attentionRank < list[3].attentionRank)

        #expect(list[0].attentionHint(lang: .zh) == "等你同意")
        #expect(list[0].attentionHint(lang: .en) == "Needs your OK")
        #expect(list[1].attentionHint(lang: .zh) == "有个问题")
        #expect(list[1].attentionHint(lang: .en) == "Has a question")
        #expect(list[2].attentionHint(lang: .zh) == "等你回话")
        #expect(list[2].attentionHint(lang: .en) == "Waiting for your reply")
        #expect(list[3].attentionHint(lang: .zh) == "需要你")
        #expect(list[3].attentionHint(lang: .en) == "Needs you")
        #expect(list[4].attentionHint(lang: .zh) == nil)
        #expect(list[5].attentionHint(lang: .en) == nil)
    }

    @Test func osc7501ActivityRefinesRunningStateWhileKeepingLegacyDefault() {
        let list = sessions([
            // Fresh OSC 7501 blocked promotes to needsYou with fallback hint.
            with(sessionJSON(id: "B", status: "running", busy: false), [
                "activity": ["state": "blocked", "source": "osc7501"],
            ]),
            // Explicit hook attention still wins over OSC 7501 and keeps specific hint.
            with(sessionJSON(id: "A", status: "running", busy: false, attention: "permission"), [
                "activity": ["state": "idle", "source": "osc7501"],
            ]),
            // Fresh OSC 7501 working upgrades idle busy=false session.
            with(sessionJSON(id: "W", status: "running", busy: false), [
                "activity": ["state": "working", "source": "osc7501"],
            ]),
            // Fresh OSC 7501 idle/done demotes stale Hook::Working (busy=true).
            with(sessionJSON(id: "I", status: "running", busy: true), [
                "activity": ["state": "idle", "source": "osc7501"],
            ]),
            with(sessionJSON(id: "D", status: "running", busy: true), [
                "activity": ["state": "done", "source": "osc7501"],
            ]),
            // Non-osc7501 sources preserve exact legacy busy-based logic.
            with(sessionJSON(id: "H1", status: "running", busy: true), [
                "activity": ["state": "idle", "source": "hook"],
            ]),
            with(sessionJSON(id: "H2", status: "running", busy: false), [
                "activity": ["state": "blocked", "source": "heuristic"],
            ]),
            // Older CLI omitting activity preserves exact legacy logic.
            sessionJSON(id: "L", status: "running", busy: true),
            // Non-running statuses ignore OSC 7501 activity.
            with(sessionJSON(id: "X", status: "interrupted", busy: false), [
                "activity": ["state": "blocked", "source": "osc7501"],
            ]),
            with(sessionJSON(id: "Z", status: "closed", busy: false), [
                "activity": ["state": "working", "source": "osc7501"],
            ]),
        ])

        #expect(list[0].needsYou)
        #expect(list[0].state == .needsYou)
        #expect(list[0].attentionHint(lang: .en) == "Needs you")
        #expect(list[0].attentionHint(lang: .zh) == "需要你")

        #expect(list[1].needsYou)
        #expect(list[1].state == .needsYou)
        #expect(list[1].attentionHint(lang: .en) == "Needs your OK")
        #expect(list[1].attentionHint(lang: .zh) == "等你同意")

        #expect(!list[2].needsYou)
        #expect(list[2].state == .working)

        #expect(!list[3].needsYou)
        #expect(list[3].state == .waiting)

        #expect(!list[4].needsYou)
        #expect(list[4].state == .waiting)

        #expect(!list[5].needsYou)
        #expect(list[5].state == .working)

        #expect(!list[6].needsYou)
        #expect(list[6].state == .waiting)

        #expect(!list[7].needsYou)
        #expect(list[7].state == .working)

        #expect(!list[8].needsYou)
        #expect(list[8].state == .interrupted)

        #expect(!list[9].needsYou)
        #expect(list[9].state == .closed)
    }
}
