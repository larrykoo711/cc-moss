import Foundation
import MossKit
import Network
import OSLog

/// Watches macOS network reachability via `NWPathMonitor` and atomically publishes
/// `<stateDir>/daemon/network-hint.json` (`0600`) on every path update, on system wake,
/// and on a 45-second heartbeat so the Rust daemon always has a fresh (<90s) hint.
@MainActor
final class NetworkMonitor {
    static let shared = NetworkMonitor()

    /// Heartbeat interval keeping `network-hint.json` fresher than the daemon's 90s staleness window.
    static let heartbeatInterval: TimeInterval = 45

    private let queue = DispatchQueue(
        label: "io.github.larrykoo711.cc-moss.network-monitor",
        qos: .utility
    )

    private var monitor: NWPathMonitor?
    private var heartbeatTimer: Timer?
    private var stateDirProvider: (() -> String?)?
    private var onPathChange: (@MainActor (Bool, NetworkInterfaceKind) -> Void)?

    private(set) var isOnline: Bool = true
    private(set) var activeInterface: NetworkInterfaceKind = .other

    private init() {}

    /// Starts monitoring network path changes and periodic 45s heartbeats. Idempotent.
    func start(
        stateDirProvider: @escaping () -> String?,
        onPathChange: (@MainActor (Bool, NetworkInterfaceKind) -> Void)? = nil
    ) {
        self.stateDirProvider = stateDirProvider
        if let onPathChange {
            self.onPathChange = onPathChange
        }

        if monitor == nil {
            let pathMonitor = NWPathMonitor()
            pathMonitor.pathUpdateHandler = { [weak self] path in
                let snapshot = Self.classify(path)
                Task { @MainActor [weak self] in
                    self?.applyPathUpdate(online: snapshot.online, interface: snapshot.interface)
                }
            }
            monitor = pathMonitor
            pathMonitor.start(queue: queue)
            MossLog.app.info("NetworkMonitor started")
        }

        if heartbeatTimer == nil {
            let timer = Timer(
                timeInterval: Self.heartbeatInterval,
                repeats: true
            ) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.publishNow()
                }
            }
            timer.tolerance = 3.0
            RunLoop.main.add(timer, forMode: .common)
            heartbeatTimer = timer
        }

        publishNow()
    }

    /// Stops `NWPathMonitor` and the heartbeat timer cleanly on app termination.
    func stop() {
        heartbeatTimer?.invalidate()
        heartbeatTimer = nil
        if let pathMonitor = monitor {
            pathMonitor.pathUpdateHandler = nil
            pathMonitor.cancel()
            monitor = nil
            MossLog.app.info("NetworkMonitor stopped")
        }
    }

    /// Synchronously writes `power_state: "sleeping"` to `network-hint.json` right before macOS suspends,
    /// giving the Rust daemon's MeshSupervisor a window to notify parent hubs via `WILL_SLEEP`.
    func handleWillSleep() {
        let stateDir = resolvedStateDir()
        let hint = NetworkHint(
            online: isOnline,
            interface: activeInterface,
            now: Date(),
            powerState: .sleeping
        )
        Self.writeHint(hint, stateDir: stateDir)
    }

    /// Re-evaluates the current `NWPath` immediately after macOS wakes from sleep.
    func handleWake() {
        publishNow(forceNotify: true)
    }

    /// Re-reads `NWPathMonitor.currentPath` on the monitor queue and atomically writes
    /// a fresh `network-hint.json` heartbeat.
    func publishNow(forceNotify: Bool = false) {
        guard let pathMonitor = monitor else { return }
        let stateDir = resolvedStateDir()
        queue.async { [weak self] in
            let snapshot = Self.classify(pathMonitor.currentPath)
            let hint = NetworkHint(
                online: snapshot.online,
                interface: snapshot.interface,
                now: Date(),
                powerState: .awake
            )
            Self.writeHint(hint, stateDir: stateDir)
            Task { @MainActor [weak self] in
                guard let self else { return }
                let changed = self.isOnline != snapshot.online || self.activeInterface != snapshot.interface
                self.isOnline = snapshot.online
                self.activeInterface = snapshot.interface
                if changed || forceNotify {
                    self.onPathChange?(snapshot.online, snapshot.interface)
                }
            }
        }
    }

    private func applyPathUpdate(online: Bool, interface: NetworkInterfaceKind) {
        let changed = isOnline != online || activeInterface != interface
        isOnline = online
        activeInterface = interface

        let stateDir = resolvedStateDir()
        let hint = NetworkHint(online: online, interface: interface, now: Date(), powerState: .awake)
        queue.async {
            Self.writeHint(hint, stateDir: stateDir)
        }

        if changed {
            MossLog.app.info("NetworkMonitor path changed: online=\(online, privacy: .public) interface=\(interface.rawValue, privacy: .public)")
            onPathChange?(online, interface)
        }
    }

    private func resolvedStateDir() -> String {
        if let dir = stateDirProvider?(), !dir.isEmpty {
            return dir
        }
        return NetworkStatusStore.defaultStateDir()
    }

    private nonisolated static func classify(_ path: NWPath) -> (online: Bool, interface: NetworkInterfaceKind) {
        let online = path.status == .satisfied
        guard online else {
            return (false, .none)
        }
        if path.usesInterfaceType(.wifi) {
            return (true, .wifi)
        }
        if path.usesInterfaceType(.wiredEthernet) {
            return (true, .wired)
        }
        if path.usesInterfaceType(.cellular) {
            return (true, .cellular)
        }
        return (true, .other)
    }

    private nonisolated static func writeHint(_ hint: NetworkHint, stateDir: String) {
        do {
            try NetworkHintStore.write(hint, stateDir: stateDir)
        } catch {
            MossLog.app.debug("NetworkMonitor failed to write network-hint.json: \(error.localizedDescription, privacy: .public)")
        }
    }
}
