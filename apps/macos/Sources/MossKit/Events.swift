import Foundation

/// One entry of `cc-moss events --json` (schema 1). The app uses the kind,
/// the name, when it happened and, for `needs_you`, why.
public struct SessionEvent: Decodable, Equatable, Sendable {
    public var seq: Int
    public var slotId: String
    public var name: String?
    public var kind: String
    /// When the hook recorded it; nil if the CLI left it out or it did not parse.
    public var at: Date?
    /// `needs_you`'s `detail.reason`: `permission`, `question`, `input`.
    public var reason: String?
    /// `provider-changed`: what Claude Code's settings switched to. Nil for
    /// every other kind.
    public var provider: ProviderChange?

    public init(seq: Int, slotId: String, name: String? = nil, kind: String, at: Date? = nil, reason: String? = nil,
                provider: ProviderChange? = nil) {
        self.seq = seq
        self.slotId = slotId
        self.name = name
        self.kind = kind
        self.at = at
        self.reason = reason
        self.provider = provider
    }

    enum CodingKeys: String, CodingKey { case seq, slotId, name, kind, at, detail }
    private struct Detail: Decodable {
        var reason: String?
        var host: String?
        var live: Bool?
        var restartNeeded: [String]?
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        seq = try c.decode(Int.self, forKey: .seq)
        // Global events (`provider-changed`, `archived`) carry "" here.
        slotId = (try? c.decodeIfPresent(String.self, forKey: .slotId)) ?? ""
        name = try c.decodeIfPresent(String.self, forKey: .name)
        kind = try c.decode(String.self, forKey: .kind)
        // Both are extras: a shape we don't expect must not cost the event.
        let rawAt = (try? c.decodeIfPresent(String.self, forKey: .at)) ?? nil
        at = rawAt.flatMap(parseTimestamp)
        let detail = (try? c.decodeIfPresent(Detail.self, forKey: .detail)) ?? nil
        reason = detail?.reason
        provider = kind == ProviderChange.kind
            ? ProviderChange(host: detail?.host, live: detail?.live ?? true, restartNeeded: detail?.restartNeeded ?? [])
            : nil
    }

    /// Decodes one compact NDJSON line from `cc-moss events --follow --json`.
    /// Rejects schema versions newer than 1 and isolates empty or malformed lines.
    public static func decodeFollowLine(_ data: Data) throws -> SessionEvent {
        struct Head: Decodable { var schema: Int }
        let trimmed = data.drop(while: { $0 == 0x20 || $0 == 0x09 || $0 == 0x0A || $0 == 0x0D })
        guard !trimmed.isEmpty else {
            throw SnapshotError.invalid("empty follow line")
        }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let head: Head
        do {
            head = try decoder.decode(Head.self, from: Data(trimmed))
        } catch {
            throw SnapshotError.invalid("\(error)")
        }
        if head.schema > 1 { throw SnapshotError.newerSchema(head.schema) }
        do {
            return try decoder.decode(SessionEvent.self, from: Data(trimmed))
        } catch {
            throw SnapshotError.invalid("\(error)")
        }
    }
}

/// Where the app is in the event stream. The first page only places the
/// cursor (no replay of old news on launch); later pages yield what is new.
public struct EventCursor: Equatable, Sendable {
    public private(set) var lastSeq: Int?

    public init(lastSeq: Int? = nil) {
        self.lastSeq = lastSeq
    }

    /// What to pass as `--since`: nil until the cursor is placed.
    public var since: Int? { lastSeq }

    /// Take a page fetched with `since`; returns the events to act on.
    public mutating func advance(_ page: EventPage) -> [SessionEvent] {
        guard let last = lastSeq else {
            lastSeq = page.lastSeq
            return []
        }
        let fresh = page.events.filter { $0.seq > last }.sorted { $0.seq < $1.seq }
        // A fresh registry starts counting again: follow it rather than wait forever.
        lastSeq = max(page.lastSeq, fresh.last?.seq ?? page.lastSeq)
        return fresh
    }

    /// Take one streamed event from `events --follow --json`: strictly monotonic by `seq`
    /// (`event.seq > lastSeq`) so duplicates and older replayed events are ignored, while
    /// advancing `lastSeq` so reconnects resume cleanly with `--since`. Call `reset()`
    /// explicitly if switching to a freshly rebuilt registry whose sequence restarts.
    public mutating func advance(_ event: SessionEvent) -> Bool {
        if let last = lastSeq, event.seq <= last {
            return false
        }
        lastSeq = event.seq
        return true
    }

    /// Take an ordered batch of streamed events from one `read` chunk, preserving
    /// arrival order and returning only strictly newer events.
    public mutating func advance(batch events: [SessionEvent]) -> [SessionEvent] {
        var fresh: [SessionEvent] = []
        fresh.reserveCapacity(events.count)
        for event in events where advance(event) {
            fresh.append(event)
        }
        return fresh
    }

    /// Resets the cursor (e.g. when pointing to a different CLI or fresh state).
    public mutating func reset() {
        lastSeq = nil
    }
}

/// Incremental NDJSON frame parser for `cc-moss events --follow --json`.
/// Preserves exact arrival order across arbitrary `read` chunk boundaries,
/// caps individual lines at `maxLineBytes`, and isolates malformed lines.
public struct EventFollowParser: Sendable {
    public static let defaultMaxLineBytes = 256 * 1024

    private let maxLineBytes: Int
    private var pending = Data()
    private var droppingOversized = false

