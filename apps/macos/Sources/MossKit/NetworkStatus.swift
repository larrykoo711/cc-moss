import Darwin
import Foundation

/// Daemon network reachability and hibernation phase read from `<stateDir>/daemon/network-status.json`.
public enum NetworkPhase: String, Codable, Equatable, Hashable, Sendable {
    case online = "online"
    case offlineHibernating = "offline_hibernating"
    case recovering = "recovering"
}

/// Active reason why network-dependent / mutating UI controls are temporarily frozen.
public enum NetworkFreezeReason: Equatable, Hashable, Sendable {
    case offlineHibernating
    case recovering
    case postRecoveryCooldown

    /// SF Symbol matching the freeze state.
    public var icon: String {
        switch self {
        case .offlineHibernating: "wifi.slash"
        case .recovering, .postRecoveryCooldown: "arrow.triangle.2.circlepath"
        }
    }

    /// Bilingual freeze hint for tooltips, composer notices, and banners.
    public func hint(lang: Lang = L.lang) -> String {
        switch self {
        case .offlineHibernating:
            return lang == .zh
                ? "网络离线 · 操作已冻结，联网后自动恢复"
                : "Offline · actions frozen until network returns"
        case .recovering:
            return lang == .zh
                ? "网络恢复自愈中 · 操作暂时冻结"
                : "Recovering after outage · actions temporarily frozen"
        case .postRecoveryCooldown:
            return lang == .zh
                ? "网络刚恢复 · 正在完成状态同步…"
                : "Just back online · finishing status sync…"
        }
    }

    /// Compact bilingual capsule label for panel headers and accessibility labels.
    public func capsuleLabel(lang: Lang = L.lang) -> String {
        switch self {
        case .offlineHibernating:
            return lang == .zh ? "离线 · 已休眠" : "Offline"
        case .recovering:
            return lang == .zh ? "恢复中" : "Recovering"
        case .postRecoveryCooldown:
            return lang == .zh ? "同步中" : "Syncing"
        }
    }
}

/// Active network interface category reported by the macOS app in `<stateDir>/daemon/network-hint.json`.
public enum NetworkInterfaceKind: String, Codable, Equatable, Hashable, Sendable {
    case wifi = "wifi"
    case wired = "wired"
    case cellular = "cellular"
    case other = "other"
    case none = "none"
}

/// Host power state reported by macOS (`willSleepNotification` / `didWakeNotification`) in `network-hint.json`.
public enum HostPowerState: String, Codable, Equatable, Hashable, Sendable {
    case awake = "awake"
    case sleeping = "sleeping"
}

/// Pure state machine governing `network-hint.json` reachability and power state.
/// Preserves `.sleeping` across Wi-Fi teardown callbacks and DarkWake heartbeats
/// so macOS sleep transitions never falsely bounce back to `.awake` before a real wake.
public struct NetworkHintStateMachine: Equatable, Sendable {
    public private(set) var isOnline: Bool
    public private(set) var activeInterface: NetworkInterfaceKind
    public private(set) var powerState: HostPowerState

    public init(
        isOnline: Bool = true,
        activeInterface: NetworkInterfaceKind = .other,
        powerState: HostPowerState = .awake
    ) {
        self.isOnline = isOnline
        self.activeInterface = isOnline ? activeInterface : .none
        self.powerState = powerState
    }

    public mutating func markWillSleep(now: Date = Date()) -> NetworkHint {
        powerState = .sleeping
        return NetworkHint(
            online: isOnline,
            interface: activeInterface,
            now: now,
            powerState: .sleeping
        )
    }

    public mutating func markWake(
        online: Bool,
        interface: NetworkInterfaceKind,
        now: Date = Date()
    ) -> (hint: NetworkHint, pathChanged: Bool) {
        let normalizedIface: NetworkInterfaceKind = online ? interface : .none
        let changed = isOnline != online || activeInterface != normalizedIface
        isOnline = online
        activeInterface = normalizedIface
        powerState = .awake
        let hint = NetworkHint(
            online: online,
            interface: normalizedIface,
            now: now,
            powerState: .awake
        )
        return (hint, changed)
    }

