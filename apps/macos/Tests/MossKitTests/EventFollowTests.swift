import Foundation
import Testing
@testable import MossKit

@Suite struct EventFollowTests {
    @Test func decodesValidNDJSONFollowLineIncludingNullNameAndProviderChange() throws {
        // Matches `crates/cc-moss/src/cmd/events.rs:224-234` exact NDJSON contract.
        let needsYouLine = """
        {"schema":1,"seq":42,"slot_id":"01JXYZ","name":"job-a","kind":"needs_you","detail":{"reason":"permission"},"at":"2026-12-09T12:00:00Z"}
        """
        let e1 = try SessionEvent.decodeFollowLine(Data(needsYouLine.utf8))
        #expect(e1.seq == 42)
        #expect(e1.slotId == "01JXYZ")
        #expect(e1.name == "job-a")
        #expect(e1.kind == "needs_you")
        #expect(e1.reason == "permission")
        #expect(e1.at != nil)
        #expect(e1.provider == nil)

        let nullNameLine = """
        {"schema":1,"seq":43,"slot_id":"01JXYZ","name":null,"kind":"finished","detail":{},"at":"2026-12-09T12:00:01.250Z"}
        """
        let e2 = try SessionEvent.decodeFollowLine(Data(nullNameLine.utf8))
        #expect(e2.seq == 43)
        #expect(e2.name == nil)
        #expect(e2.kind == "finished")
        #expect(e2.at != nil)

        let providerLine = """
        {"schema":1,"seq":44,"slot_id":"","name":null,"kind":"provider-changed","detail":{"host":"api.example.test","live":false,"restart_needed":["job-a"]},"at":"2026-12-09T12:00:02Z"}
        """
        let e3 = try SessionEvent.decodeFollowLine(Data(providerLine.utf8))
        #expect(e3.seq == 44)
        #expect(e3.slotId == "")
        #expect(e3.provider == ProviderChange(host: "api.example.test", live: false, restartNeeded: ["job-a"]))
    }

    @Test func rejectsNewerSchemaAndFallsBackOnLegacyCLI() {
        let newerSchema = """
        {"schema":2,"seq":50,"slot_id":"01J","name":"a","kind":"finished","detail":{},"at":"2026-12-09T12:00:00Z"}
        """
        #expect(throws: SnapshotError.newerSchema(2)) {
            _ = try SessionEvent.decodeFollowLine(Data(newerSchema.utf8))
        }

