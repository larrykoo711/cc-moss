import Foundation
import Testing
@testable import MossKit

private func reply(_ id: String, to: String?) -> MossMessage {
    MossMessage(id: id, from: .moss, text: "ok", replyTo: to)
}

@Suite struct MossReplyRoutingTests {
    @Test func onTheMossPageNothing() {
        let ctx = AlertContext(petEnabled: true, petVisible: true, panelOpen: true)
        #expect(MossReplyRouter.destination(in: ctx, onMossPage: true) == .none)
    }

    @Test func panelOnAnotherPageWithMoInViewIsMo() {
        let ctx = AlertContext(petEnabled: true, petVisible: true, panelOpen: true)
        #expect(MossReplyRouter.destination(in: ctx, onMossPage: false) == .pet)
    }

    @Test func moInViewIsMo() {
        let ctx = AlertContext(petEnabled: true, petVisible: true)
        #expect(MossReplyRouter.destination(in: ctx, onMossPage: false) == .pet)
        #expect(MossReplyRouter.destination(in: ctx, onMossPage: true) == .pet, "the panel is closed")
    }

    @Test func otherwiseANotification() {
        #expect(MossReplyRouter.destination(in: AlertContext(), onMossPage: false) == .notification)
        let hidden = AlertContext(petEnabled: true, petVisible: false, panelOpen: true)
        #expect(MossReplyRouter.destination(in: hidden, onMossPage: false) == .notification)
    }

    @Test func quietHoursAndTheSettingStillCount() {
        #expect(MossReplyRouter.destination(in: AlertContext(doNotDisturb: true), onMossPage: false) == .none)
        let onlyNotes = AlertContext(mode: .notificationsOnly, petEnabled: true, petVisible: true)
        #expect(MossReplyRouter.destination(in: onlyNotes, onMossPage: false) == .notification)
    }

    @Test func historyAtLaunchIsNeverTold() {
        var watch = MossReplyWatch()
        watch.sent("1")
        #expect(watch.arrived([reply("2", to: "1")]).isEmpty)
    }

    @Test func aNewAnswerToThePanelIsToldOnce() {
        var watch = MossReplyWatch()
        _ = watch.arrived([])
        watch.sent("1")
        let new = [reply("2", to: "1")]
        #expect(watch.arrived(new).map(\.id) == ["2"])
        #expect(watch.arrived(new).isEmpty)
    }

    @Test func answersToSomethingElseAreNotTold() {
        var watch = MossReplyWatch()
        _ = watch.arrived([])
        #expect(watch.arrived([reply("2", to: "from-the-terminal"), reply("3", to: nil)]).isEmpty)
        let digest = MossMessage(id: "4", from: .events, text: "[动态]")
        #expect(watch.arrived([digest]).isEmpty)
    }

    @Test func theNoteOpensTheMossPage() {
        let note = MossReplyRouter.note(for: MossMessage(id: "9", from: .moss, text: "**api-review** is waiting\nfor you"), lang: .en)
        #expect(note.slotId == MossReplyRouter.slot)
        #expect(note.title == "Moss replied")
        #expect(note.body == "**api-review** is waiting for you")
    }

    private func finished(_ id: Int, _ slot: String) -> SessionAlert {
        SessionAlert(id: id, slotId: slot, kind: .finished, name: slot, at: Date(timeIntervalSince1970: 0))
    }

    private func mossAlert(_ id: Int) -> SessionAlert {
        MossReplyRouter.alert(for: reply("r\(id)", to: "1"), id: id, at: Date(timeIntervalSince1970: 0))
    }

    @Test func aReplyNeverMergesWithASessionsTurn() {
        var d = PetDirector(mode: .active, phrases: Catchphrases(seed: 7))
        d.take(finished(1, "A"), at: 0)
        d.take(mossAlert(2), at: 0.5) // within the 1.5 s merge window
        #expect(d.message?.kind == .mossReply)
        #expect(d.message?.slots == [MossReplyRouter.slot])
        d.take(finished(3, "B"), at: 1)
        #expect(d.message?.kind == .mossReply, "a session's turn doesn't take its place")
        #expect(d.message?.slots == [MossReplyRouter.slot])
    }

    @Test func severalRepliesAreOneMessageAboutMoss() {
        var d = PetDirector(mode: .active, phrases: Catchphrases(seed: 7))
        d.take(mossAlert(1), at: 0)
        d.take(mossAlert(2), at: 0.5)
        let message = d.message
        #expect(message?.alerts.count == 1)
        #expect(message?.text(names: ["Moss"]).title == L.t("Moss replied", "Moss 回你了"))
        #expect(message?.text(names: ["Moss"]).primary == L.t("Open Panel", "打开面板"))
        #expect(message?.action == .open)
    }

