import Testing
@testable import MossKit

/// What in the state folder is worth a refresh (user 2026-10-19: the
/// session list refreshed about once a second).
@Suite struct StateChangeTests {
    private let dir = "/Users/alex/.local/state/cc-moss"

    @Test func theRegistryAndQuestionsMatter() {
        #expect(StateChange.matters("\(dir)/registry.changed", in: dir))
        #expect(StateChange.matters("\(dir)/asks/9c8d0e1f.json", in: dir))
        #expect(StateChange.matters("\(dir)/moss/chat.jsonl", in: dir))
    }

    @Test func sqliteSideFilesLogsAndOurOwnHeartbeatDoNot() {
        // Opening the registry, even to read, makes and removes these.
        #expect(!StateChange.matters("\(dir)/registry.db", in: dir))
        #expect(!StateChange.matters("\(dir)/registry.db-wal", in: dir))
        #expect(!StateChange.matters("\(dir)/registry.db-shm", in: dir))
        #expect(!StateChange.matters("\(dir)/registry.db-journal", in: dir))
        #expect(!StateChange.matters("\(dir)/hook.log", in: dir))
        #expect(!StateChange.matters("\(dir)/asks/takers/desktop.alive", in: dir))
        #expect(!StateChange.matters("\(dir)/name-scan.json", in: dir))
        #expect(!StateChange.matters("\(dir)/adopt.stamp", in: dir))
        #expect(!StateChange.matters("\(dir)/daemon/daemon.log", in: dir))
        #expect(!StateChange.matters("\(dir)/moss/SESSIONS.md", in: dir))
        #expect(!StateChange.matters("/elsewhere/registry.changed", in: dir))
    }

    @Test func anOlderCcMossIsFollowedThroughTheDatabase() {
        #expect(StateChange.matters("\(dir)/registry.db", in: dir, announced: false))
        #expect(!StateChange.matters("\(dir)/registry.db-wal", in: dir, announced: false))
    }

    @Test func slowerWhileThePanelIsClosed() {
        #expect(StateChange.gap(panelShown: true) == 1.5)
        #expect(StateChange.gap(panelShown: false) == 5)
    }

    @Test func pollingLooksAtWhatAWatcherWouldHear() {
        let files = StateChange.polledFiles(in: dir)
        // Every file but the questions folder is one `matters` counts.
        for file in files where !file.hasSuffix("/asks") {
            #expect(StateChange.matters(file, in: dir, announced: !file.hasSuffix("registry.db")))
        }
        #expect(files.contains("\(dir)/asks"))
        #expect(StateChange.polledFiles(in: dir + "/") == files)
    }

    @Test func splitsRegistryAsksAndMossChatIntoSeparateScopes() {
        #expect(StateChange.scope("\(dir)/registry.changed", in: dir) == .registry)
        #expect(StateChange.scope("\(dir)/asks/9c8d0e1f.json", in: dir) == .asks)
        #expect(StateChange.scope("\(dir)/moss/chat.jsonl", in: dir) == .mossChat)
        #expect(StateChange.scope("\(dir)/registry.db", in: dir, announced: true).isEmpty)
        #expect(StateChange.scope("\(dir)/registry.db", in: dir, announced: false) == .registry)

        // Slack writing moss/chat.jsonl never drags in registry or asks.
        let slackBatch = StateChange.scopes(
            for: ["\(dir)/moss/chat.jsonl", "\(dir)/daemon/daemon.log"],
            rescan: false,
            in: dir
        )
        #expect(slackBatch == .mossChat)
        #expect(!slackBatch.contains(.registry))
        #expect(!slackBatch.contains(.asks))

        // Dropped FSEvents trigger a full rescan across all scopes.
        #expect(StateChange.scopes(for: [], rescan: true, in: dir) == .all)

        // Polled folder entries map cleanly onto their respective channels.
        #expect(StateChange.polledScope(for: "\(dir)/asks", in: dir) == .asks)
        #expect(StateChange.polledScope(for: "\(dir)/moss/chat.jsonl", in: dir) == .mossChat)
        #expect(StateChange.polledScope(for: "\(dir)/registry.changed", in: dir) == .registry)
        #expect(StateChange.polledScope(for: "\(dir)/registry.db", in: dir, announced: true).isEmpty)
    }
}
