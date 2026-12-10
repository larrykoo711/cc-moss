import Foundation
import Testing
@testable import MossKit

private actor HostCheckRecordingRunner: CommandRunner {
    private let reply: CommandResult
    private(set) var lastArguments: [String] = []
    private(set) var lastTimeout: Double = 0

    init(stdout: String, status: Int32 = 0, stderr: String = "") {
        self.reply = CommandResult(status: status, stdout: Data(stdout.utf8), stderr: stderr)
    }

    func run(_ executable: String, _ arguments: [String], timeout: Double) async throws -> CommandResult {
        lastArguments = arguments
        lastTimeout = timeout
        return reply
    }

    func run(_ executable: String, _ arguments: [String], stdin: Data?, timeout: Double) async throws -> CommandResult {
        try await run(executable, arguments, timeout: timeout)
    }
}

private actor HostCheckThrowingRunner: CommandRunner {
    private let error: Error

    init(error: Error) {
        self.error = error
    }

    func run(_ executable: String, _ arguments: [String], timeout: Double) async throws -> CommandResult {
        throw error
    }

    func run(_ executable: String, _ arguments: [String], stdin: Data?, timeout: Double) async throws -> CommandResult {
        throw error
    }
}

@Suite struct HostReadinessTests {
    @Test func decodesFullHostCheckPayload() throws {
        let json = """
        {
          "schema": 1,
          "mode": "host",
          "prevent_sleep": true,
          "caffeinate_active": true,
          "auto_restore_on_boot": true,
          "auto_restore_limit": 8,
          "tune_command": "sudo pmset -a sleep 0 autorestart 1 womp 1",
          "last_boot_recovery": {
            "at": "2026-12-01T08:30:00Z",
            "attempted": 4,
            "restored": 3,
            "failed": 1
          },
          "checks": [
            {"id": "power", "status": "ok", "summary": "Awake while daemon runs", "detail": "caffeinate pid 1234"},
            {"id": "filevault_autologin", "status": "warn", "summary": "FileVault enabled", "detail": "Unlock once after reboot."},
            {"id": "full_disk_access", "status": "ok", "summary": "Allowed"},
            {"id": "documents_access", "status": "unknown", "summary": "Not checked"}
          ]
        }
        """
        let r = try HostReadiness.decode(Data(json.utf8))
        #expect(r.schema == 1)
        #expect(r.mode == .host)
        #expect(r.preventSleep)
        #expect(r.caffeinateActive)
        #expect(r.autoRestoreOnBoot)
        #expect(r.autoRestoreLimit == 8)
        #expect(r.tuneCommand == "sudo pmset -a sleep 0 autorestart 1 womp 1")
        #expect(r.lastBootRecovery?.attempted == 4)
        #expect(r.lastBootRecovery?.restored == 3)
        #expect(r.lastBootRecovery?.failed == 1)
        #expect(r.lastBootRecovery?.at != nil)
        #expect(r.checks.count == 4)
        #expect(r.checks[0].id == "power")
        #expect(r.checks[0].status == .ok)
        #expect(r.checks[0].detail == "caffeinate pid 1234")
        #expect(r.checks[1].status == .warn)
        #expect(r.checks[3].status == .unknown)
    }

    @Test func decodesMinimalStewardPayloadAndUnknownCheckStatus() throws {
        let json = """
        {
          "schema": 1,
          "mode": "steward",
          "prevent_sleep": false,
          "caffeinate_active": false,
          "auto_restore_on_boot": false,
          "auto_restore_limit": 0,
          "tune_command": "",
          "checks": [
            {"id": "future_check", "status": "future_value", "summary": "Pending"}
          ]
        }
        """
        let r = try HostReadiness.decode(Data(json.utf8))
        #expect(r.mode == .steward)
        #expect(!r.preventSleep)
        #expect(!r.autoRestoreOnBoot)
        #expect(r.lastBootRecovery == nil)
        #expect(r.checks.count == 1)
        #expect(r.checks[0].status == .unknown)
    }

