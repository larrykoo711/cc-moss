import Darwin
import Foundation

/// Connection state of a single peer's P2P mesh link reported in `<stateDir>/mesh/runtime-status.json`.
public enum MeshPeerState: Equatable, Hashable, Sendable {
    /// Authenticated full-duplex WebSocket tunnel is live.
    case wsConnected
    /// Idle backup hub in a zone whose primary hub is connected.
    case standby
    /// Peer or local SED is intentionally sleeping; hub buffers in outbox.
    case wsSleeping
    /// WebSocket link is reconnecting (falling back to SSH in the meantime).
    case wsReconnecting
    /// Pure SSH transport without an active WebSocket tunnel.
    case sshOnly
    /// Forward-compatible fallback for unrecognized future link states.
    case unknown(String)

    public init(wire: String) {
        let trimmed = wire.trimmingCharacters(in: .whitespacesAndNewlines)
        switch trimmed.lowercased() {
        case "ws_connected": self = .wsConnected
        case "standby": self = .standby
        case "ws_sleeping": self = .wsSleeping
        case "ws_reconnecting": self = .wsReconnecting
        case "ssh_only": self = .sshOnly
        default: self = .unknown(trimmed)
        }
    }

    /// Concise localized link state label used in peer tooltips.
    public func shortLabel(lang: Lang = L.lang) -> String {
        switch self {
        case .wsConnected: lang == .zh ? "直连" : "direct"
        case .standby: lang == .zh ? "热备" : "standby"
        case .wsSleeping: lang == .zh ? "休眠" : "sleeping"
        case .wsReconnecting: lang == .zh ? "重连中" : "reconnecting"
        case .sshOnly: "SSH"
        case .unknown(let raw): raw.isEmpty ? (lang == .zh ? "未知" : "unknown") : raw
        }
    }
}

/// Visual severity tone for the compact P2P Mesh status strip.
public enum MeshStatusTone: Equatable, Hashable, Sendable {
    /// Green: live direct or standby peer(s) with no reconnect issues or pending outbox.
    case ok
    /// Amber: at least one peer is reconnecting or outbound messages are queued.
    case warn
    /// Neutral/secondary: sleeping, SSH-only, or other passive states without pending work.
    case neutral
}

/// Live status for one peer from `<stateDir>/mesh/runtime-status.json`.
public struct MeshPeerRuntimeStatus: Equatable, Sendable {
    public var peer: String
    public var zone: String?
    public var state: MeshPeerState
    public var peerNodeState: String?
    public var rttMs: Int?
    public var viaHub: String?
    public var hopCount: Int
    public var lastSeenMs: Int64?
    public var lastError: String?
    public var outboxDepth: Int

    public init(
        peer: String,
        zone: String? = nil,
        state: MeshPeerState = .sshOnly,
        peerNodeState: String? = nil,
        rttMs: Int? = nil,
        viaHub: String? = nil,
        hopCount: Int = 0,
        lastSeenMs: Int64? = nil,
        lastError: String? = nil,
        outboxDepth: Int = 0
    ) {
        self.peer = peer.trimmingCharacters(in: .whitespacesAndNewlines)
        self.zone = zone?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
        self.state = state
        self.peerNodeState = peerNodeState?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
        self.rttMs = rttMs.flatMap { $0 >= 0 ? $0 : nil }
        self.viaHub = viaHub?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
        self.hopCount = max(0, hopCount)
        self.lastSeenMs = lastSeenMs
        self.lastError = lastError?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
        self.outboxDepth = max(0, outboxDepth)
    }

    /// Formats one peer for the hover tooltip, e.g. `host-a (直连 12ms)` or `host-b (standby 10ms)`.
    public func tooltipEntry(lang: Lang = L.lang) -> String {
        var detail = state.shortLabel(lang: lang)
        if let rttMs {
            detail += " \(rttMs)ms"
        }
        if outboxDepth > 0 {
            detail += lang == .zh ? "，\(outboxDepth) 待发" : ", \(outboxDepth) queued"
        }
        return "\(peer) (\(detail))"
    }
}