        // Empty or malformed lines throw SnapshotError.invalid so the stream isolates them.
        #expect {
            _ = try SessionEvent.decodeFollowLine(Data("   \n".utf8))
        } throws: { error in
            if case SnapshotError.invalid = error { return true }
            return false
        }
        #expect {
            _ = try SessionEvent.decodeFollowLine(Data("{not-json".utf8))
        } throws: { error in
            if case SnapshotError.invalid = error { return true }
            return false
        }

        // Legacy CLI without `--follow` exits with clap code 2 + unexpected argument stderr.
        #expect(
            EventFeedPolicy.isLegacyUnsupported(
                status: 2,
                stderr: "error: unexpected argument '--follow' found\n\nUsage: cc-moss events [OPTIONS]",
                receivedAnyEvent: false
            ) == true
        )
        // Normal error or exit after already receiving events must not downgrade permanently.
        #expect(
            EventFeedPolicy.isLegacyUnsupported(
                status: 1,
                stderr: "database is locked",
                receivedAnyEvent: false
            ) == false
        )
        #expect(
            EventFeedPolicy.isLegacyUnsupported(
                status: 2,
                stderr: "error: unexpected argument '--follow' found",
                receivedAnyEvent: true
            ) == false
        )
    }

    @Test func cursorDeduplicatesAndResumesWithoutReplay() {
        var cursor = EventCursor()
        #expect(cursor.since == nil)
        #expect(EventFeedPolicy.followArguments(since: cursor.since) == ["events", "--follow", "--json"])

        let e10 = SessionEvent(seq: 10, slotId: "s1", name: "a", kind: "finished")
        let e11 = SessionEvent(seq: 11, slotId: "s1", name: "a", kind: "needs_you", reason: "question")
        let e9 = SessionEvent(seq: 9, slotId: "s1", name: "a", kind: "finished")

        #expect(cursor.advance(e10) == true)
        #expect(cursor.since == 10)
        // Exact duplicate and older sequence must be ignored.
        #expect(cursor.advance(e10) == false)
        #expect(cursor.advance(e9) == false)
        #expect(cursor.since == 10)
        // Advancing cursor yields `--since 11` for reconnects without replay.
        #expect(cursor.advance(e11) == true)
        #expect(cursor.since == 11)
        #expect(EventFeedPolicy.followArguments(since: cursor.since) == ["events", "--follow", "--json", "--since", "11"])
    }

    @Test func exponentialBackoffCapsAt30sAndResumesFromCursor() {
        var backoff = EventFollowBackoff()
        let delays = (0..<7).map { _ in backoff.nextDelay() }
        #expect(delays == [1, 2, 4, 8, 16, 30, 30])

        backoff.reset()
        #expect(backoff.nextDelay() == 1)

        // Short unhealthy exits climb; healthy uptime or received event resets.
        backoff.recordExit(receivedEvent: false, uptime: 2.0)
        #expect(backoff.nextDelay() == 2)
        backoff.recordExit(receivedEvent: false, uptime: EventFollowBackoff.healthyReset)
        #expect(backoff.nextDelay() == 1)
        backoff.recordExit(receivedEvent: true, uptime: 0.5)
        #expect(backoff.nextDelay() == 1)
    }

    @Test func eventFeedPolicyPausesOnSleepOrIdleHiddenAndResumesOnPanelShow() {
        // Active streaming while panel is shown.
        #expect(EventFeedPolicy.shouldStream(panelShown: true, backgroundAlertsActive: false, sleeping: false) == true)
        // Panel hidden, background alerts active (notifications or desktop pet) -> keep streaming.
        #expect(EventFeedPolicy.shouldStream(panelShown: false, backgroundAlertsActive: true, sleeping: false) == true)
        // Panel hidden and no background alerts -> pause.
        #expect(EventFeedPolicy.shouldStream(panelShown: false, backgroundAlertsActive: false, sleeping: false) == false)
        // Panel reopens -> resume.
        #expect(EventFeedPolicy.shouldStream(panelShown: true, backgroundAlertsActive: false, sleeping: false) == true)
        // Machine sleeps -> always pause, even if panel or alerts were active.
        #expect(EventFeedPolicy.shouldStream(panelShown: true, backgroundAlertsActive: true, sleeping: true) == false)
        #expect(EventFeedPolicy.shouldStream(panelShown: false, backgroundAlertsActive: true, sleeping: true) == false)
        // Machine wakes with alerts on -> resume.
        #expect(EventFeedPolicy.shouldStream(panelShown: false, backgroundAlertsActive: true, sleeping: false) == true)
    }

    @Test func burstEventsInSingleChunkAndSplitBoundariesDeliverInStrictFifoOrderWithoutLoss() async {
        // Build 50 strictly ordered events:
        // - seq 1...25 arrive together inside one single read chunk (with an interleaved bad line)
        // - seq 26...49 arrive across arbitrary tiny byte chunks
        // - seq 50 arrives at EOF without a trailing newline and flushes via `finish()`
        func line(_ seq: Int) -> String {
            #"{"schema":1,"seq":\#(seq),"slot_id":"s1","name":"job-\#(seq)","kind":"needs_you","detail":{"reason":"question"},"at":"2026-12-09T12:00:00Z"}"#
        }

        let burstChunk = Data((
            (1...12).map(line)
                + ["{malformed-line", "   "]
                + (13...25).map(line)
        ).joined(separator: "\n").appending("\n").utf8)

        let splitPayload = Data((26...49).map(line).joined(separator: "\n").appending("\n").utf8)
        let trailingUnterminated = Data(line(50).utf8)

        final class Collector: @unchecked Sendable {
            var cursor = EventCursor()
            var receivedSeqs: [Int] = []
            var exitedAfterCount: Int?
        }

        let collector = Collector()
        let receivedAll = await withCheckedContinuation { (continuation: CheckedContinuation<Bool, Never>) in
            Thread.detachNewThread {
                var parser = EventFollowParser()

                let batch1 = parser.append(burstChunk)
                if !batch1.isEmpty {
                    DispatchQueue.main.async {
                        let fresh = collector.cursor.advance(batch: batch1)
                        collector.receivedSeqs.append(contentsOf: fresh.map(\.seq))
                    }
                }

                // Feed splitPayload in small irregular slices to test partial-line buffering.
                var idx = splitPayload.startIndex
                while idx < splitPayload.endIndex {
                    let next = splitPayload.index(idx, offsetBy: 37, limitedBy: splitPayload.endIndex) ?? splitPayload.endIndex
                    let batch = parser.append(Data(splitPayload[idx..<next]))
                    if !batch.isEmpty {
                        DispatchQueue.main.async {
                            let fresh = collector.cursor.advance(batch: batch)
                            collector.receivedSeqs.append(contentsOf: fresh.map(\.seq))
                        }
                    }
                    idx = next
                }

                let preTail = parser.append(trailingUnterminated)
                if !preTail.isEmpty {
                    DispatchQueue.main.async {
                        let fresh = collector.cursor.advance(batch: preTail)
                        collector.receivedSeqs.append(contentsOf: fresh.map(\.seq))
                    }
                }

                let trailing = parser.finish()
                if !trailing.isEmpty {
                    DispatchQueue.main.async {
                        let fresh = collector.cursor.advance(batch: trailing)
                        collector.receivedSeqs.append(contentsOf: fresh.map(\.seq))
                    }
                }

                // Exit handler enqueued on the same FIFO main queue must run strictly after trailing events.
                DispatchQueue.main.async {
                    collector.exitedAfterCount = collector.receivedSeqs.count
                    continuation.resume(returning: true)
                }
            }
        }

        #expect(receivedAll == true)
        #expect(collector.receivedSeqs == Array(1...50))
        #expect(collector.exitedAfterCount == 50)
        #expect(collector.cursor.since == 50)
    }
}