    @Test func rejectsNewerSchema() {
        let json = #"{"schema": 2, "mode": "host"}"#
        #expect(throws: MossClient.Failure.newerSchema(2)) {
            _ = try HostReadiness.decode(Data(json.utf8))
        }
    }

    @Test func clientHostCheckCallsExpectedCLIArguments() async throws {
        let json = """
        {
          "schema": 1,
          "mode": "host",
          "prevent_sleep": true,
          "caffeinate_active": false,
          "auto_restore_on_boot": false,
          "auto_restore_limit": 5,
          "tune_command": "sudo pmset -a sleep 0",
          "checks": []
        }
        """
        let runner = HostCheckRecordingRunner(stdout: json)
        let client = MossClient(executable: "/usr/local/bin/cc-moss", runner: runner)
        let readiness = try await client.hostCheck()
        #expect(readiness.mode == .host)
        #expect(readiness.preventSleep)
        #expect(await runner.lastArguments == ["host", "check", "--json"])
        #expect(await runner.lastTimeout == 30)
    }

    @Test func fullDiskAccessProbeHandlesReadableMissingAndDenied() throws {
        let fm = FileManager.default
        let base = fm.temporaryDirectory.appendingPathComponent("cc-moss-fda-\(UUID().uuidString)")
        try fm.createDirectory(at: base, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: base) }

        // Missing Library/Safari -> .unknown
        #expect(FullDiskAccess.status(home: base.path, fileManager: fm) == .unknown)

        // Readable Library/Safari -> .allowed
        let safari = base.appendingPathComponent("Library/Safari")
        try fm.createDirectory(at: safari, withIntermediateDirectories: true)
        #expect(FullDiskAccess.status(home: base.path, fileManager: fm) == .allowed)

        // Unreadable Library/Safari -> .denied (skip assertion if running as root)
        if geteuid() != 0 {
            try fm.setAttributes([.posixPermissions: 0o000], ofItemAtPath: safari.path)
            defer { try? fm.setAttributes([.posixPermissions: 0o755], ofItemAtPath: safari.path) }
            #expect(FullDiskAccess.status(home: base.path, fileManager: fm) == .denied)
        }
    }

    @Test func fullDiskAccessStatusAsyncRunsOffMainThreadAndBoundsStalls() async throws {
        let fm = FileManager.default
        let base = fm.temporaryDirectory.appendingPathComponent("cc-moss-fda-async-\(UUID().uuidString)")
        try fm.createDirectory(at: base, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: base) }

        #expect(await FullDiskAccess.statusAsync(home: base.path, timeout: 5.0) == .unknown)

        let safari = base.appendingPathComponent("Library/Safari")
        try fm.createDirectory(at: safari, withIntermediateDirectories: true)
        #expect(await FullDiskAccess.statusAsync(home: base.path, timeout: 5.0) == .allowed)

        // Probe executes off the main thread even when awaited from @MainActor.
        let ranOffMain = await Task { @MainActor in
            final class Box: @unchecked Sendable { var value = false }
            let box = Box()
            let grant = await FullDiskAccess.statusAsync(timeout: 5.0) {
                box.value = !Thread.isMainThread
                return .allowed
            }
            return box.value && grant == .allowed
        }.value
        #expect(ranOffMain)

        // Stalled TCC probe times out cleanly to `.denied` while the probe is still blocked.
        let releaseProbe = DispatchSemaphore(value: 0)
        defer { releaseProbe.signal() }
        let stalled = await FullDiskAccess.statusAsync(timeout: 0.12) {
            _ = releaseProbe.wait(timeout: .now() + 5)
            return .allowed
        }
        #expect(stalled == .denied)
    }

    @Test func hostModeGateBlocksWhenMandatoryChecksFailAndAllowsWhenOptionalChecksWarn() {
        let readyWithOptionalWarns = HostReadiness(
            mode: .steward,
            preventSleep: false,
            autoRestoreOnBoot: false,
            tuneCommand: "sudo pmset -a sleep 0 autorestart 1 womp 1",
            checks: [
                .init(id: "power", status: .warn, summary: "2 pmset flags differ", detail: "autorestart=unset; run cc-moss host tune --print"),
                .init(id: "keep_awake", status: .warn, summary: "host.prevent_sleep is off", detail: "cc-moss config set host.prevent_sleep true"),
                .init(id: "daemon_launchd", status: .ok, summary: "LaunchAgent running", detail: "pid 123, version 0.4.0"),
                .init(id: "filevault_autologin", status: .warn, summary: "FileVault is On", detail: "FileVault=On, autoLoginUser=unset"),
                .init(id: "full_disk_access", status: .ok, summary: "Allowed", detail: "~/Library/Safari is readable"),
                .init(id: "documents_access", status: .ok, summary: "~/Documents granted"),
                .init(id: "agents", status: .ok, summary: "PATH 中已找到 claude, agy, tmux", detail: "claude=/Users/demo/.local/bin/claude, agy=/opt/homebrew/bin/agy, tmux=/opt/homebrew/bin/tmux"),
            ]
        )

        let readySlack = SlackStatus(
            connected: true,
            workspaceName: "demo-workspace",
            ownerUserId: "U0123456789"
        )

        // All 4 mandatory checks pass -> gate is ready even though power & filevault warn.
        let gateOk = HostModeGate.evaluate(
            readiness: readyWithOptionalWarns,
            liveFullDiskAccess: .allowed,
            slackStatus: readySlack,
            lang: .zh
        )
        #expect(gateOk.isReady)
        #expect(gateOk.requirements.count == 4)
        #expect(gateOk.missingRequirements.isEmpty)
        #expect(gateOk.footerSummary(lang: .zh) == "已全部就绪，可以开启")
        #expect(gateOk.footerSummary(lang: .en) == "All set, ready to turn on")
        #expect(gateOk.advisories.count == 2)
        #expect(gateOk.advisories.first(where: { $0.id == "power" })?.powerCommand == "sudo pmset -a sleep 0 autorestart 1 womp 1")
        #expect(gateOk.requirements.first(where: { $0.id == .codingAssistant })?.statusText == "Claude Code、Antigravity")
        #expect(gateOk.requirements.first(where: { $0.id == .slackConnected })?.statusText == "demo-workspace")

        // Missing Full Disk Access -> blocked.
        var noFda = readyWithOptionalWarns
        noFda.checks = noFda.checks.map { $0.id == "full_disk_access" ? .init(id: "full_disk_access", status: .warn, summary: "denied") : $0 }
        let gateNoFda = HostModeGate.evaluate(
            readiness: noFda,
            liveFullDiskAccess: .denied,
            slackStatus: readySlack,
            lang: .zh
        )
        #expect(!gateNoFda.isReady)
        #expect(gateNoFda.missingRequirements.map(\.id) == [.fullDiskAccess])
        #expect(gateNoFda.footerSummary(lang: .zh) == "还有 1 项未就绪")

        // Documents blocked even when FDA ok -> blocked.
        var noDocs = readyWithOptionalWarns
        noDocs.checks = noDocs.checks.map { $0.id == "documents_access" ? .init(id: "documents_access", status: .warn, summary: "denied") : $0 }
        let gateNoDocs = HostModeGate.evaluate(
            readiness: noDocs,
            liveFullDiskAccess: .allowed,
            slackStatus: readySlack,
            lang: .en
        )
        #expect(!gateNoDocs.isReady)
        #expect(gateNoDocs.missingRequirements.map(\.id) == [.fullDiskAccess])
        #expect(gateNoDocs.footerSummary(lang: .en) == "1 item still needed")

        // Daemon stopped -> blocked.
        var noDaemon = readyWithOptionalWarns
        noDaemon.checks = noDaemon.checks.map { $0.id == "daemon_launchd" ? .init(id: "daemon_launchd", status: .warn, summary: "not running") : $0 }
        let gateNoDaemon = HostModeGate.evaluate(
            readiness: noDaemon,
            liveFullDiskAccess: .allowed,
            slackStatus: readySlack,
            lang: .en
        )
        #expect(!gateNoDaemon.isReady)
        #expect(gateNoDaemon.missingRequirements.map(\.id) == [.backgroundService])

        // No coding assistant -> blocked.
        var noAgents = readyWithOptionalWarns
        noAgents.checks = noAgents.checks.map { $0.id == "agents" ? .init(id: "agents", status: .warn, summary: "missing") : $0 }
        let gateNoAgents = HostModeGate.evaluate(
            readiness: noAgents,
            liveFullDiskAccess: .allowed,
            slackStatus: readySlack,
            lang: .en
        )
        #expect(!gateNoAgents.isReady)
        #expect(gateNoAgents.missingRequirements.map(\.id) == [.codingAssistant])

        // Fallback when hostCheck is unavailable (nil): uses live FDA + daemon + installedAgents + Slack.
        let fallbackReady = HostModeGate.evaluate(
            readiness: nil,
            liveFullDiskAccess: .allowed,
            daemonRunning: true,
            installedAgents: [.agy],
            slackStatus: SlackStatus(connected: true),
            slackOwnerUserId: "W0123456789",
            lang: .en
        )
        #expect(fallbackReady.isReady)
        #expect(fallbackReady.requirements.first(where: { $0.id == .codingAssistant })?.statusText == "Antigravity")
        #expect(fallbackReady.requirements.first(where: { $0.id == .slackConnected })?.statusText == "Connected")

        let fallbackBlocked = HostModeGate.evaluate(
            readiness: nil,
            liveFullDiskAccess: .denied,
            daemonRunning: false,
            installedAgents: [],
            slackStatus: nil,
            lang: .zh
        )
        #expect(!fallbackBlocked.isReady)
        #expect(fallbackBlocked.missingRequirements.count == 4)
        #expect(fallbackBlocked.footerSummary(lang: .zh) == "还有 4 项未就绪")
    }

    @Test func hostModeGateEnforcesMandatorySlackAndOwnerStates() {
        let base = HostReadiness(
            mode: .steward,
            checks: [
                .init(id: "daemon_launchd", status: .ok, summary: "running"),
                .init(id: "full_disk_access", status: .ok, summary: "allowed"),
                .init(id: "documents_access", status: .ok, summary: "allowed"),
                .init(id: "agents", status: .ok, summary: "claude", detail: "claude=/usr/local/bin/claude"),
            ]
        )

        // 1. Nil Slack status -> fail-closed.
        let nilSlack = HostModeGate.evaluate(readiness: base, liveFullDiskAccess: .allowed, slackStatus: nil, lang: .zh)
        #expect(!nilSlack.isReady)
        let nilReq = nilSlack.requirements.first { $0.id == .slackConnected }
        #expect(nilReq?.satisfied == false)
        #expect(nilReq?.statusText == "未连接")
        #expect(nilReq?.reason != nil)

        // 2. Disconnected even when owner is configured -> fail-closed.
        let disconnected = HostModeGate.evaluate(
            readiness: base,
            liveFullDiskAccess: .allowed,
            slackStatus: SlackStatus(connected: false, ownerUserId: "U0123456789"),
            slackOwnerUserId: "U0123456789",
            lang: .en
        )
        #expect(!disconnected.isReady)
        let disReq = disconnected.requirements.first { $0.id == .slackConnected }
        #expect(disReq?.statusText == "Not connected")

        // 3. Keychain locked -> specific unlock message.
        let locked = HostModeGate.evaluate(
            readiness: base,
            liveFullDiskAccess: .allowed,
            slackStatus: SlackStatus(connected: false, ownerUserId: "U0123456789", keychainLocked: true),
            lang: .zh
        )
        #expect(!locked.isReady)
        let lockedReq = locked.requirements.first { $0.id == .slackConnected }
        #expect(lockedReq?.statusText == "钥匙串已锁定")
        #expect(lockedReq?.reason?.contains("钥匙串") == true)

        // 4. Connected without Owner or with malformed Owner ID -> fail-closed.
        for badOwner in [nil, "", "   ", "@alice", "C0123456789"] as [String?] {
            let noOwner = HostModeGate.evaluate(
                readiness: base,
                liveFullDiskAccess: .allowed,
                slackStatus: SlackStatus(connected: true, workspaceName: "demo-ws", ownerUserId: badOwner),
                slackOwnerUserId: badOwner,
                lang: .en
            )
            #expect(!noOwner.isReady)
            let req = noOwner.requirements.first { $0.id == .slackConnected }
            #expect(req?.statusText == "Owner needed")
        }

        // 5. Connected + valid owner via slackOwnerUserId config override -> ready.
        let viaConfigOwner = HostModeGate.evaluate(
            readiness: base,
            liveFullDiskAccess: .allowed,
            slackStatus: SlackStatus(connected: true, workspaceName: "demo-ws", ownerUserId: nil),
            slackOwnerUserId: "  U0123456789  ",
            lang: .zh
        )
        #expect(viaConfigOwner.isReady)
        let okReq = viaConfigOwner.requirements.first { $0.id == .slackConnected }
        #expect(okReq?.satisfied == true)
        #expect(okReq?.statusText == "demo-ws")
        #expect(okReq?.reason == nil)
    }

    @Test func hostModeGateAllowsDeferredDaemonDuringFirstRunOnboarding() {
        let noDaemon = HostReadiness(
            mode: .steward,
            checks: [
                .init(id: "daemon_launchd", status: .warn, summary: "not running"),
                .init(id: "full_disk_access", status: .ok, summary: "allowed"),
                .init(id: "documents_access", status: .ok, summary: "allowed"),
                .init(id: "agents", status: .ok, summary: "agy", detail: "agy=/usr/local/bin/agy"),
            ]
        )
        let slack = SlackStatus(connected: true, workspaceName: "demo-ws", ownerUserId: "U0123456789")

        // Normal mode (Settings › Moss) still requires daemon running.
        let normalGate = HostModeGate.evaluate(
            readiness: noDaemon,
            liveFullDiskAccess: .allowed,
            slackStatus: slack,
            deferBackgroundService: false,
            lang: .zh
        )
        #expect(!normalGate.isReady)
        #expect(normalGate.missingRequirements.map(\.id) == [.backgroundService])

        // First-run onboarding defers daemon launch until onboarding finishes,
        // while keeping Assistant, FDA, and Slack strictly enforced.
        let deferredReady = HostModeGate.evaluate(
            readiness: noDaemon,
            liveFullDiskAccess: .allowed,
            slackStatus: slack,
            deferBackgroundService: true,
            lang: .zh
        )
        #expect(deferredReady.isReady)
        let daemonReqZh = deferredReady.requirements.first { $0.id == .backgroundService }
        #expect(daemonReqZh?.satisfied == true)
        #expect(daemonReqZh?.statusText == "完成引导后启动")

        let deferredReadyEn = HostModeGate.evaluate(
            readiness: noDaemon,
            liveFullDiskAccess: .allowed,
            slackStatus: slack,
            deferBackgroundService: true,
            lang: .en
        )
        #expect(deferredReadyEn.requirements.first { $0.id == .backgroundService }?.statusText == "Starts on finish")

        // Still fails closed if FDA or Slack is missing.
        let deferredNoSlack = HostModeGate.evaluate(
            readiness: noDaemon,
            liveFullDiskAccess: .allowed,
            slackStatus: nil,
            deferBackgroundService: true,
            lang: .en
        )
        #expect(!deferredNoSlack.isReady)
        #expect(deferredNoSlack.missingRequirements.map(\.id) == [.slackConnected])
    }

    @Test func hostReadinessPresenterHidesKeepAwakeAndEliminatesAllJargon() {
        let bannedTerms = [
            "pmset", "autorestart", "host.prevent_sleep", "LaunchAgent",
            "pid ", "version ", "FileVault", "autoLoginUser", "Safari",
            "PATH", "/Users/", "/opt/", "cc-moss host tune", "cc-moss config set",
            "sudo", "tmux", "caffeinate",
        ]

        let rawWarn = HostReadiness(
            mode: .host,
            preventSleep: true,
            tuneCommand: "sudo pmset -a sleep 0 autorestart 1 womp 1",
            checks: [
                .init(id: "power", status: .warn, summary: "2 pmset flags differ", detail: "autorestart=unset; cc-moss host tune"),
                .init(id: "keep_awake", status: .ok, summary: "caffeinate running", detail: "host.prevent_sleep=true pid 42"),
                .init(id: "daemon_launchd", status: .ok, summary: "LaunchAgent running", detail: "pid 99, version 0.4.0"),
                .init(id: "filevault_autologin", status: .warn, summary: "FileVault is On", detail: "FileVault=On, autoLoginUser=unset"),
                .init(id: "full_disk_access", status: .ok, summary: "Granted", detail: "~/Library/Safari is readable"),
                .init(id: "documents_access", status: .ok, summary: "~/Documents granted"),
                .init(id: "agents", status: .ok, summary: "PATH 中已找到 claude, agy, tmux", detail: "claude=/Users/test/claude, agy=/Users/test/agy, tmux=/opt/homebrew/bin/tmux"),
            ]
        )

        for lang in [Lang.zh, .en] {
            let visible = HostReadinessPresenter.visibleChecks(from: rawWarn, lang: lang)
            // `keep_awake` is hidden.
            #expect(!visible.contains { $0.id == "keep_awake" })
            // `power == .warn` exposes copyPowerCommand action.
            let powerRow = visible.first { $0.id == "power" }
            #expect(powerRow?.action == .copyPowerCommand("sudo pmset -a sleep 0 autorestart 1 womp 1"))

            // Agents row shows clean display names only.
            let agentsRow = visible.first { $0.id == "agents" }
            #expect(agentsRow?.statusText == (lang == .zh ? "Claude Code、Antigravity" : "Claude Code, Antigravity"))

            // Zero banned jargon anywhere in presented labels or status texts.
            let gate = HostModeGate.evaluate(readiness: rawWarn, liveFullDiskAccess: .allowed, lang: lang)
            let allVisibleStrings = visible.flatMap { [$0.label, $0.statusText] }
                + gate.requirements.flatMap { [$0.title, $0.statusText, $0.reason ?? ""] }
                + gate.advisories.map(\.text)
                + [gate.footerSummary(lang: lang)]

            for text in allVisibleStrings {
                for term in bannedTerms {
                    #expect(!text.localizedCaseInsensitiveContains(term), "Banned term '\(term)' leaked into: \(text)")
                }
            }
        }

        // When `power == .ok`, copyPowerCommand action is hidden.
        let powerOk = HostReadiness(
            mode: .host,
            tuneCommand: "sudo pmset -a sleep 0 autorestart 1 womp 1",
            checks: [.init(id: "power", status: .ok, summary: "AC Power tuned")]
        )
        let okVisible = HostReadinessPresenter.visibleChecks(from: powerOk, lang: .zh)
        #expect(okVisible.first(where: { $0.id == "power" })?.action == nil)
        #expect(okVisible.first(where: { $0.id == "power" })?.statusText == "已设为常开")
    }

    @Test func installPlanAgentReadinessDecodesLoggedInAndGuidesPreferredAgent() throws {
        let json = """
        {
          "schema": 1,
          "parts": [],
          "agents": [
            { "id": "claude", "installed": true, "path": "/usr/local/bin/claude", "logged_in": false, "ready": false },
            { "id": "agy", "installed": true, "path": "/usr/local/bin/agy", "logged_in": true, "ready": true }
          ],
          "missing_tools": []
        }
        """
        let plan = try InstallPlan.decode(Data(json.utf8))
        let claude = try #require(plan.agentStatus(for: .claude))
        let agy = try #require(plan.agentStatus(for: .agy))
        #expect(claude.installed)
        #expect(claude.needsLogin)
        #expect(!claude.isReady)
        #expect(agy.installed)
        #expect(!agy.needsLogin)
        #expect(agy.isReady)
        #expect(plan.preferredAgent == .agy)

        // Backwards compatibility: older CLI without logged_in/ready treats installed as ready.
        let legacy = InstallPlan.AgentStatus(id: "claude", installed: true, path: "/usr/local/bin/claude")
        #expect(legacy.isReady)
        #expect(!legacy.needsLogin)
    }

    @Test func fullDiskAccessResolutionPrefersDaemonCliOverAppFallback() {
        let cliOk = HostReadiness(checks: [.init(id: "full_disk_access", status: .ok, summary: "Allowed")])
        let cliWarn = HostReadiness(checks: [.init(id: "full_disk_access", status: .warn, summary: "Denied")])
        let cliUnknown = HostReadiness(checks: [.init(id: "full_disk_access", status: .unknown, summary: "Unknown")])
        let cliMissingItem = HostReadiness(checks: [.init(id: "power", status: .ok, summary: "Ready")])

        // CLI ok wins over denied GUI fallback.
        #expect(FullDiskAccess.resolve(readiness: cliOk, fallback: .denied)
            == FullDiskAccessResolution(grant: .allowed, source: .daemonCLI))
        // CLI warn wins over allowed GUI fallback.
        #expect(FullDiskAccess.resolve(readiness: cliWarn, fallback: .allowed)
            == FullDiskAccessResolution(grant: .denied, source: .daemonCLI))
        // CLI unknown / missing item / nil readiness falls back to GUI probe.
        #expect(FullDiskAccess.resolve(readiness: cliUnknown, fallback: .allowed)
            == FullDiskAccessResolution(grant: .allowed, source: .appFallback))
        #expect(FullDiskAccess.resolve(readiness: cliMissingItem, fallback: .denied)
            == FullDiskAccessResolution(grant: .denied, source: .appFallback))
        #expect(FullDiskAccess.resolve(readiness: nil, fallback: .allowed)
            == FullDiskAccessResolution(grant: .allowed, source: .appFallback))
        #expect(FullDiskAccess.resolve(readiness: nil, fallback: .unknown)
            == FullDiskAccessResolution(grant: .unknown, source: .appFallback))
    }

    @Test func probeEffectiveSkipsAppFallbackWhenCliIsDefinitiveAndFallsBackOnError() async {
        actor Counter {
            var calls = 0
            func bump() { calls += 1 }
            func value() -> Int { calls }
        }

        // 1. CLI reports ok -> returns .allowed (.daemonCLI) and skips fallback entirely.
        do {
            let counter = Counter()
            let json = #"{"schema":1,"mode":"host","checks":[{"id":"full_disk_access","status":"ok","summary":"Allowed"}]}"#
            let client = MossClient(executable: "/usr/local/bin/cc-moss", runner: HostCheckRecordingRunner(stdout: json))
            let resolved = await FullDiskAccess.probeEffective(client: client) {
                await counter.bump()
                return .denied
            }
            #expect(resolved == FullDiskAccessResolution(grant: .allowed, source: .daemonCLI))
            #expect(await counter.value() == 0)
        }

        // 2. CLI reports warn -> returns .denied (.daemonCLI) and skips fallback entirely.
        do {
            let counter = Counter()
            let json = #"{"schema":1,"mode":"host","checks":[{"id":"full_disk_access","status":"warn","summary":"Denied"}]}"#
            let client = MossClient(executable: "/usr/local/bin/cc-moss", runner: HostCheckRecordingRunner(stdout: json))
            let resolved = await FullDiskAccess.probeEffective(client: client) {
                await counter.bump()
                return .allowed
            }
            #expect(resolved == FullDiskAccessResolution(grant: .denied, source: .daemonCLI))
            #expect(await counter.value() == 0)
        }

        // 3. client == nil -> invokes fallback once.
        do {
            let counter = Counter()
            let resolved = await FullDiskAccess.probeEffective(client: nil) {
                await counter.bump()
                return .allowed
            }
            #expect(resolved == FullDiskAccessResolution(grant: .allowed, source: .appFallback))
            #expect(await counter.value() == 1)
        }

        // 4. CLI exits non-zero -> invokes fallback once.
        do {
            let counter = Counter()
            let client = MossClient(executable: "/usr/local/bin/cc-moss", runner: HostCheckRecordingRunner(stdout: "", status: 1, stderr: "unknown command"))
            let resolved = await FullDiskAccess.probeEffective(client: client) {
                await counter.bump()
                return .denied
            }
            #expect(resolved == FullDiskAccessResolution(grant: .denied, source: .appFallback))
            #expect(await counter.value() == 1)
        }

        // 5. Older CLI JSON without full_disk_access -> invokes fallback once.
        do {
            let counter = Counter()
            let json = #"{"schema":1,"mode":"steward","checks":[{"id":"power","status":"ok","summary":"Ready"}]}"#
            let client = MossClient(executable: "/usr/local/bin/cc-moss", runner: HostCheckRecordingRunner(stdout: json))
            let resolved = await FullDiskAccess.probeEffective(client: client) {
                await counter.bump()
                return .allowed
            }
            #expect(resolved == FullDiskAccessResolution(grant: .allowed, source: .appFallback))
            #expect(await counter.value() == 1)
        }

        // 6. Readiness overload with unknown status -> invokes fallback once.
        do {
            let counter = Counter()
            let readiness = HostReadiness(checks: [.init(id: "full_disk_access", status: .unknown, summary: "Unknown")])
            let resolved = await FullDiskAccess.probeEffective(readiness: readiness) {
                await counter.bump()
                return .denied
            }
            #expect(resolved == FullDiskAccessResolution(grant: .denied, source: .appFallback))
            #expect(await counter.value() == 1)
        }
    }

    @Test func probeEffectiveDoesNotRunFallbackWhenCancelled() async {
        actor Counter {
            var calls = 0
            func bump() { calls += 1 }
            func value() -> Int { calls }
        }

        // 1. client.hostCheck throws CancellationError -> returns nil and never invokes fallback.
        do {
            let counter = Counter()
            let client = MossClient(
                executable: "/usr/local/bin/cc-moss",
                runner: HostCheckThrowingRunner(error: CancellationError())
            )
            let resolved = await FullDiskAccess.probeEffective(client: client) {
                await counter.bump()
                return .denied
            }
            #expect(resolved == nil)
            #expect(await counter.value() == 0)
        }

        // 2. Cancelled task calling client overload (nil or failing client) -> returns nil and never invokes fallback.
        do {
            let counter = Counter()
            let client = MossClient(
                executable: "/usr/local/bin/cc-moss",
                runner: HostCheckRecordingRunner(stdout: "", status: 1, stderr: "fail")
            )
            let task = Task<FullDiskAccessResolution?, Never> {
                withUnsafeCurrentTask { $0?.cancel() }
                return await FullDiskAccess.probeEffective(client: client) {
                    await counter.bump()
                    return .denied
                }
            }
            let resolved = await task.value
            #expect(resolved == nil)
            #expect(await counter.value() == 0)
        }

        // 3. Cancelled task calling readiness overload -> returns nil and never invokes fallback.
        do {
            let counter = Counter()
            let task = Task<FullDiskAccessResolution?, Never> {
                withUnsafeCurrentTask { $0?.cancel() }
                return await FullDiskAccess.probeEffective(readiness: nil) {
                    await counter.bump()
                    return .denied
                }
            }
            let resolved = await task.value
            #expect(resolved == nil)
            #expect(await counter.value() == 0)
        }
    }
}