    public mutating func applyPath(
        online: Bool,
        interface: NetworkInterfaceKind,
        now: Date = Date()
    ) -> (hint: NetworkHint, pathChanged: Bool) {
        let normalizedIface: NetworkInterfaceKind = online ? interface : .none
        let changed = isOnline != online || activeInterface != normalizedIface
        isOnline = online
        activeInterface = normalizedIface
        let hint = NetworkHint(
            online: online,
            interface: normalizedIface,
            now: now,
            powerState: powerState
        )
        return (hint, changed)
    }
}

/// Reachability hint written atomically by the macOS app (`NWPathMonitor`) for the Rust daemon.
public struct NetworkHint: Codable, Equatable, Sendable {
    public var schema: Int
    public var online: Bool
    public var interface: NetworkInterfaceKind
    public var powerState: HostPowerState?
    public var updatedAtMs: Int64

    enum CodingKeys: String, CodingKey {
        case schema
        case online
        case interface
        case powerState = "power_state"
        case updatedAtMs = "updated_at_ms"
    }

    public init(
        online: Bool,
        interface: NetworkInterfaceKind,
        updatedAtMs: Int64,
        powerState: HostPowerState? = nil
    ) {
        self.schema = 1
        self.online = online
        self.interface = online ? interface : .none
        self.powerState = powerState
        self.updatedAtMs = max(0, updatedAtMs)
    }

    public init(
        online: Bool,
        interface: NetworkInterfaceKind,
        now: Date = Date(),
        powerState: HostPowerState? = nil
    ) {
        self.init(
            online: online,
            interface: interface,
            updatedAtMs: Self.epochMillis(now),
            powerState: powerState
        )
    }

    public static func epochMillis(_ date: Date) -> Int64 {
        let ms = (date.timeIntervalSince1970 * 1000.0).rounded()
        guard ms.isFinite, ms > 0 else { return 0 }
        return Int64(ms)
    }
}

/// Live network hibernation status published by the Rust daemon at `<stateDir>/daemon/network-status.json`.
public struct NetworkStatus: Equatable, Sendable {
    /// Post-recovery settle cooldown (5 seconds) during which mutating controls stay frozen
    /// so rapid reconnect flaps cannot cause duplicate operations.
    public static let postRecoveryCooldownMs: Int64 = 5_000

    public var schema: Int
    public var phase: NetworkPhase
    public var sinceMs: Int64?
    public var updatedAtMs: Int64?
    public var reason: String?
    public var offlineCount: Int
    public var lastRecoveryAtMs: Int64?

    public static let online = NetworkStatus(
        schema: 1,
        phase: .online,
        sinceMs: nil,
        updatedAtMs: nil,
        reason: nil,
        offlineCount: 0,
        lastRecoveryAtMs: nil
    )

    public init(
        schema: Int = 1,
        phase: NetworkPhase = .online,
        sinceMs: Int64? = nil,
        updatedAtMs: Int64? = nil,
        reason: String? = nil,
        offlineCount: Int = 0,
        lastRecoveryAtMs: Int64? = nil
    ) {
        self.schema = schema
        self.phase = phase
        self.sinceMs = sinceMs
        self.updatedAtMs = updatedAtMs
        self.reason = reason?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
        self.offlineCount = max(0, offlineCount)
        self.lastRecoveryAtMs = lastRecoveryAtMs
    }

    /// True while the daemon is hibernating for an outage or actively running post-outage recovery.
    public var isOfflineOrRecovering: Bool {
        phase != .online
    }

    /// Returns the active freeze reason if mutating/network-dependent actions should be frozen
    /// (`offlineHibernating`, `recovering`, or within the 5-second post-recovery settle window).
    public func freezeReason(now: Date = Date()) -> NetworkFreezeReason? {
        switch phase {
        case .offlineHibernating:
            return .offlineHibernating
        case .recovering:
            return .recovering
        case .online:
            guard let recoveredAt = lastRecoveryAtMs else { return nil }
            let nowMs = NetworkHint.epochMillis(now)
            let elapsed = nowMs - recoveredAt
            if elapsed >= 0 && elapsed < Self.postRecoveryCooldownMs {
                return .postRecoveryCooldown
            }
            return nil
        }
    }

