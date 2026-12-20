import Foundation

/// Which changes in cc-moss's state folder are worth refreshing for, and
/// how soon. Everything else there changes all the time: SQLite makes and
/// removes `registry.db-wal` / `-shm` whenever anyone opens the registry
/// (a refresh too, which would wake the next one), the app's own heartbeat
/// for answering questions, logs, and the daemon's bookkeeping.
public enum StateChange {
    /// Independent change channels under cc-moss's state directory so a Moss
    /// chat write (`moss/chat.jsonl`, e.g. from Slack) does not trigger a full
    /// `cc-moss ls` + `ask list` refresh when sessions and asks did not change.
    public struct Scope: OptionSet, Sendable, Equatable {
        public let rawValue: Int
        public init(rawValue: Int) { self.rawValue = rawValue }

        /// Sessions registry changed (`registry.changed` or legacy `registry.db`).
        public static let registry = Scope(rawValue: 1 << 0)
        /// Interactive questions changed (`asks/*.json`).
        public static let asks = Scope(rawValue: 1 << 1)
        /// Moss conversation log changed (`moss/chat.jsonl`).
        public static let mossChat = Scope(rawValue: 1 << 2)
        /// Daemon network hibernation status changed (`daemon/network-status.json`).
        public static let networkStatus = Scope(rawValue: 1 << 3)
        /// P2P Mesh runtime status changed (`mesh/runtime-status.json`).
        public static let meshStatus = Scope(rawValue: 1 << 4)
        /// Full rescan when FSEvents drops events.
        public static let all: Scope = [.registry, .asks, .mossChat, .networkStatus, .meshStatus]
    }

    /// Which channel a single changed path belongs to, or empty if ignored.
    /// - announced: the folder has `registry.changed` (a cc-moss that touches
    ///   it); with an older one the database file itself counts.
    public static func scope(_ path: String, in stateDir: String, announced: Bool = true) -> Scope {
        let base = stateDir.hasSuffix("/") ? stateDir : stateDir + "/"
        guard path.hasPrefix(base) else { return [] }
        let rel = String(path.dropFirst(base.count))
        // cc-moss touches `registry.changed` whenever it wrote the registry;
        // the database itself may not change until SQLite folds its log in.
        if rel == "registry.changed" { return .registry }
        if rel == "moss/chat.jsonl" { return .mossChat }
        if rel == "daemon/network-status.json" { return .networkStatus }
        if rel == "mesh/runtime-status.json" { return .meshStatus }
        if rel == "registry.db" { return announced ? [] : .registry }
        // A question written, answered or withdrawn; not who's listening.
        if rel.hasPrefix("asks/") && !rel.hasPrefix("asks/takers/") && rel.hasSuffix(".json") { return .asks }
        return []
    }

    /// Union of all channels affected by a batch of FSEvents paths.
    public static func scopes(for paths: [String], rescan: Bool, in stateDir: String, announced: Bool = true) -> Scope {
        if rescan { return .all }
        var out: Scope = []
        for path in paths {
            out.formUnion(scope(path, in: stateDir, announced: announced))
            if out == .all { break }
        }
        return out
    }

    /// - announced: the folder has `registry.changed` (a cc-moss that touches
    ///   it); with an older one the database file itself counts.
    public static func matters(_ path: String, in stateDir: String, announced: Bool = true) -> Bool {
        !scope(path, in: stateDir, announced: announced).isEmpty
    }

    /// The least time between two refreshes: quick while you're looking at
    /// the panel, gentler while only the menu bar and Mo are listening.
    public static func gap(panelShown: Bool) -> TimeInterval { panelShown ? 1.5 : 5 }

    /// What to look at when FSEvents doesn't answer and the app polls: the
    /// files `matters` counts, and the questions folder, whose time changes
    /// when a question is written, answered or withdrawn.
    public static func polledFiles(in stateDir: String) -> [String] {
        let base = stateDir.hasSuffix("/") ? stateDir : stateDir + "/"
        return [
            "registry.changed",
            "registry.db",
            "moss/chat.jsonl",
            "daemon/network-status.json",
            "mesh/runtime-status.json",
            "asks",
        ].map { base + $0 }
    }

    /// Channel for one entry returned by `polledFiles(in:)`.
    public static func polledScope(for path: String, in stateDir: String, announced: Bool = true) -> Scope {
        let base = stateDir.hasSuffix("/") ? stateDir : stateDir + "/"
        guard path.hasPrefix(base) else { return [] }
        let rel = String(path.dropFirst(base.count))
        if rel == "asks" { return .asks }
        return scope(path, in: stateDir, announced: announced)
    }
}