    public init(maxLineBytes: Int = defaultMaxLineBytes) {
        self.maxLineBytes = maxLineBytes
    }

    /// Appends one raw `read` chunk and returns all valid events decoded from
    /// completed lines in strict arrival order.
    public mutating func append(_ chunk: Data) -> [SessionEvent] {
        var decoded: [SessionEvent] = []
        var cursorIdx = chunk.startIndex
        while cursorIdx < chunk.endIndex {
            if let nl = chunk[cursorIdx...].firstIndex(of: 0x0A) {
                let piece = chunk[cursorIdx..<nl]
                if !droppingOversized {
                    if pending.count + piece.count <= maxLineBytes {
                        pending.append(piece)
                        if let event = Self.decodeLine(pending) {
                            decoded.append(event)
                        }
                        pending.removeAll(keepingCapacity: true)
                    } else {
                        pending.removeAll(keepingCapacity: false)
                    }
                } else {
                    droppingOversized = false
                    pending.removeAll(keepingCapacity: false)
                }
                cursorIdx = chunk.index(after: nl)
            } else {
                let tail = chunk[cursorIdx...]
                if !droppingOversized {
                    if pending.count + tail.count > maxLineBytes {
                        pending.removeAll(keepingCapacity: false)
                        droppingOversized = true
                    } else {
                        pending.append(tail)
                    }
                }
                break
            }
        }
        return decoded
    }

    /// Flushes any remaining unterminated line at EOF.
    public mutating func finish() -> [SessionEvent] {
        defer {
            pending.removeAll(keepingCapacity: false)
            droppingOversized = false
        }
        guard !droppingOversized, !pending.isEmpty else { return [] }
        if let event = Self.decodeLine(pending) {
            return [event]
        }
        return []
    }

    private static func decodeLine(_ lineData: Data) -> SessionEvent? {
        let trimmed = lineData.drop(while: { $0 == 0x20 || $0 == 0x09 || $0 == 0x0D || $0 == 0x0A })
        guard !trimmed.isEmpty else { return nil }
        return try? SessionEvent.decodeFollowLine(Data(trimmed))
    }
}

/// Exponential reconnect backoff for `cc-moss events --follow --json` (`1s -> 30s` cap).
public struct EventFollowBackoff: Equatable, Sendable {
    public static let base: TimeInterval = 1.0
    public static let maxDelay: TimeInterval = 30.0
    public static let healthyReset: TimeInterval = 10.0

    public private(set) var attempt: Int = 0

    public init() {}

    public mutating func nextDelay() -> TimeInterval {
        let delay = min(Self.base * pow(2.0, Double(min(attempt, 10))), Self.maxDelay)
        attempt += 1
        return delay
    }

    public mutating func reset() {
        attempt = 0
    }

    public mutating func recordExit(receivedEvent: Bool, uptime: TimeInterval) {
        if receivedEvent || uptime >= Self.healthyReset {
            attempt = 0
        }
    }
}

/// Pure lifecycle and legacy-fallback policy for `EventFeed`.
public enum EventFeedPolicy {
    /// Streams while awake whenever either the panel is visible or background alerts/pet are active.
    public static func shouldStream(
        panelShown: Bool,
        backgroundAlertsActive: Bool,
        sleeping: Bool
    ) -> Bool {
        guard !sleeping else { return false }
        return panelShown || backgroundAlertsActive
    }

    /// Builds `cc-moss events --follow --json [--since SEQ]` arguments.
    public static func followArguments(since: Int?) -> [String] {
        var args = ["events", "--follow", "--json"]
        if let since {
            args += ["--since", "\(since)"]
        }
        return args
    }

    /// Detects an older CLI that does not recognize `--follow` so `EventFeed` can fall back cleanly.
    public static func isLegacyUnsupported(
        status: Int32,
        stderr: String,
        receivedAnyEvent: Bool
    ) -> Bool {
        guard !receivedAnyEvent else { return false }
        let lower = stderr.lowercased()
        guard lower.contains("--follow") else { return false }
        if lower.contains("unexpected argument")
            || lower.contains("unknown")
            || lower.contains("unrecognized")
            || lower.contains("wasn't expected")
        {
            return true
        }
        return status == 2
    }
}

/// A page of events and where to continue from.
public struct EventPage: Equatable, Sendable {
    public var events: [SessionEvent]
    public var lastSeq: Int

    public static func decode(_ data: Data) throws -> EventPage {
        struct Head: Decodable { var schema: Int }
        struct Wire: Decodable {
            var events: [SessionEvent]?
            var lastSeq: Int
        }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let head: Head
        do {
            head = try decoder.decode(Head.self, from: data)
        } catch {
            throw SnapshotError.invalid("\(error)")
        }
        if head.schema > 1 { throw SnapshotError.newerSchema(head.schema) }
        do {
            let wire = try decoder.decode(Wire.self, from: data)
            return EventPage(events: wire.events ?? [], lastSeq: wire.lastSeq)
        } catch {
            throw SnapshotError.invalid("\(error)")
        }
    }
}

extension MossClient {
    /// Events after `since`. With nil, only the latest one: enough to learn
    /// where the stream is without replaying old news.
    public func events(since: Int?) async throws -> EventPage {
        let args = since.map { ["events", "--json", "--since", "\($0)"] } ?? ["events", "--json", "--limit", "1"]
        let out = try await plain(args)
        return try EventPage.decode(Data(out.utf8))
    }
}
