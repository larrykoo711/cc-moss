import Foundation

/// Pure macOS user presence state used to decide whether alerts stay local or route to Slack.
public enum SlackPresenceState: String, Codable, Equatable, Hashable, Sendable {
    case activeAtMac = "active_at_mac"
    case idleAway = "idle_away"
    case screenLocked = "screen_locked"

    public func label(lang: Lang = L.lang) -> String {
        switch self {
        case .activeAtMac: lang == .zh ? "在电脑前" : "At Mac"
        case .idleAway: lang == .zh ? "已离开" : "Away"
        case .screenLocked: lang == .zh ? "已锁屏" : "Screen locked"
        }
    }
}

/// Pure presence state machine and routing rule.
public enum SlackPresenceEvaluator: Sendable {
    public static let defaultAwayAfterMinutes = 10
    public static let supportedAwayMinutes = [5, 10, 15, 30]

    /// Evaluates current presence:
    /// 1. `screenLocked == true` wins immediately -> `.screenLocked`.
    /// 2. `idleSeconds >= awayAfterMinutes * 60` -> `.idleAway`.
    /// 3. Otherwise -> `.activeAtMac`.
    public static func evaluate(
        idleSeconds: Double,
        screenLocked: Bool,
        awayAfterMinutes: Int
    ) -> SlackPresenceState {
        if screenLocked {
            return .screenLocked
        }
        let thresholdSeconds = Double(max(1, awayAfterMinutes)) * 60.0
        if idleSeconds >= thresholdSeconds {
            return .idleAway
        }
        return .activeAtMac
    }

    /// Routes alerts to Slack only when auto-routing is enabled and the user is away or locked.
    public static func shouldRouteToSlack(
        state: SlackPresenceState,
        presenceRouteEnabled: Bool
    ) -> Bool {
        guard presenceRouteEnabled else { return false }
        return state != .activeAtMac
    }
}

/// Compact JSON presence hint written under `<stateDir>/desktop/presence.json` for the daemon.
public struct SlackPresenceHint: Codable, Equatable, Sendable {
    public var schema: Int
    public var state: SlackPresenceState
    public var routeToSlack: Bool
    public var idleSeconds: Int
    public var awayAfterMinutes: Int
    public var updatedAt: String

    enum CodingKeys: String, CodingKey {
        case schema
        case state
        case routeToSlack = "route_to_slack"
        case idleSeconds = "idle_seconds"
        case awayAfterMinutes = "away_after_minutes"
        case updatedAt = "updated_at"
    }

    public init(
        state: SlackPresenceState,
        routeToSlack: Bool,
        idleSeconds: Double,
        awayAfterMinutes: Int,
        now: Date = Date()
    ) {
        self.schema = 1
        self.state = state
        self.routeToSlack = routeToSlack
        self.idleSeconds = max(0, Int(idleSeconds.rounded(.down)))
        self.awayAfterMinutes = max(1, awayAfterMinutes)
        self.updatedAt = ISO8601DateFormatter().string(from: now)
    }
}

/// Persists `SlackPresenceHint` into `<stateDir>/desktop/presence.json` with 0600 permissions.
public enum SlackPresenceStore: Sendable {
    public static func path(stateDir: String) -> String {
        (stateDir as NSString).appendingPathComponent("desktop/presence.json")
    }

    public static func write(_ hint: SlackPresenceHint, stateDir: String) throws {
        let fm = FileManager.default
        let file = path(stateDir: stateDir)
        let dir = (file as NSString).deletingLastPathComponent
        try fm.createDirectory(atPath: dir, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        let data = try encoder.encode(hint)
        let url = URL(fileURLWithPath: file)
        try data.write(to: url, options: .atomic)
        try fm.setAttributes([.posixPermissions: 0o600], ofItemAtPath: file)
    }

    public static func read(stateDir: String) -> SlackPresenceHint? {
        guard let data = FileManager.default.contents(atPath: path(stateDir: stateDir)) else {
            return nil
        }
        return try? JSONDecoder().decode(SlackPresenceHint.self, from: data)
    }

    /// Removes `<stateDir>/desktop/presence.json` if present (ignoring missing file).
    public static func remove(stateDir: String) {
        let file = path(stateDir: stateDir)
        try? FileManager.default.removeItem(atPath: file)
    }
}