/// Aggregated presentation model for the single-row Mesh status entry in the popover.
public struct MeshSummary: Equatable, Sendable {
    public let connected: Int
    public let standby: Int
    public let sleeping: Int
    public let reconnecting: Int
    public let sshOnly: Int
    public let outboxDepth: Int
    public let peerCount: Int
    public let tone: MeshStatusTone
    public let label: String
    public let tooltip: String
    public let accessibilityLabel: String

    public init(
        connected: Int,
        standby: Int,
        sleeping: Int,
        reconnecting: Int,
        sshOnly: Int,
        outboxDepth: Int,
        peerCount: Int,
        tone: MeshStatusTone,
        label: String,
        tooltip: String,
        accessibilityLabel: String
    ) {
        self.connected = connected
        self.standby = standby
        self.sleeping = sleeping
        self.reconnecting = reconnecting
        self.sshOnly = sshOnly
        self.outboxDepth = outboxDepth
        self.peerCount = peerCount
        self.tone = tone
        self.label = label
        self.tooltip = tooltip
        self.accessibilityLabel = accessibilityLabel
    }
}

/// Live P2P Mesh status snapshot persisted by the Rust daemon at `<stateDir>/mesh/runtime-status.json`.
public struct MeshRuntimeStatus: Equatable, Sendable {
    public static let schemaVersion = 1
    /// Safe relative Web Console deep-link path opening the Status › Mesh tab.
    public static let consoleNextPath = "/status?tab=mesh"

    public var schema: Int
    public var deviceId: String
    public var role: String
    public var listenAddr: String?
    public var allowCrossZoneRelay: Bool
    public var localNodeState: String?
    public var udsActive: Bool
    public var updatedAtMs: Int64?
    public var peers: [MeshPeerRuntimeStatus]

    public init(
        schema: Int = 1,
        deviceId: String = "",
        role: String = "",
        listenAddr: String? = nil,
        allowCrossZoneRelay: Bool = false,
        localNodeState: String? = nil,
        udsActive: Bool = false,
        updatedAtMs: Int64? = nil,
        peers: [MeshPeerRuntimeStatus] = []
    ) {
        self.schema = schema
        self.deviceId = deviceId.trimmingCharacters(in: .whitespacesAndNewlines)
        self.role = role.trimmingCharacters(in: .whitespacesAndNewlines)
        self.listenAddr = listenAddr?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
        self.allowCrossZoneRelay = allowCrossZoneRelay
        self.localNodeState = localNodeState?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
        self.udsActive = udsActive
        self.updatedAtMs = updatedAtMs
        self.peers = peers
    }

    /// True when at least one peer is configured/known (single-Mac setups hide the Mesh entry).
    public var hasPeers: Bool { !peers.isEmpty }

    private struct Wire: Decodable {
        var schema: Int?
        var device_id: String?
        var role: String?
        var listen_addr: String?
        var allow_cross_zone_relay: Bool?
        var local_node_state: String?
        var uds_active: Bool?
        var updated_at_ms: Int64?
        var peers: [PeerWire]?
    }

    private struct PeerWire: Decodable {
        var peer: String?
        var zone: String?
        var state: String?
        var peer_node_state: String?
        var rtt_ms: Int?
        var via_hub: String?
        var hop_count: Int?
        var last_seen_ms: Int64?
        var last_error: String?
        var outbox_depth: Int?
    }

