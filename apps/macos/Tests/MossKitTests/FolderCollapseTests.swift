import Foundation
import Testing
@testable import MossKit

@Suite struct FolderCollapseTests {
    @Test func idleFoldersCollapseByDefaultAndActiveFoldersExpand() {
        let all = sessions([
            sessionJSON(id: "ACT", name: "busy-one", busy: true, cwd: "/home/u/active-repo", lastActive: "2026-12-11T10:00:00Z"),
            sessionJSON(id: "IDL1", name: "idle-1", busy: false, cwd: "/home/u/idle-repo", lastActive: "2026-12-11T09:00:00Z"),
            sessionJSON(id: "IDL2", name: "idle-2", status: "interrupted", cwd: "/home/u/idle-repo", lastActive: "2026-12-11T08:00:00Z"),
        ])
        let projects = Grouping.projects(all, home: "/home/u")
        let items = SessionList.items(
            pinned: [],
            projects: projects,
            older: [],
            olderExpanded: false,
            folderCollapse: FolderCollapse()
        )
        let ids = items.map(\.id)
        #expect(ids == [
            "header:project:/home/u/active-repo", "ACT",
            "header:project:/home/u/idle-repo",
        ])

        guard case let .projectHeader(idleProject, expanded, summary) = items.last else {
            Issue.record("expected collapsed projectHeader at end")
            return
        }
        #expect(idleProject.path == "/home/u/idle-repo")
        #expect(!expanded)
        #expect(summary == FolderSummary(total: 2, working: 0, needsYou: 0, waiting: 1, interrupted: 1))
    }

    @Test func manualToggleOverridesDefaultAndPersistsToUserDefaults() {
        let defaults = scratchDefaults("FolderCollapseTests")

        var collapse = FolderCollapse.load(defaults)
        let idleSummary = FolderSummary(total: 3, waiting: 3)
        let activeSummary = FolderSummary(total: 2, working: 1, waiting: 1)

        #expect(!collapse.isExpanded(path: "/work/idle", summary: idleSummary))
        #expect(collapse.isExpanded(path: "/work/active", summary: activeSummary))

        // User manually expands idle folder and collapses active folder.
        collapse.toggle(path: "/work/idle", currentlyExpanded: false)
        collapse.toggle(path: "/work/active", currentlyExpanded: true)
        collapse.save(defaults)

        let reloaded = FolderCollapse.load(defaults)
        #expect(reloaded.isExpanded(path: "/work/idle", summary: idleSummary))
        #expect(!reloaded.isExpanded(path: "/work/active", summary: activeSummary))
        // State filter defaults to expanded when no filter-scoped override exists (isolated from All tab).
        #expect(reloaded.isExpanded(path: "/work/active", summary: activeSummary, filterScope: SessionState.working.rawValue))
    }

    @Test func filteredTabManualToggleWorksPersistsAndIsolatesFromAllTab() {
        let defaults = scratchDefaults("FolderCollapseFilteredTests")
        var collapse = FolderCollapse.load(defaults)
        let summary = FolderSummary(total: 2, waiting: 2)
        let waitingScope = SessionState.waiting.rawValue
        let workingScope = SessionState.working.rawValue

        // Filtered tab defaults to expanded even when All tab defaults to collapsed.
        #expect(!collapse.isExpanded(path: "/work/repo", summary: summary, filterScope: nil))
        #expect(collapse.isExpanded(path: "/work/repo", summary: summary, filterScope: waitingScope))

        // User clicks header in Waiting tab to collapse it: manual click wins!
        collapse.toggle(path: "/work/repo", currentlyExpanded: true, filterScope: waitingScope)
        #expect(!collapse.isExpanded(path: "/work/repo", summary: summary, filterScope: waitingScope))
        // Other filter tabs and All tab are unaffected.
        #expect(collapse.isExpanded(path: "/work/repo", summary: summary, filterScope: workingScope))
        #expect(!collapse.isExpanded(path: "/work/repo", summary: summary, filterScope: nil))
        #expect(collapse.overrides["/work/repo"] == nil)
        #expect(collapse.overrides["filter:waiting:/work/repo"] == false)

        // Persists cleanly across save/load.
        collapse.save(defaults)
        var reloaded = FolderCollapse.load(defaults)
        #expect(!reloaded.isExpanded(path: "/work/repo", summary: summary, filterScope: waitingScope))

        // SessionList respects the collapsed override inside the filtered tab.
        let list = sessions([
            sessionJSON(id: "W1", name: "idle-1", busy: false, cwd: "/work/repo", lastActive: "2026-12-11T09:00:00Z"),
            sessionJSON(id: "W2", name: "idle-2", busy: false, cwd: "/work/repo", lastActive: "2026-12-11T08:00:00Z"),
        ])
        let projects = Grouping.projects(list, home: "/home/u")
        let collapsedItems = SessionList.items(
            pinned: [],
            projects: projects,
            older: [],
            olderExpanded: false,
            folderCollapse: reloaded,
            filterScope: waitingScope
        )
        #expect(collapsedItems.map(\.id) == ["header:project:/work/repo"])

        // Clicking again re-expands it in Waiting tab.
        reloaded.toggle(path: "/work/repo", currentlyExpanded: false, filterScope: waitingScope)
        let expandedItems = SessionList.items(
            pinned: [],
            projects: projects,
            older: [],
            olderExpanded: false,
            folderCollapse: reloaded,
            filterScope: waitingScope
        )
        #expect(expandedItems.map(\.id) == ["header:project:/work/repo", "W1", "W2"])
    }

    @Test func mossReplyWatchSurfacesHostModeFirstFetchReplyAndConfirmTitle() {
        var watch = MossReplyWatch()
        watch.primeIfUnprimed()
        let sentId = "m-user-1"
        watch.sent(sentId)

        let oldReply = MossMessage(id: "m-old", from: .moss, text: "older history", replyTo: "m-other")
        let confirmReply = MossMessage(
            id: "m-new",
            from: .moss,
            text: "要删掉归档里的 old-session 吗？",
            replyTo: sentId,
            buttons: ["删除 old-session · work", "先留着"]
        )
        let arrived = watch.arrived([oldReply, confirmReply])
        #expect(arrived.map(\.id) == ["m-new"])

        let noteZh = MossReplyRouter.note(for: confirmReply, lang: .zh)
        #expect(noteZh.title == "Moss 等你确认")
        let noteEn = MossReplyRouter.note(for: confirmReply, lang: .en)
        #expect(noteEn.title == "Moss needs your OK")

        let plainReply = MossMessage(id: "m-done", from: .moss, text: "已删除。", replyTo: sentId)
        #expect(MossReplyRouter.note(for: plainReply, lang: .zh).title == "Moss 回你了")
    }
}
