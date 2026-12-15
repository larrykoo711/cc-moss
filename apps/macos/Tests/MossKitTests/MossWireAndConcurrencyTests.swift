import Foundation
import Testing
@testable import MossKit

@Suite struct MossWireAndConcurrencyTests {
    private struct SamplePayload: Decodable, Equatable {
        let slotId: String
        let pct: Int
    }

    @Test func mossWireDecodesCamelAndSnakeCase() throws {
        let snake = #"{"slot_id":"slot-42","pct":67}"#
        let decoded = try MossWire.decode(SamplePayload.self, fromUtf8: snake, snakeCase: true)
        #expect(decoded == SamplePayload(slotId: "slot-42", pct: 67))

        let camel = #"{"slotId":"slot-9","pct":12}"#
        let decodedCamel = MossWire.decodeIfPresent(SamplePayload.self, fromUtf8: camel)
        #expect(decodedCamel == SamplePayload(slotId: "slot-9", pct: 12))

        let invalid = MossWire.decodeIfPresent(SamplePayload.self, fromUtf8: "not-json")
        #expect(invalid == nil)
    }

    @Test func onceBroadcastsFirstValueToAllWaiters() async {
        let once = Once<Int>()
        #expect(!once.isSet)

        async let first = once.value()
        async let second = once.value()

        once.fire(7)
        once.fire(99)

        #expect(once.isSet)
        let results = await (first, second)
        #expect(results.0 == 7)
        #expect(results.1 == 7)
        #expect(await once.value() == 7)
    }

    @Test func onceContinuationResumesExactlyOnce() async {
        let winner: String = await withCheckedContinuation { continuation in
            let once = OnceContinuation(continuation)
            let firstWon = once.resume("first")
            let secondWon = once.resume("second")
            #expect(firstWon)
            #expect(!secondWon)
        }
        #expect(winner == "first")
    }

    @Test func lockedBoxSerializesReadsAndWrites() {
        let box = LockedBox(10)
        #expect(box.get() == 10)
        box.set(25)
        let doubled = box.withLock { value -> Int in
            value *= 2
            return value
        }
        #expect(doubled == 50)
        #expect(box.get() == 50)
    }
}