    /// Decodes `<stateDir>/mesh/runtime-status.json`. Tolerates missing optional fields and
    /// extra keys, and fails soft to `nil` on malformed JSON or unsupported schema versions.
    public static func decode(_ data: Data) -> MeshRuntimeStatus? {
        guard let wire = MossWire.decodeIfPresent(Wire.self, from: data) else {
            return nil
        }
        let schema = wire.schema ?? schemaVersion
        guard schema >= 1, schema <= schemaVersion else {
            return nil
        }
        let decodedPeers: [MeshPeerRuntimeStatus] = (wire.peers ?? []).compactMap { entry in
            guard let name = entry.peer?.trimmingCharacters(in: .whitespacesAndNewlines), !name.isEmpty else {
                return nil
            }
            let state = entry.state.map(MeshPeerState.init(wire:)) ?? .sshOnly
            return MeshPeerRuntimeStatus(
                peer: name,
                zone: entry.zone,
                state: state,
                peerNodeState: entry.peer_node_state,
                rttMs: entry.rtt_ms,
                viaHub: entry.via_hub,
                hopCount: entry.hop_count ?? 0,
                lastSeenMs: entry.last_seen_ms,
                lastError: entry.last_error,
                outboxDepth: entry.outbox_depth ?? 0
            )
        }
        return MeshRuntimeStatus(
            schema: schema,
            deviceId: wire.device_id ?? "",
            role: wire.role ?? "",
            listenAddr: wire.listen_addr,
            allowCrossZoneRelay: wire.allow_cross_zone_relay ?? false,
            localNodeState: wire.local_node_state,
            udsActive: wire.uds_active ?? false,
            updatedAtMs: wire.updated_at_ms,
            peers: decodedPeers
        )
    }

    /// Computes the concise single-row badge summary, severity tone, and peer tooltip.
    /// Returns `nil` when `peers` is empty so single-Mac users see zero extra chrome.
    public func summary(lang: Lang = L.lang) -> MeshSummary? {
        guard !peers.isEmpty else { return nil }

        var connected = 0
        var standby = 0
        var sleeping = 0
        var reconnecting = 0
        var sshOnly = 0
        var outboxDepth = 0

        for peer in peers {
            outboxDepth += max(0, peer.outboxDepth)
            switch peer.state {
            case .wsConnected: connected += 1
            case .standby: standby += 1
            case .wsSleeping: sleeping += 1
            case .wsReconnecting: reconnecting += 1
            case .sshOnly: sshOnly += 1
            case .unknown: break
            }
        }

        let tone: MeshStatusTone = if reconnecting > 0 || outboxDepth > 0 {
            .warn
        } else if connected > 0 || standby > 0 {
            .ok
        } else {
            .neutral
        }

        var parts: [String] = []
        if connected > 0 {
            let connectedOnly = connected == peers.count
            if connectedOnly {
                parts.append(lang == .zh ? "\(connected) 台直连" : "\(connected) connected")
            } else {
                parts.append(lang == .zh ? "\(connected) 直连" : "\(connected) direct")
            }
        }
        if reconnecting > 0 {
            parts.append(lang == .zh ? "\(reconnecting) 重连中" : "\(reconnecting) reconnecting")
        }
        if standby > 0 {
            parts.append(lang == .zh ? "\(standby) 热备" : "\(standby) standby")
        }
        if sleeping > 0 {
            parts.append(lang == .zh ? "\(sleeping) 休眠" : "\(sleeping) sleeping")
        }
        if sshOnly > 0 {
            parts.append("\(sshOnly) SSH")
        }
        if parts.isEmpty {
            parts.append(
                lang == .zh
                    ? "\(peers.count) 台节点"
                    : "\(peers.count) \(peers.count == 1 ? "peer" : "peers")"
            )
        }
        if outboxDepth > 0 {
            parts.append(lang == .zh ? "\(outboxDepth) 待发" : "\(outboxDepth) queued")
        }

        let prefix = lang == .zh ? "互联" : "Mesh"
        let label = ([prefix] + parts).joined(separator: " · ")
        let tooltip = peers.map { $0.tooltipEntry(lang: lang) }.joined(separator: " · ")
        let accessibilityLabel = lang == .zh ? "\(label)，\(tooltip)" : "\(label). \(tooltip)"

        return MeshSummary(
            connected: connected,
            standby: standby,
            sleeping: sleeping,
            reconnecting: reconnecting,
            sshOnly: sshOnly,
            outboxDepth: outboxDepth,
            peerCount: peers.count,
            tone: tone,
            label: label,
            tooltip: tooltip,
            accessibilityLabel: accessibilityLabel
        )
    }
}

/// Lightweight file identity stamp for mtime/size-gated polling of `mesh/runtime-status.json`.
public struct MeshStatusFileStamp: Equatable, Sendable {
    public let inode: UInt64
    public let size: Int64
    public let mtimeSec: Int
    public let mtimeNsec: Int