    /// True while mutating and network-dependent UI controls must stay frozen
    /// (offline hibernation, active recovery, or 5-second post-recovery settle cooldown).
    public func isInteractionFrozen(now: Date = Date()) -> Bool {
        freezeReason(now: now) != nil
    }

    /// Remaining seconds until the post-recovery settle cooldown expires (`nil` when not in cooldown).
    public func remainingFreezeCooldown(now: Date = Date()) -> TimeInterval? {
        guard phase == .online, let recoveredAt = lastRecoveryAtMs else { return nil }
        let nowMs = NetworkHint.epochMillis(now)
        let elapsed = nowMs - recoveredAt
        guard elapsed >= 0 && elapsed < Self.postRecoveryCooldownMs else { return nil }
        return Double(Self.postRecoveryCooldownMs - elapsed) / 1000.0
    }

    /// Bilingual freeze hint for tooltips, composer hints, and status banners (`nil` when interactive).
    public func freezeHint(now: Date = Date(), lang: Lang = L.lang) -> String? {
        freezeReason(now: now)?.hint(lang: lang)
    }

    /// Compact bilingual capsule label for headers (`nil` when interactive).
    public func capsuleLabel(now: Date = Date(), lang: Lang = L.lang) -> String? {
        freezeReason(now: now)?.capsuleLabel(lang: lang)
    }

    public var sinceDate: Date? {
        sinceMs.map { Date(timeIntervalSince1970: Double($0) / 1000.0) }
    }

    public var updatedAtDate: Date? {
        updatedAtMs.map { Date(timeIntervalSince1970: Double($0) / 1000.0) }
    }

    public var lastRecoveryDate: Date? {
        lastRecoveryAtMs.map { Date(timeIntervalSince1970: Double($0) / 1000.0) }
    }

    /// Bilingual status message shown while offline-hibernating or recovering (`nil` when `.online`).
    public func statusText(lang: Lang = L.lang) -> String? {
        switch phase {
        case .online:
            return nil
        case .offlineHibernating:
            return lang == .zh
                ? "网络离线 · 已自动休眠待命，联网后自动恢复"
                : "Offline · hibernating until network returns"
        case .recovering:
            return lang == .zh
                ? "网络已恢复 · 正在执行自愈恢复…"
                : "Back online · running recovery…"
        }
    }

    /// Concise hero headline used on `MossHostCard` when offline or recovering (`nil` when `.online`).
    public func shortHeadline(lang: Lang = L.lang) -> String? {
        switch phase {
        case .online:
            return nil
        case .offlineHibernating:
            return lang == .zh ? "网络离线 · 已休眠" : "Offline · hibernating"
        case .recovering:
            return lang == .zh ? "网络已恢复 · 恢复中" : "Back online · recovering"
        }
    }

    private struct Wire: Decodable {
        var schema: Int?
        var phase: String?
        var since_ms: Int64?
        var updated_at_ms: Int64?
        var reason: String?
        var offline_count: Int?
        var last_recovery_at_ms: Int64?
    }

    /// Decodes `<stateDir>/daemon/network-status.json`, gracefully falling back to `.online`
    /// on corrupt JSON, unknown phase, or unsupported future schema versions.
    public static func decode(_ data: Data) -> NetworkStatus {
        guard let wire = MossWire.decodeIfPresent(Wire.self, from: data) else {
            return .online
        }
        let schema = wire.schema ?? 1
        guard schema >= 1, schema <= 1 else {
            return .online
        }
        guard let rawPhase = wire.phase,
              let phase = NetworkPhase(rawValue: rawPhase) else {
            return .online
        }
        return NetworkStatus(
            schema: schema,
            phase: phase,
            sinceMs: wire.since_ms,
            updatedAtMs: wire.updated_at_ms,
            reason: wire.reason,
            offlineCount: wire.offline_count ?? 0,
            lastRecoveryAtMs: wire.last_recovery_at_ms
        )
    }
}

