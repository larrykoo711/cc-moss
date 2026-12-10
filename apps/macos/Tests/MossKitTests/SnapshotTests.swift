import Foundation
import Testing
@testable import MossKit

@Suite struct SnapshotTests {
    @Test func decodesSample() throws {
        let snap = try Snapshot.decode(snapshotData([
            sessionJSON(id: "A", busy: true, note: "fix the login page", worktree: ["root": "/w", "repo": "/r"]),
        ]))
        #expect(snap.stateDir == "/home/u/.local/state/cc-moss")
        let s = try #require(snap.sessions.first)
        #expect(s.name == "job-a")
        #expect(s.busy)
        #expect(s.notes.note == "fix the login page")
        #expect(s.tmux?.sessionName == "host-a_job-a")
        #expect(s.worktree == Session.Worktree(root: "/w", repo: "/r"))
        #expect(s.lastActiveAt == parseTimestamp("2026-10-16T10:00:00Z"))
    }

    @Test func toleratesMissingOptionalFields() throws {
        // An older cc-moss (0.1.x) prints neither state_dir nor worktree.
        var s = sessionJSON()
        s.removeValue(forKey: "worktree")
        s.removeValue(forKey: "busy")
        s.removeValue(forKey: "last_prompt")
        let snap = try Snapshot.decode(snapshotData([s], stateDir: nil))
        #expect(snap.stateDir == nil)
        #expect(snap.sessions.first?.worktree == nil)
        #expect(snap.sessions.first?.busy == false)
    }

    @Test func decodesAttention() throws {
        let snap = try Snapshot.decode(snapshotData([
            sessionJSON(id: "A", attention: "permission"),
            sessionJSON(id: "B"),
        ]))
        #expect(snap.sessions[0].attention == "permission")
        #expect(snap.sessions[0].needsYou)
        #expect(snap.sessions[1].attention == nil)
        #expect(!snap.sessions[1].needsYou)
    }

    @Test func attentionMissingFromOlderCLI() throws {
        var s = sessionJSON()
        s.removeValue(forKey: "attention")
        let snap = try Snapshot.decode(snapshotData([s]))
        #expect(snap.sessions.first?.attention == nil)
    }

    @Test func rejectsNewerSchema() {
        #expect(throws: SnapshotError.newerSchema(2)) {
            try Snapshot.decode(snapshotData([["whatever": 1]], schema: 2))
        }
    }

    @Test func rejectsGarbage() {
        #expect(throws: SnapshotError.self) {
            try Snapshot.decode(Data("not json".utf8))
        }
    }

    @Test func decodesActiveTasksAndToleratesMissingOrMalformed() throws {
        let snap = try Snapshot.decode(snapshotData([
            with(sessionJSON(id: "A"), ["active_tasks": ["background": 1, "subagent": 2, "cron": 3]]),
            sessionJSON(id: "B"),
            with(sessionJSON(id: "C"), ["active_tasks": "unexpected"]),
        ]))
        #expect(snap.sessions.count == 3)
        #expect(snap.sessions[0].activeTasks == ActiveTasks(background: 1, subagent: 2, cron: 3))
        #expect(snap.sessions[1].activeTasks == nil)
        #expect(snap.sessions[2].activeTasks == nil)
    }

    @Test func decodesBackendAndActivityAndToleratesMissingOrMalformed() throws {
        let snap = try Snapshot.decode(snapshotData([
            with(sessionJSON(id: "R", tmux: false), [
                "backend": "rex",
                "activity": ["state": "blocked", "reason": "permission", "source": "osc7501", "detail": "Approve"],
            ]),
            with(sessionJSON(id: "T"), [
                "backend": "tmux",
                "activity": ["state": "working", "source": "hook"],
            ]),
            sessionJSON(id: "L"),
            with(sessionJSON(id: "M"), [
                "backend": 123,
                "activity": "malformed",
            ]),
        ]))
        #expect(snap.sessions.count == 4)

        let rex = snap.sessions[0]
        #expect(rex.backend == "rex")
        #expect(rex.isRex)
        #expect(!rex.inTmux)
        #expect(rex.inHostBackend)
        #expect(rex.canOpen)
        #expect(rex.activity == Session.Activity(state: "blocked", source: "osc7501", reason: "permission", detail: "Approve"))

        let tmux = snap.sessions[1]
        #expect(tmux.backend == "tmux")
        #expect(!tmux.isRex)
        #expect(tmux.inTmux)
        #expect(tmux.inHostBackend)
        #expect(tmux.activity == Session.Activity(state: "working", source: "hook"))

        let legacy = snap.sessions[2]
        #expect(legacy.backend == nil)
        #expect(!legacy.isRex)
        #expect(legacy.activity == nil)

        let malformed = snap.sessions[3]
        #expect(malformed.backend == nil)
        #expect(!malformed.isRex)
        #expect(malformed.activity == nil)
    }
}
