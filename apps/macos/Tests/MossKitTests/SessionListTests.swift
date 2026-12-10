import Foundation
import Testing
@testable import MossKit

@Suite struct SessionListTests {
    let list = sessions([
        sessionJSON(id: "A", name: "api", cwd: "/home/u/projects/acme"),
        sessionJSON(id: "B", name: "web", cwd: "/home/u/projects/acme"),
        sessionJSON(id: "C", name: "docs", cwd: "/home/u/projects/docs"),
    ])

    private func layout(pins: [String]) -> [SessionListItem] {
        let split = Pins(pins).split(list)
        return SessionList.items(pinned: split.pinned, projects: Grouping.projects(split.rest, home: "/home/u"),
                                 older: [], olderExpanded: false)
    }

    @Test func eachSessionOnceWithItsOwnId() {
        let items = layout(pins: ["B"])
        let ids = items.map(\.id)
        #expect(Set(ids).count == ids.count, "no id twice in the one list")
        #expect(ids == ["header:pinned", "B", "header:project:/home/u/projects/acme", "A", "header:project:/home/u/projects/docs", "C"])
    }

    @Test func aRowIsPinnedExactlyWhenItSitsInPinned() {
        for item in layout(pins: ["B", "C"]) {
            if case let .row(s, pinned) = item { #expect(pinned == ["B", "C"].contains(s.id), "\(s.id)") }
        }
    }

    @Test func aRowKeepsItsIdWhenItMoves() {
        let before = layout(pins: []).map(\.id)
        let after = layout(pins: ["C"]).map(\.id)
        #expect(before.contains("C") && after.contains("C"))
        #expect(after.filter { $0 == "C" }.count == 1)
        #expect(!after.contains("header:project:/home/u/projects/docs"), "an emptied folder loses its heading")
    }

    @Test func noPinsNoPinnedHeading() {
        #expect(!layout(pins: []).contains(.pinnedHeader))
    }

    @Test func needsYouSortsByAttentionPriorityAndDeduplicatesFromProjects() {
        let all = sessions([
            sessionJSON(id: "PIN", name: "pinned", cwd: "/home/u/projects/pin", lastActive: "2026-10-16T11:00:00Z"),
            sessionJSON(id: "INP", name: "input-newer", cwd: "/home/u/projects/only-needs", lastActive: "2026-10-16T11:55:00Z", attention: "input"),
            sessionJSON(id: "Q1", name: "q-old", cwd: "/home/u/projects/acme", lastActive: "2026-10-16T11:10:00Z", attention: "question"),
            sessionJSON(id: "P1", name: "perm-old", busy: true, cwd: "/home/u/projects/acme", lastActive: "2026-10-16T11:20:00Z", attention: "permission"),
            sessionJSON(id: "P2", name: "perm-new", busy: true, cwd: "/home/u/projects/only-needs", lastActive: "2026-10-16T11:40:00Z", attention: "permission"),
            sessionJSON(id: "WORK", name: "working", busy: true, cwd: "/home/u/projects/acme", lastActive: "2026-10-16T11:50:00Z"),
        ])
        let split = Pins(["PIN"]).split(all)
        let triage = split.rest.filter { $0.state == .needsYou }
        let items = SessionList.items(
            pinned: split.pinned,
            needsYou: triage,
            projects: Grouping.projects(split.rest, home: "/home/u"),
            older: [],
            olderExpanded: false
        )
        let ids = items.map(\.id)
        #expect(Set(ids).count == ids.count, "no session duplicated")
        #expect(ids == [
            "header:pinned", "PIN",
            "header:needs-you", "P2", "P1", "Q1", "INP",
            "header:project:/home/u/projects/acme", "WORK",
        ])
        #expect(items.contains(.needsYouHeader(4)))
        #expect(!ids.contains("header:project:/home/u/projects/only-needs"), "emptied folder loses its heading")
    }

    @Test func pinnedNeedsYouIsNotDuplicated() {
        let all = sessions([
            sessionJSON(id: "A", name: "pinned-ask", busy: true, cwd: "/home/u/projects/acme", attention: "permission"),
            sessionJSON(id: "B", name: "normal", cwd: "/home/u/projects/acme"),
        ])
        let split = Pins(["A"]).split(all)
        // Even if the caller accidentally passes a pinned session in `needsYou`, it must not duplicate.
        let items = SessionList.items(
            pinned: split.pinned,
            needsYou: all.filter { $0.state == .needsYou },
            projects: Grouping.projects(split.rest, home: "/home/u"),
            older: [],
            olderExpanded: false
        )
        let ids = items.map(\.id)
        #expect(ids == ["header:pinned", "A", "header:project:/home/u/projects/acme", "B"])
        #expect(!ids.contains("header:needs-you"))
    }

    @Test func noNeedsYouNoHeading() {
        let items = SessionList.items(
            pinned: [],
            needsYou: [],
            projects: Grouping.projects(list, home: "/home/u"),
            older: [],
            olderExpanded: false
        )
        #expect(!items.map(\.id).contains("header:needs-you"))
    }
}