/// Persists `NetworkHint` atomically into `<stateDir>/daemon/network-hint.json` with `0600` permissions.
public enum NetworkHintStore: Sendable {
    public static func path(stateDir: String) -> String {
        (stateDir as NSString).appendingPathComponent("daemon/network-hint.json")
    }

    /// Atomically writes `hint` to `<stateDir>/daemon/network-hint.json` with mode `0600`
    /// using a sibling temporary file and POSIX `rename`.
    public static func write(_ hint: NetworkHint, stateDir: String) throws {
        let fm = FileManager.default
        let targetPath = path(stateDir: stateDir)
        let dirPath = (targetPath as NSString).deletingLastPathComponent
        try fm.createDirectory(
            atPath: dirPath,
            withIntermediateDirectories: true,
            attributes: [.posixPermissions: 0o700]
        )

        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        let data = try encoder.encode(hint)

        let tmpPath = (dirPath as NSString)
            .appendingPathComponent(".network-hint.json.tmp.\(UUID().uuidString)")
        let fd = Darwin.open(tmpPath, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW, 0o600)
        guard fd >= 0 else {
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
        }

        do {
            try data.withUnsafeBytes { rawBuffer in
                guard let base = rawBuffer.baseAddress else { return }
                var written = 0
                while written < rawBuffer.count {
                    let count = Darwin.write(fd, base.advanced(by: written), rawBuffer.count - written)
                    if count < 0 {
                        if errno == EINTR { continue }
                        throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
                    }
                    written += count
                }
            }
            // Enforce exact 0600 even under permissive umasks before the file becomes visible.
            if Darwin.fchmod(fd, 0o600) != 0 {
                throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
            }
            if Darwin.close(fd) != 0 {
                throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
            }
        } catch {
            _ = Darwin.close(fd)
            _ = Darwin.unlink(tmpPath)
            throw error
        }

        if Darwin.rename(tmpPath, targetPath) != 0 {
            let err = Int(errno)
            _ = Darwin.unlink(tmpPath)
            throw NSError(domain: NSPOSIXErrorDomain, code: err)
        }
    }

    public static func read(stateDir: String) -> NetworkHint? {
        guard let data = FileManager.default.contents(atPath: path(stateDir: stateDir)) else {
            return nil
        }
        return MossWire.decodeIfPresent(NetworkHint.self, from: data)
    }
}

/// Reads `<stateDir>/daemon/network-status.json` and resolves the default cc-moss state directory
/// using the exact same precedence as the Rust daemon (`$CC_MOSS_STATE_DIR` > `$XDG_STATE_HOME/cc-moss` > `~/.local/state/cc-moss`).
public enum NetworkStatusStore: Sendable {
    public static func defaultStateDir(
        env: [String: String] = ProcessInfo.processInfo.environment,
        homeDir: String = NSHomeDirectory()
    ) -> String {
        if let explicit = env["CC_MOSS_STATE_DIR"]?.trimmingCharacters(in: .whitespacesAndNewlines),
           !explicit.isEmpty {
            return explicit
        }
        if let xdg = env["XDG_STATE_HOME"]?.trimmingCharacters(in: .whitespacesAndNewlines),
           !xdg.isEmpty {
            return (xdg as NSString).appendingPathComponent("cc-moss")
        }
        return (homeDir as NSString).appendingPathComponent(".local/state/cc-moss")
    }

    public static func path(stateDir: String) -> String {
        (stateDir as NSString).appendingPathComponent("daemon/network-status.json")
    }

    /// Reads `<stateDir>/daemon/network-status.json`. Missing or corrupt files gracefully return `.online`.
    public static func read(stateDir: String) -> NetworkStatus {
        guard let data = FileManager.default.contents(atPath: path(stateDir: stateDir)) else {
            return .online
        }
        return NetworkStatus.decode(data)
    }
}

private extension String {
    var nilIfEmpty: String? { isEmpty ? nil : self }
}
