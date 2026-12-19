import Foundation
import Testing
@testable import MossKit

@Suite struct StartupCheckTests {
    private let list = sessions([
        sessionJSON(id: "A", name: "job-a", status: "interrupted"),
        sessionJSON(id: "B", name: "job-b", status: "interrupted"),
        sessionJSON(id: "C", name: "job-c", status: "running"),
        sessionJSON(id: "D", name: "job-d", status: "closed"),
    ])

    @Test func firstLaunchSaysNothing() {
        #expect(StartupCheck.missed(list, lastRunning: nil).isEmpty)
        #expect(StartupCheck.reminder(list, lastRunning: nil) == .none)
    }

    @Test func runningThenInterruptedIsMissed() {
        #expect(StartupCheck.missed(list, lastRunning: ["A", "C"]).map(\.id) == ["A"])
    }

    @Test func alreadyInterruptedLastTimeIsNot() {
        // B was already interrupted when the app last looked: it was told then.
        #expect(StartupCheck.missed(list, lastRunning: ["C"]).isEmpty)
    }

    @Test func closedIsNot() {
        #expect(StartupCheck.missed(list, lastRunning: ["D"]).isEmpty)
    }

    @Test func oneStaysSingle() {
        #expect(StartupCheck.reminder(list, lastRunning: ["A"]) == .one("A"))
    }

    @Test func severalBecomeOneSummary() {
        #expect(StartupCheck.reminder(list, lastRunning: ["A", "B", "C"]) == .several(["A", "B"]))
    }

    @Test func runningIsWhatStillRuns() {
        #expect(StartupCheck.running(list) == ["C"])
    }

    @Test func runningIncludesNeedsYouSessions() {
        let withNeeds = list + sessions([
            sessionJSON(id: "N1", name: "perm", status: "running", busy: true, attention: "permission"),
            sessionJSON(id: "N2", name: "inp", status: "running", busy: false, attention: "input"),
        ])
        #expect(StartupCheck.running(withNeeds) == ["C", "N1", "N2"])
    }

    @Test func ignoresMossInternalWorkersAndBackgroundSessions() {
        let mossWorker = with(
            sessionJSON(id: "MW", name: "skills-upgrade-tmp", status: "interrupted"),
            ["tmux": ["socket": "/private/tmp/tmux-501/cc-moss-moss", "session_id": "$6", "session_name": "host_skills", "pane_id": "%6"]]
        )
        let bgWorker = with(
            sessionJSON(id: "BG", name: "bg-job", status: "interrupted"),
            ["background": true]
        )
        let runningWorker = with(
            sessionJSON(id: "MW2", name: "skills-live", status: "running"),
            ["tmux": ["socket": "/private/tmp/tmux-501/cc-moss-moss", "session_id": "$7", "session_name": "host_live", "pane_id": "%7"]]
        )
        let batch = sessions([mossWorker, bgWorker, runningWorker])
        #expect(batch[0].isMossInternalWorker)
        #expect(batch[0].suppressesUserInterruptedAlert)
        #expect(batch[1].suppressesUserInterruptedAlert)
        #expect(StartupCheck.running(batch).isEmpty)
        #expect(StartupCheck.missed(batch, lastRunning: ["MW", "BG"]).isEmpty)
        #expect(StartupCheck.reminder(batch, lastRunning: ["MW", "BG"]) == .none)
    }
}
