import Foundation
import Testing
@testable import MossKit

@Suite struct NetworkStatusTests {
    private func makeTempDir() throws -> String {
        let base = URL(fileURLWithPath: NSTemporaryDirectory(), isDirectory: true)
            .appendingPathComponent("cc-moss-network-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
        return base.path
    }

    @Test func decodesOnlineHibernatingAndRecoveringDaemonPayloads() {
        let onlineJSON = """
        {
          "schema": 1,
          "phase": "online",
          "since_ms": 1797476700000,
          "updated_at_ms": 1797476700000,
          "reason": null,
          "offline_count": 0,
          "last_recovery_at_ms": null
        }
        """
        let online = NetworkStatus.decode(Data(onlineJSON.utf8))
        #expect(online.schema == 1)
        #expect(online.phase == .online)
        #expect(online.sinceMs == 1797476700000)
        #expect(online.updatedAtMs == 1797476700000)
        #expect(online.reason == nil)
        #expect(online.offlineCount == 0)
        #expect(online.lastRecoveryAtMs == nil)
        #expect(!online.isOfflineOrRecovering)

        let offlineJSON = """
        {
          "schema": 1,
          "phase": "offline_hibernating",
          "since_ms": 1797476710000,
          "updated_at_ms": 1797476755000,
          "reason": "network_hint_offline",
          "offline_count": 2,
          "last_recovery_at_ms": 1797470000000
        }
        """
        let offline = NetworkStatus.decode(Data(offlineJSON.utf8))
        #expect(offline.phase == .offlineHibernating)
        #expect(offline.sinceMs == 1797476710000)
        #expect(offline.updatedAtMs == 1797476755000)
        #expect(offline.reason == "network_hint_offline")
        #expect(offline.offlineCount == 2)
        #expect(offline.lastRecoveryAtMs == 1797470000000)
        #expect(offline.isOfflineOrRecovering)

        let recoveringJSON = """
        {
          "schema": 1,
          "phase": "recovering",
          "since_ms": 1797476800000,
          "updated_at_ms": 1797476801000,
          "reason": "network_restored",
          "offline_count": 2,
          "last_recovery_at_ms": null
        }
        """
        let recovering = NetworkStatus.decode(Data(recoveringJSON.utf8))
        #expect(recovering.phase == .recovering)
        #expect(recovering.reason == "network_restored")
        #expect(recovering.isOfflineOrRecovering)
    }

    @Test func missingOrCorruptStatusGracefullyDefaultsToOnline() throws {
        let dir = try makeTempDir()
        defer { try? FileManager.default.removeItem(atPath: dir) }

        // Missing file
        #expect(NetworkStatusStore.read(stateDir: dir) == .online)

        // Corrupt JSON
        let file = NetworkStatusStore.path(stateDir: dir)
        try FileManager.default.createDirectory(
            atPath: (file as NSString).deletingLastPathComponent,
            withIntermediateDirectories: true
        )
        try Data("{not valid json".utf8).write(to: URL(fileURLWithPath: file))
        #expect(NetworkStatusStore.read(stateDir: dir) == .online)

        // Unknown phase
        try Data(#"{"schema":1,"phase":"unknown_future_phase"}"#.utf8).write(to: URL(fileURLWithPath: file))
        #expect(NetworkStatusStore.read(stateDir: dir) == .online)

        // Newer schema
        try Data(#"{"schema":99,"phase":"offline_hibernating"}"#.utf8).write(to: URL(fileURLWithPath: file))
        #expect(NetworkStatusStore.read(stateDir: dir) == .online)

        // Valid write then read
        try Data(#"{"schema":1,"phase":"offline_hibernating","offline_count":1}"#.utf8).write(to: URL(fileURLWithPath: file))
        let loaded = NetworkStatusStore.read(stateDir: dir)
        #expect(loaded.phase == .offlineHibernating)
        #expect(loaded.offlineCount == 1)
    }

    @Test func bilingualStatusTextMatchesSpec() {
        #expect(NetworkStatus.online.statusText(lang: .zh) == nil)
        #expect(NetworkStatus.online.statusText(lang: .en) == nil)

        let offline = NetworkStatus(phase: .offlineHibernating)
        #expect(offline.statusText(lang: .zh) == "网络离线 · 已自动休眠待命，联网后自动恢复")
        #expect(offline.statusText(lang: .en) == "Offline · hibernating until network returns")

        let recovering = NetworkStatus(phase: .recovering)
        #expect(recovering.statusText(lang: .zh) == "网络已恢复 · 正在执行自愈恢复…")
        #expect(recovering.statusText(lang: .en) == "Back online · running recovery…")
    }

    @Test func writesHintAtomicallyWith0600PermissionsAndExactSchema() throws {
        let dir = try makeTempDir()
        defer { try? FileManager.default.removeItem(atPath: dir) }

        let hint = NetworkHint(online: true, interface: .wifi, updatedAtMs: 1797476700000)
        try NetworkHintStore.write(hint, stateDir: dir)

        let path = NetworkHintStore.path(stateDir: dir)
        let attrs = try FileManager.default.attributesOfItem(atPath: path)
        let perms = try #require(attrs[.posixPermissions] as? NSNumber).intValue
        #expect((perms & 0o777) == 0o600)

        let raw = try Data(contentsOf: URL(fileURLWithPath: path))
        let json = try #require(try JSONSerialization.jsonObject(with: raw) as? [String: Any])
        #expect(json["schema"] as? Int == 1)
        #expect(json["online"] as? Bool == true)
        #expect(json["interface"] as? String == "wifi")
        #expect((json["updated_at_ms"] as? NSNumber)?.int64Value == 1797476700000)

        // Overwrite with offline hint forces interface == "none" and leaves no stray temp files
        let offlineHint = NetworkHint(online: false, interface: .wifi, updatedAtMs: 1797476745000)
        try NetworkHintStore.write(offlineHint, stateDir: dir)
        let readBack = try #require(NetworkHintStore.read(stateDir: dir))
        #expect(readBack.online == false)
        #expect(readBack.interface == .none)
        #expect(readBack.updatedAtMs == 1797476745000)

        let sleepHint = NetworkHint(online: true, interface: .wifi, updatedAtMs: 1797476799000, powerState: .sleeping)
        try NetworkHintStore.write(sleepHint, stateDir: dir)
        let sleepReadBack = try #require(NetworkHintStore.read(stateDir: dir))
        #expect(sleepReadBack.powerState == .sleeping)
        #expect(sleepReadBack.online == true)

        let daemonEntries = try FileManager.default.contentsOfDirectory(atPath: (path as NSString).deletingLastPathComponent)
        #expect(daemonEntries == ["network-hint.json"])
    }

    @Test func resolvesDefaultStateDirWithRustPrecedence() {
        #expect(
            NetworkStatusStore.defaultStateDir(
                env: ["CC_MOSS_STATE_DIR": "/tmp/custom-moss", "XDG_STATE_HOME": "/tmp/xdg"],
                homeDir: "/Users/example"
            ) == "/tmp/custom-moss"
        )
        #expect(
            NetworkStatusStore.defaultStateDir(
                env: ["XDG_STATE_HOME": "/tmp/xdg"],
                homeDir: "/Users/example"
            ) == "/tmp/xdg/cc-moss"
        )
        #expect(
            NetworkStatusStore.defaultStateDir(
                env: [:],
                homeDir: "/Users/example"
            ) == "/Users/example/.local/state/cc-moss"
        )
    }

    @Test func stateChangeWatchesNetworkStatusButIgnoresAppHintWrites() {
        let dir = "/Users/example/.local/state/cc-moss"
        #expect(StateChange.scope("\(dir)/daemon/network-status.json", in: dir) == .networkStatus)
        #expect(StateChange.matters("\(dir)/daemon/network-status.json", in: dir))
        #expect(StateChange.scope("\(dir)/daemon/network-hint.json", in: dir).isEmpty)
        #expect(!StateChange.matters("\(dir)/daemon/network-hint.json", in: dir))
    }

    @Test func mossStatusAndHostCardSuppressFalseLoginAndStaleErrorsWhenHibernating() throws {
        let loginBlocked = MossStatus(
            enabled: true,
            running: true,
            daemonRunning: true,
            activity: .blocked,
            blocked: MossBlocked(kind: .login, since: nil),
            backend: .agy,
            mode: .host,
            kube: MossKubeStatus(
                slackEnabled: true,
                slackConnected: false,
                slackWorkspace: "Acme",
                slackError: "dial tcp: no such host"
            )
        )

        // Online: normal login prompt is shown.
        #expect(!loginBlocked.shouldSuppressBlockedBanner(networkStatus: .online))
        #expect(loginBlocked.effectiveProblem(networkStatus: .online, lang: .en)?.contains("Sign in") == true)

        // Offline hibernating: login banner suppressed; calm amber banner & hero shown.
        let offline = NetworkStatus(phase: .offlineHibernating)
        #expect(loginBlocked.shouldSuppressBlockedBanner(networkStatus: offline))
        #expect(loginBlocked.effectiveProblem(networkStatus: offline, lang: .zh) == "网络离线 · 已自动休眠待命，联网后自动恢复")
        #expect(loginBlocked.effectiveActivityLine(networkStatus: offline, lang: .en) == "Offline · hibernating until network returns")

        let offlineCard = MossHostCard.make(
            status: loginBlocked,
            liveSessions: 2,
            busySessions: 0,
            networkStatus: offline,
            lang: .zh
        )
        #expect(offlineCard.tone == .warn)
        #expect(!offlineCard.breathing)
        #expect(offlineCard.headline == "网络离线 · 已休眠")
        #expect(offlineCard.detail == "网络离线 · 已自动休眠待命，联网后自动恢复")
        let offlineBanner = try #require(offlineCard.networkBanner)
        #expect(offlineBanner.phase == .offlineHibernating)
        #expect(offlineBanner.tone == .warn)
        #expect(offlineBanner.icon == "wifi.slash")
        let slackOffline = try #require(offlineCard.signals.first { $0.id == "slack" })
        #expect(slackOffline.summary == "离线休眠待命中")

        // Recovering: calm blue/busy banner & recovering copy shown.
        let recovering = NetworkStatus(phase: .recovering)
        let recoveringCard = MossHostCard.make(
            status: loginBlocked,
            liveSessions: 2,
            busySessions: 0,
            networkStatus: recovering,
            lang: .en
        )
        #expect(recoveringCard.tone == .busy)
        #expect(recoveringCard.breathing)
        #expect(recoveringCard.headline == "Back online · recovering")
        #expect(recoveringCard.detail == "Back online · running recovery…")
        let recoveringBanner = try #require(recoveringCard.networkBanner)
        #expect(recoveringBanner.phase == .recovering)
        #expect(recoveringBanner.tone == .busy)
        let slackRecovering = try #require(recoveringCard.signals.first { $0.id == "slack" })
        #expect(slackRecovering.trailing == "Recovering")
    }

    @Test func freezeWindowEnforcesOfflineRecoveringAndFiveSecondPostRecoveryCooldown() throws {
        let baseMs: Int64 = 1_797_476_800_000
        let atBase = Date(timeIntervalSince1970: Double(baseMs) / 1000.0)

        // 1. Offline hibernating is always frozen regardless of timestamp.
        let offline = NetworkStatus(phase: .offlineHibernating)
        #expect(offline.isInteractionFrozen(now: atBase))
        #expect(offline.freezeReason(now: atBase) == .offlineHibernating)
        #expect(offline.remainingFreezeCooldown(now: atBase) == nil)
        #expect(offline.freezeHint(now: atBase, lang: .zh) == "网络离线 · 操作已冻结，联网后自动恢复")
        #expect(offline.freezeHint(now: atBase, lang: .en) == "Offline · actions frozen until network returns")
        #expect(offline.capsuleLabel(now: atBase, lang: .zh) == "离线 · 已休眠")
        #expect(offline.capsuleLabel(now: atBase, lang: .en) == "Offline")

        // 2. Recovering is always frozen.
        let recovering = NetworkStatus(phase: .recovering)
        #expect(recovering.isInteractionFrozen(now: atBase))
        #expect(recovering.freezeReason(now: atBase) == .recovering)
        #expect(recovering.remainingFreezeCooldown(now: atBase) == nil)
        #expect(recovering.freezeHint(now: atBase, lang: .zh) == "网络恢复自愈中 · 操作暂时冻结")
        #expect(recovering.freezeHint(now: atBase, lang: .en) == "Recovering after outage · actions temporarily frozen")
        #expect(recovering.capsuleLabel(now: atBase, lang: .zh) == "恢复中")
        #expect(recovering.capsuleLabel(now: atBase, lang: .en) == "Recovering")

        // 3. Online with recent last_recovery_at_ms stays frozen for 5 seconds.
        let justRecovered = NetworkStatus(phase: .online, lastRecoveryAtMs: baseMs)
        let at2s = Date(timeIntervalSince1970: Double(baseMs + 2_000) / 1000.0)
        let at4999ms = Date(timeIntervalSince1970: Double(baseMs + 4_999) / 1000.0)
        let at5s = Date(timeIntervalSince1970: Double(baseMs + 5_000) / 1000.0)
        let at10s = Date(timeIntervalSince1970: Double(baseMs + 10_000) / 1000.0)

        #expect(justRecovered.isInteractionFrozen(now: atBase))
        #expect(justRecovered.freezeReason(now: atBase) == .postRecoveryCooldown)
        #expect(justRecovered.isInteractionFrozen(now: at2s))
        #expect(justRecovered.freezeReason(now: at2s) == .postRecoveryCooldown)
        let remaining = try #require(justRecovered.remainingFreezeCooldown(now: at2s))
        #expect(abs(remaining - 3.0) < 0.01)
        #expect(justRecovered.freezeHint(now: at2s, lang: .zh) == "网络刚恢复 · 正在完成状态同步…")
        #expect(justRecovered.freezeHint(now: at2s, lang: .en) == "Just back online · finishing status sync…")
        #expect(justRecovered.capsuleLabel(now: at2s, lang: .zh) == "同步中")
        #expect(justRecovered.capsuleLabel(now: at2s, lang: .en) == "Syncing")
        #expect(justRecovered.isInteractionFrozen(now: at4999ms))

        // Post-recovery banner shows during cooldown and clears once settled.
        let settleBanner = try #require(MossHostCard.NetworkBanner.from(justRecovered, now: at2s, lang: .zh))
        #expect(settleBanner.phase == .recovering)
        #expect(settleBanner.message == "网络刚恢复 · 正在完成状态同步…")

        // 4. Online once 5s cooldown has elapsed (or with no lastRecoveryAtMs) is NOT frozen.
        #expect(!justRecovered.isInteractionFrozen(now: at5s))
        #expect(justRecovered.freezeReason(now: at5s) == nil)
        #expect(justRecovered.remainingFreezeCooldown(now: at5s) == nil)
        #expect(justRecovered.freezeHint(now: at5s, lang: .zh) == nil)
        #expect(MossHostCard.NetworkBanner.from(justRecovered, now: at5s, lang: .zh) == nil)
        #expect(!justRecovered.isInteractionFrozen(now: at10s))

        // Clock skew backward (now < lastRecoveryAtMs) never freezes indefinitely.
        let beforeRecovery = Date(timeIntervalSince1970: Double(baseMs - 1_000) / 1000.0)
        #expect(!justRecovered.isInteractionFrozen(now: beforeRecovery))

        // Plain online status with no recovery timestamp is interactive.
        #expect(!NetworkStatus.online.isInteractionFrozen(now: atBase))
        #expect(NetworkStatus.online.freezeHint(now: atBase) == nil)
    }
}