    @Test func aLongAnswerIsCut() {
        let long = MossMessage(id: "9", from: .moss, text: String(repeating: "a", count: 200))
        #expect(MossReplyRouter.excerpt(long).count == 90)
    }

    @Test func awaitingTracksOnlyUnansweredPanelMessagesAndExpires() {
        let t0 = Date(timeIntervalSince1970: 1_000)
        var watch = MossReplyWatch()
        #expect(!watch.hasAwaiting(at: t0))

        // Slack or external history does not make the panel await anything.
        _ = watch.arrived([MossMessage(id: "s1", from: .you, text: "hi from slack")], at: t0)
        #expect(!watch.hasAwaiting(at: t0))

        // Sending from the panel keeps background sync awake until answered.
        watch.sent("p1", at: t0)
        #expect(watch.hasAwaiting(at: t0.addingTimeInterval(60)))

        // A reply tied to p1 ends the wait immediately.
        let arrived = watch.arrived([reply("r1", to: "p1")], at: t0.addingTimeInterval(120))
        #expect(arrived.map(\.id) == ["r1"])
        #expect(!watch.hasAwaiting(at: t0.addingTimeInterval(120)))

        // A failed panel send ends the wait immediately.
        watch.sent("p2", at: t0)
        _ = watch.arrived([MossMessage(id: "p2", from: .you, text: "retry", delivery: .failed)], at: t0.addingTimeInterval(10))
        #expect(!watch.hasAwaiting(at: t0.addingTimeInterval(10)))

        // An unlinked Moss reply after a panel send also ends the wait.
        watch.sent("p3", at: t0)
        _ = watch.arrived([
            MossMessage(id: "p3", from: .you, text: "check"),
            reply("r3", to: nil),
        ], at: t0.addingTimeInterval(20))
        #expect(!watch.hasAwaiting(at: t0.addingTimeInterval(20)))

        // Even if a reply never arrives, awaiting expires past the TTL.
        watch.sent("p4", at: t0)
        #expect(watch.hasAwaiting(at: t0.addingTimeInterval(MossReplyWatch.awaitingTTL - 1)))
        #expect(!watch.hasAwaiting(at: t0.addingTimeInterval(MossReplyWatch.awaitingTTL + 1)))
    }

    @Test func repliedDeliveryAndFullPageEvictionClearAwaiting() {
        let t0 = Date(timeIntervalSince1970: 5_000)
        var watch = MossReplyWatch()
        _ = watch.arrived([], at: t0)

        // `delivery == .replied` ends the wait even if the reply message fell out of the slice.
        watch.sent("p-replied", at: t0)
        _ = watch.arrived([
            MossMessage(id: "p-replied", at: t0, from: .you, text: "done?", delivery: .replied),
        ], limit: 10, at: t0.addingTimeInterval(5))
        #expect(!watch.hasAwaiting(at: t0.addingTimeInterval(5)))

        // Partial page newer than sentAt does not prematurely drop awaiting.
        watch.sent("p-evict", at: t0)
        _ = watch.arrived([
            MossMessage(id: "e0", at: t0.addingTimeInterval(5), from: .events, text: "[events]"),
        ], limit: 10, at: t0.addingTimeInterval(10))
        #expect(watch.hasAwaiting(at: t0.addingTimeInterval(10)))

        // Full 10-message page where `p-evict` is still present at index 0 keeps awaiting alive.
        var presentPage: [MossMessage] = [
            MossMessage(id: "p-evict", at: t0.addingTimeInterval(1), from: .you, text: "wait", delivery: .sent),
        ]
        presentPage.append(contentsOf: (1..<10).map { i in
            MossMessage(id: "d\(i)", at: t0.addingTimeInterval(Double(1 + i)), from: .events, text: "[events] \(i)")
        })
        _ = watch.arrived(presentPage, limit: 10, at: t0.addingTimeInterval(15))
        #expect(watch.hasAwaiting(at: t0.addingTimeInterval(15)))

        // Full 10-message page strictly newer than sentAt (and without `p-evict`) clears awaiting.
        let evictedPage = (0..<10).map { i in
            MossMessage(id: "n\(i)", at: t0.addingTimeInterval(Double(20 + i)), from: .events, text: "[events] \(i)")
        }
        _ = watch.arrived(evictedPage, limit: 10, at: t0.addingTimeInterval(35))
        #expect(!watch.hasAwaiting(at: t0.addingTimeInterval(35)))
    }
}