    public init(inode: UInt64, size: Int64, mtimeSec: Int, mtimeNsec: Int) {
        self.inode = inode
        self.size = size
        self.mtimeSec = mtimeSec
        self.mtimeNsec = mtimeNsec
    }
}

/// Result of a file-stamp-aware read of `<stateDir>/mesh/runtime-status.json`.
public enum MeshStatusReadOutcome: Equatable, Sendable {
    /// File stamp matches the previous read; caller keeps its cached snapshot.
    case unchanged
    /// File does not exist (or cannot be safely opened as a regular non-symlink file).
    case missing
    /// File changed (or first read): carries the decoded snapshot (`nil` on corrupt JSON) and new stamp.
    case loaded(MeshRuntimeStatus?, stamp: MeshStatusFileStamp)
}

/// Safe, zero-subprocess reader for `<stateDir>/mesh/runtime-status.json`.
public enum MeshStatusStore: Sendable {
    /// Matches Rust `MAX_WIRE_FRAME_BYTES` (256 KiB) to bound memory on unexpected files.
    public static let maxBytes = 256 * 1024

    public static func path(stateDir: String) -> String {
        (stateDir as NSString).appendingPathComponent("mesh/runtime-status.json")
    }

    /// Reads and decodes `<stateDir>/mesh/runtime-status.json`. Missing or malformed files fail-soft to `nil`.
    public static func read(stateDir: String) -> MeshRuntimeStatus? {
        switch readIfChanged(stateDir: stateDir, previousStamp: nil) {
        case .loaded(let status, _): status
        case .unchanged, .missing: nil
        }
    }

    /// Reads `<stateDir>/mesh/runtime-status.json` only when its `(inode, size, mtime)` stamp changed.
    /// Uses `O_NOFOLLOW | O_NONBLOCK` and enforces regular file + `maxBytes` cap.
    public static func readIfChanged(
        stateDir: String,
        previousStamp: MeshStatusFileStamp?
    ) -> MeshStatusReadOutcome {
        let targetPath = path(stateDir: stateDir)
        let fd = Darwin.open(targetPath, O_RDONLY | O_NOFOLLOW | O_NONBLOCK)
        guard fd >= 0 else {
            return .missing
        }
        defer { _ = Darwin.close(fd) }

        var st = Darwin.stat()
        guard Darwin.fstat(fd, &st) == 0,
              (mode_t(st.st_mode) & mode_t(S_IFMT)) == mode_t(S_IFREG)
        else {
            return .missing
        }

        let stamp = MeshStatusFileStamp(
            inode: UInt64(st.st_ino),
            size: Int64(st.st_size),
            mtimeSec: Int(st.st_mtimespec.tv_sec),
            mtimeNsec: Int(st.st_mtimespec.tv_nsec)
        )
        if let previousStamp, previousStamp == stamp {
            return .unchanged
        }

        guard st.st_size > 0, st.st_size <= Int64(maxBytes) else {
            return .loaded(nil, stamp: stamp)
        }

        guard let data = readAll(fd: fd, expectedSize: Int(st.st_size), maxBytes: maxBytes) else {
            return .loaded(nil, stamp: stamp)
        }
        return .loaded(MeshRuntimeStatus.decode(data), stamp: stamp)
    }

    private static func readAll(fd: Int32, expectedSize: Int, maxBytes: Int) -> Data? {
        var data = Data()
        data.reserveCapacity(min(expectedSize, maxBytes))
        var chunk = [UInt8](repeating: 0, count: 16 * 1024)
        while data.count <= maxBytes {
            let remainingCap = maxBytes - data.count + 1
            let n = chunk.withUnsafeMutableBytes { buf -> Int in
                guard let base = buf.baseAddress else { return -1 }
                return Darwin.read(fd, base, min(buf.count, remainingCap))
            }
            if n > 0 {
                data.append(contentsOf: chunk[0..<n])
                if data.count > maxBytes { return nil }
            } else if n == 0 {
                break
            } else if Darwin.errno == EINTR {
                continue
            } else {
                return nil
            }
        }
        return data.isEmpty ? nil : data
    }
}

private extension String {
    var nilIfEmpty: String? { isEmpty ? nil : self }
}
