import Foundation
import Testing
@testable import MossKit

@Suite struct MeshStatusTests {
    private func makeTempDir() throws -> String {
        let base = URL(fileURLWithPath: NSTemporaryDirectory(), isDirectory: true)
            .appendingPathComponent("cc-moss-mesh-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
        return base.path
    }

    @Test func decodesFullDaemonRuntimeStatusPayloadAcrossAllPeerStates() throws {
        let json = """
        {
          "schema": 1,
          "device_id": "host-local",
          "role": "sed",
          "listen_addr": "127.0.0.1:17421",
          "allow_cross_zone_relay": false,
          "local_node_state": "ready",
          "uds_active": true,
          "updated_at_ms": 1797761379351,
          "peers": [
            {
              "peer": "host-alpha",
              "zone": "home",
              "state": "ws_connected",
              "peer_node_state": "ready",
              "rtt_ms": 12,
              "rtt_history_ms": [10, 12, 14],
              "hop_count": 1,
              "last_seen_ms": 1797761379351,
              "outbox_depth": 0
            },
            {
              "peer": "host-beta",
              "zone": "office",
              "state": "standby",
              "peer_node_state": "ready",
              "rtt_ms": 10,
              "via_hub": "host-alpha",
              "hop_count": 2,
              "last_seen_ms": 1797759415702,
              "outbox_depth": 0
            },
            {
              "peer": "host-gamma",
              "zone": "home",
              "state": "ws_sleeping",
              "peer_node_state": "sleeping",
              "hop_count": 1,
              "outbox_depth": 2
            },
            {
              "peer": "host-delta",
              "zone": "office",
              "state": "ws_reconnecting",
              "peer_node_state": "ready",
              "last_error": "connection reset",
              "outbox_depth": 1
            },
            {
              "peer": "host-epsilon",
              "state": "ssh_only",
              "peer_node_state": "ready",
              "rtt_ms": 0,
              "outbox_depth": 0
            }
          ],
          "routes": [
            {
              "device_id": "host-alpha",
              "zone": "home",
              "hop_count": 1,
              "node_state": "ready",
              "rtt_ms": 12
            }
          ]
        }
        """

        let status = try #require(MeshRuntimeStatus.decode(Data(json.utf8)))
        #expect(status.schema == 1)
        #expect(status.deviceId == "host-local")
        #expect(status.role == "sed")
        #expect(status.listenAddr == "127.0.0.1:17421")
        #expect(status.allowCrossZoneRelay == false)
        #expect(status.localNodeState == "ready")
        #expect(status.udsActive == true)
        #expect(status.updatedAtMs == 1797761379351)
        #expect(status.hasPeers == true)
        #expect(status.peers.count == 5)

        #expect(status.peers[0].peer == "host-alpha")
        #expect(status.peers[0].zone == "home")
        #expect(status.peers[0].state == .wsConnected)
        #expect(status.peers[0].rttMs == 12)
        #expect(status.peers[0].hopCount == 1)
        #expect(status.peers[0].outboxDepth == 0)

        #expect(status.peers[1].peer == "host-beta")
        #expect(status.peers[1].state == .standby)
        #expect(status.peers[1].viaHub == "host-alpha")
        #expect(status.peers[1].hopCount == 2)
        #expect(status.peers[1].rttMs == 10)

        #expect(status.peers[2].state == .wsSleeping)
        #expect(status.peers[2].rttMs == nil)
        #expect(status.peers[2].outboxDepth == 2)

        #expect(status.peers[3].state == .wsReconnecting)
        #expect(status.peers[3].lastError == "connection reset")
        #expect(status.peers[3].outboxDepth == 1)

        #expect(status.peers[4].state == .sshOnly)
        #expect(status.peers[4].zone == nil)
        #expect(status.peers[4].rttMs == 0)
    }

    @Test func toleratesMissingOptionalFieldsExtraKeysAndUnknownPeerStates() throws {
        let minimalJSON = """
        {
          "peers": [
            { "peer": "host-a", "state": "ws_connected" },
            { "peer": "host-b", "state": "future_quic", "extra_field": 123, "outbox_depth": -4, "rtt_ms": -1 },
            { "peer": "   ", "state": "ws_connected" },
            { "peer": "host-c" }
          ],
          "future_top_level": { "nested": true }
        }
        """

        let status = try #require(MeshRuntimeStatus.decode(Data(minimalJSON.utf8)))
        #expect(status.schema == 1)
        #expect(status.deviceId == "")
        #expect(status.peers.count == 3)
        #expect(status.peers[0].state == .wsConnected)
        #expect(status.peers[0].outboxDepth == 0)
        #expect(status.peers[1].state == .unknown("future_quic"))
        #expect(status.peers[1].outboxDepth == 0)
        #expect(status.peers[1].rttMs == nil)
        #expect(status.peers[2].peer == "host-c")
        #expect(status.peers[2].state == .sshOnly)
    }

    @Test func emptyPeersDecodesCleanlyWithNoSummaryAndMalformedPayloadsFailSoft() throws {
        let emptyJSON = """
        {
          "schema": 1,
          "device_id": "host-solo",
          "role": "sed",
          "allow_cross_zone_relay": false,
          "local_node_state": "ready",
          "uds_active": false,
          "updated_at_ms": 1797761379351,
          "peers": []
        }
        """
        let empty = try #require(MeshRuntimeStatus.decode(Data(emptyJSON.utf8)))
        #expect(!empty.hasPeers)
        #expect(empty.summary(lang: .en) == nil)
        #expect(empty.summary(lang: .zh) == nil)

        for invalid in [
            "",
            "{not valid json",
            "[]",
            #"{"schema":0,"peers":[]}"#,
            #"{"schema":99,"peers":[{"peer":"host-a","state":"ws_connected"}]}"#,
        ] {
            #expect(MeshRuntimeStatus.decode(Data(invalid.utf8)) == nil)
        }
    }

    @Test func summaryLabelAndToneCoverHealthyStandbyReconnectingOutboxAndNeutralStates() throws {
        // 1. Connected + Standby (green / ok)
        let mixed = MeshRuntimeStatus(peers: [
            MeshPeerRuntimeStatus(peer: "host-a", state: .wsConnected, rttMs: 12),
            MeshPeerRuntimeStatus(peer: "host-b", state: .wsConnected, rttMs: 14),
            MeshPeerRuntimeStatus(peer: "host-c", state: .standby, rttMs: 10),
        ])
        let mixedZH = try #require(mixed.summary(lang: .zh))
        let mixedEN = try #require(mixed.summary(lang: .en))
        #expect(mixedZH.tone == .ok)
        #expect(mixedZH.connected == 2)
        #expect(mixedZH.standby == 1)
        #expect(mixedZH.outboxDepth == 0)
        #expect(mixedZH.label == "互联 · 2 直连 · 1 热备")
        #expect(mixedEN.label == "Mesh · 2 direct · 1 standby")

        // 2. Connected only (green / ok)
        let connectedOnly = MeshRuntimeStatus(peers: [
            MeshPeerRuntimeStatus(peer: "host-a", state: .wsConnected, rttMs: 8),
            MeshPeerRuntimeStatus(peer: "host-b", state: .wsConnected, rttMs: 11),
        ])
        #expect(connectedOnly.summary(lang: .zh)?.tone == .ok)
        #expect(connectedOnly.summary(lang: .zh)?.label == "互联 · 2 台直连")
        #expect(connectedOnly.summary(lang: .en)?.label == "Mesh · 2 connected")

        // 3. Standby only (green / ok)
        let standbyOnly = MeshRuntimeStatus(peers: [
            MeshPeerRuntimeStatus(peer: "host-c", state: .standby, rttMs: 9),
        ])
        #expect(standbyOnly.summary(lang: .zh)?.tone == .ok)
        #expect(standbyOnly.summary(lang: .zh)?.label == "互联 · 1 热备")
        #expect(standbyOnly.summary(lang: .en)?.label == "Mesh · 1 standby")

        // 4. Reconnecting only (amber / warn)
        let reconnectingOnly = MeshRuntimeStatus(peers: [
            MeshPeerRuntimeStatus(peer: "host-d", state: .wsReconnecting),
        ])
        #expect(reconnectingOnly.summary(lang: .zh)?.tone == .warn)
        #expect(reconnectingOnly.summary(lang: .zh)?.label == "互联 · 1 重连中")
        #expect(reconnectingOnly.summary(lang: .en)?.label == "Mesh · 1 reconnecting")

        // 5. Connected + Reconnecting (amber / warn)
        let connectedAndReconnecting = MeshRuntimeStatus(peers: [
            MeshPeerRuntimeStatus(peer: "host-a", state: .wsConnected, rttMs: 12),
            MeshPeerRuntimeStatus(peer: "host-b", state: .wsConnected, rttMs: 15),
            MeshPeerRuntimeStatus(peer: "host-d", state: .wsReconnecting),
        ])
        #expect(connectedAndReconnecting.summary(lang: .zh)?.tone == .warn)
        #expect(connectedAndReconnecting.summary(lang: .zh)?.label == "互联 · 2 直连 · 1 重连中")
        #expect(connectedAndReconnecting.summary(lang: .en)?.label == "Mesh · 2 direct · 1 reconnecting")

        // 6. Pending outbox flips healthy links to amber and appends queued count
        let queued = MeshRuntimeStatus(peers: [
            MeshPeerRuntimeStatus(peer: "host-a", state: .wsConnected, rttMs: 12, outboxDepth: 2),
            MeshPeerRuntimeStatus(peer: "host-b", state: .standby, rttMs: 10, outboxDepth: 1),
        ])
        let queuedZH = try #require(queued.summary(lang: .zh))
        let queuedEN = try #require(queued.summary(lang: .en))
        #expect(queuedZH.tone == .warn)
        #expect(queuedZH.outboxDepth == 3)
        #expect(queuedZH.label == "互联 · 1 直连 · 1 热备 · 3 待发")
        #expect(queuedEN.label == "Mesh · 1 direct · 1 standby · 3 queued")

        // 7. Connected-only with outbox
        let connectedQueued = MeshRuntimeStatus(peers: [
            MeshPeerRuntimeStatus(peer: "host-a", state: .wsConnected, outboxDepth: 3),
        ])
        #expect(connectedQueued.summary(lang: .zh)?.tone == .warn)
        #expect(connectedQueued.summary(lang: .zh)?.label == "互联 · 1 台直连 · 3 待发")
        #expect(connectedQueued.summary(lang: .en)?.label == "Mesh · 1 connected · 3 queued")

        // 8. Sleeping only (neutral) vs Sleeping with outbox (warn)
        let sleeping = MeshRuntimeStatus(peers: [
            MeshPeerRuntimeStatus(peer: "host-e", state: .wsSleeping),
            MeshPeerRuntimeStatus(peer: "host-f", state: .wsSleeping),
        ])
        #expect(sleeping.summary(lang: .zh)?.tone == .neutral)
        #expect(sleeping.summary(lang: .zh)?.label == "互联 · 2 休眠")
        #expect(sleeping.summary(lang: .en)?.label == "Mesh · 2 sleeping")

        let sleepingQueued = MeshRuntimeStatus(peers: [
            MeshPeerRuntimeStatus(peer: "host-e", state: .wsSleeping, outboxDepth: 2),
        ])
        #expect(sleepingQueued.summary(lang: .zh)?.tone == .warn)
        #expect(sleepingQueued.summary(lang: .zh)?.label == "互联 · 1 休眠 · 2 待发")
        #expect(sleepingQueued.summary(lang: .en)?.label == "Mesh · 1 sleeping · 2 queued")

        // 9. SSH-only (neutral)
        let sshOnly = MeshRuntimeStatus(peers: [
            MeshPeerRuntimeStatus(peer: "host-g", state: .sshOnly),
            MeshPeerRuntimeStatus(peer: "host-h", state: .sshOnly),
        ])
        #expect(sshOnly.summary(lang: .zh)?.tone == .neutral)
        #expect(sshOnly.summary(lang: .zh)?.label == "互联 · 2 SSH")
        #expect(sshOnly.summary(lang: .en)?.label == "Mesh · 2 SSH")

        // 10. Unknown state fallback (neutral)
        let unknown = MeshRuntimeStatus(peers: [
            MeshPeerRuntimeStatus(peer: "host-x", state: .unknown("custom")),
        ])
        #expect(unknown.summary(lang: .zh)?.tone == .neutral)
        #expect(unknown.summary(lang: .zh)?.label == "互联 · 1 台节点")
        #expect(unknown.summary(lang: .en)?.label == "Mesh · 1 peer")
    }

    @Test func tooltipAndAccessibilityFormatPeerNamesStatesRttAndOutbox() throws {
        let status = MeshRuntimeStatus(peers: [
            MeshPeerRuntimeStatus(peer: "host-a", state: .wsConnected, rttMs: 12),
            MeshPeerRuntimeStatus(peer: "host-b", state: .wsConnected, rttMs: 14),
            MeshPeerRuntimeStatus(peer: "host-c", state: .standby, rttMs: 10),
        ])

        let zh = try #require(status.summary(lang: .zh))
        #expect(zh.tooltip == "host-a (直连 12ms) · host-b (直连 14ms) · host-c (热备 10ms)")
        #expect(zh.accessibilityLabel == "互联 · 2 直连 · 1 热备，host-a (直连 12ms) · host-b (直连 14ms) · host-c (热备 10ms)")

        let en = try #require(status.summary(lang: .en))
        #expect(en.tooltip == "host-a (direct 12ms) · host-b (direct 14ms) · host-c (standby 10ms)")
        #expect(en.accessibilityLabel == "Mesh · 2 direct · 1 standby. host-a (direct 12ms) · host-b (direct 14ms) · host-c (standby 10ms)")

        let mixed = MeshRuntimeStatus(peers: [
            MeshPeerRuntimeStatus(peer: "host-a", state: .wsConnected, rttMs: 18, outboxDepth: 1),
            MeshPeerRuntimeStatus(peer: "host-d", state: .wsReconnecting, rttMs: nil, outboxDepth: 2),
            MeshPeerRuntimeStatus(peer: "host-e", state: .sshOnly, rttMs: nil, outboxDepth: 0),
        ])
        #expect(
            mixed.summary(lang: .zh)?.tooltip
                == "host-a (直连 18ms，1 待发) · host-d (重连中，2 待发) · host-e (SSH)"
        )
        #expect(
            mixed.summary(lang: .en)?.tooltip
                == "host-a (direct 18ms, 1 queued) · host-d (reconnecting, 2 queued) · host-e (SSH)"
        )
    }

    @Test func storeReadsWithStampGatingFailSoftAndRefusesSymlinks() throws {
        let dir = try makeTempDir()
        defer { try? FileManager.default.removeItem(atPath: dir) }

        // Missing file -> nil / .missing
        #expect(MeshStatusStore.read(stateDir: dir) == nil)
        #expect(MeshStatusStore.readIfChanged(stateDir: dir, previousStamp: nil) == .missing)

        let filePath = MeshStatusStore.path(stateDir: dir)
        let meshDir = (filePath as NSString).deletingLastPathComponent
        try FileManager.default.createDirectory(atPath: meshDir, withIntermediateDirectories: true)

        // Write valid JSON
        let payload1 = #"{"schema":1,"device_id":"host-local","role":"sed","peers":[{"peer":"host-a","state":"ws_connected","rtt_ms":12,"outbox_depth":0}]}"#
        try Data(payload1.utf8).write(to: URL(fileURLWithPath: filePath))

        let first = MeshStatusStore.readIfChanged(stateDir: dir, previousStamp: nil)
        guard case let .loaded(status1, stamp1) = first else {
            Issue.record("Expected .loaded on first read, got \(first)")
            return
        }
        #expect(status1?.peers.count == 1)
        #expect(status1?.peers.first?.peer == "host-a")

        // Unchanged file skips decode via stamp match
        #expect(MeshStatusStore.readIfChanged(stateDir: dir, previousStamp: stamp1) == .unchanged)

        // Atomic replace with updated content changes inode/size -> reloads cleanly
        let payload2 = #"{"schema":1,"device_id":"host-local","role":"sed","peers":[{"peer":"host-a","state":"ws_reconnecting","outbox_depth":3}]}"#
        let tmpPath = (meshDir as NSString).appendingPathComponent(".runtime-status.tmp")
        try Data(payload2.utf8).write(to: URL(fileURLWithPath: tmpPath))
        try FileManager.default.removeItem(atPath: filePath)
        try FileManager.default.moveItem(atPath: tmpPath, toPath: filePath)

        let second = MeshStatusStore.readIfChanged(stateDir: dir, previousStamp: stamp1)
        guard case let .loaded(status2, stamp2) = second else {
            Issue.record("Expected .loaded after atomic replace, got \(second)")
            return
        }
        #expect(status2?.peers.first?.state == .wsReconnecting)
        #expect(status2?.peers.first?.outboxDepth == 3)

        // Malformed file fails soft to nil while recording stamp
        let corruptTmp = (meshDir as NSString).appendingPathComponent(".corrupt.tmp")
        try Data("{corrupt".utf8).write(to: URL(fileURLWithPath: corruptTmp))
        try FileManager.default.removeItem(atPath: filePath)
        try FileManager.default.moveItem(atPath: corruptTmp, toPath: filePath)
        let third = MeshStatusStore.readIfChanged(stateDir: dir, previousStamp: stamp2)
        guard case let .loaded(status3, _) = third else {
            Issue.record("Expected .loaded(nil, ...) for corrupt JSON, got \(third)")
            return
        }
        #expect(status3 == nil)

        // Symlink refused by O_NOFOLLOW -> .missing
        let external = (dir as NSString).appendingPathComponent("real.json")
        try Data(payload1.utf8).write(to: URL(fileURLWithPath: external))
        try FileManager.default.removeItem(atPath: filePath)
        try FileManager.default.createSymbolicLink(atPath: filePath, withDestinationPath: external)
        #expect(MeshStatusStore.readIfChanged(stateDir: dir, previousStamp: nil) == .missing)
        #expect(MeshStatusStore.read(stateDir: dir) == nil)
    }

    @Test func stateChangeWatchesRuntimeStatusAndIgnoresOtherMeshFiles() {
        let dir = "/Users/example/.local/state/cc-moss"
        #expect(StateChange.scope("\(dir)/mesh/runtime-status.json", in: dir) == .meshStatus)
        #expect(StateChange.matters("\(dir)/mesh/runtime-status.json", in: dir))
        #expect(StateChange.polledFiles(in: dir).contains("\(dir)/mesh/runtime-status.json"))
        #expect(StateChange.polledScope(for: "\(dir)/mesh/runtime-status.json", in: dir) == .meshStatus)
        #expect(StateChange.Scope.all.contains(.meshStatus))

        // Socket, PSK store, and atomic temp files never trigger spurious reloads
        #expect(StateChange.scope("\(dir)/mesh/mesh.sock", in: dir).isEmpty)
        #expect(StateChange.scope("\(dir)/mesh/psks.json", in: dir).isEmpty)
        #expect(StateChange.scope("\(dir)/mesh/.runtime-status.json.tmp.123", in: dir).isEmpty)
    }

    @Test func networkHintStateMachinePreservesSleepingAcrossLidCloseWifiDropAndDarkWake() {
        var sm = NetworkHintStateMachine(isOnline: true, activeInterface: .wifi, powerState: .awake)
        let t0 = Date(timeIntervalSince1970: 1_800_000_000)

        // 1. Clamshell lid-close marks sleeping synchronously.
        let sleepHint = sm.markWillSleep(now: t0)
        #expect(sleepHint.powerState == .sleeping)
        #expect(sm.powerState == .sleeping)

        // 2. Wi-Fi teardown 1.6s later MUST preserve `.sleeping` (no false wake bounce).
        let (dropHint, dropChanged) = sm.applyPath(online: false, interface: .none, now: t0.addingTimeInterval(1.6))
        #expect(dropChanged)
        #expect(!dropHint.online)
        #expect(dropHint.interface == .none)
        #expect(dropHint.powerState == .sleeping)
        #expect(sm.powerState == .sleeping)

        // 3. Brief DarkWake network regain still preserves `.sleeping` until real macOS wake.
        let (darkWakeHint, darkChanged) = sm.applyPath(online: true, interface: .wifi, now: t0.addingTimeInterval(600))
        #expect(darkChanged)
        #expect(darkWakeHint.online)
        #expect(darkWakeHint.powerState == .sleeping)

        // 4. Real wake clears `.sleeping` -> `.awake`.
        let (wakeHint, wakeChanged) = sm.markWake(online: true, interface: .wifi, now: t0.addingTimeInterval(610))
        #expect(!wakeChanged)
        #expect(wakeHint.online)
        #expect(wakeHint.interface == .wifi)
        #expect(wakeHint.powerState == .awake)
        #expect(sm.powerState == .awake)
    }
}
