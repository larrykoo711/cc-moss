import Foundation
import Testing
@testable import MossKit

private actor DiagnosticsRecordingRunner: CommandRunner {
    private var replies: [CommandResult]
    private(set) var recordedArgs: [[String]] = []

    init(_ reply: CommandResult) {
        self.replies = [reply]
    }

    init(sequence: [CommandResult]) {
        self.replies = sequence
    }

    func run(_ executable: String, _ arguments: [String], timeout: Double) async throws -> CommandResult {
        recordedArgs.append(arguments)
        if replies.count > 1 {
            return replies.removeFirst()
        }
        return replies[0]
    }

    func run(_ executable: String, _ arguments: [String], stdin: Data?, timeout: Double) async throws -> CommandResult {
        try await run(executable, arguments, timeout: timeout)
    }
}

@Suite struct DiagnosticsTests {
    private static let statusFixtureJSON = """
    {
      "schema": 1,
      "enabled": true,
      "config_enabled": true,
      "env_override": null,
      "expires_at_ms": 1798000000000,
      "remaining_secs": 604799,
      "include_snippets": false,
      "modules": [],
      "max_days": 7,
      "max_bytes": 52428800,
      "log_dir": "/Users/demo/Library/Logs/cc-moss",
      "flight_recorder_dir": "/Users/demo/Library/Logs/cc-moss/flight-recorder",
      "bundles_dir": "/Users/demo/Library/Logs/cc-moss/bundles",
      "file_count": 2,
      "total_bytes": 12345,
      "events_24h": 42,
      "errors_24h": 1,
      "warnings_24h": 3,
      "last_error_at": "2026-12-16T04:00:00Z",
      "last_error_summary": "slack: socket_disconnected — idle watchdog"
    }
    """

    private static let reportFixtureJSON = """
    {
      "schema": 1,
      "ok": true,
      "markdown": "# cc-moss Diagnostic Report\\n\\n- Events: 42\\n",
      "saved_path": null
    }
    """

    private static let bundleFixtureJSON = """
    {
      "schema": 1,
      "ok": true,
      "path": "/Users/demo/Library/Logs/cc-moss/bundles/cc-moss-diag-host-a-20261216-041500.zip",
      "format": "zip",
      "bytes": 48120,
      "files": ["manifest.json", "report.md"],
      "events_included": 42,
      "oslog_included": true
    }
    """

    private static let cleanFixtureJSON = """
    {
      "schema": 1,
      "ok": true,
      "removed_files": 4,
      "freed_bytes": 98304
    }
    """

    // MARK: - Model Decoding

    @Test func decodesDebugStatusReportBundleAndCleanFixtures() throws {
        let status = try DebugStatus.decode(Data(Self.statusFixtureJSON.utf8))
        #expect(status.schema == 1)
        #expect(status.enabled == true)
        #expect(status.configEnabled == true)
        #expect(status.envOverride == nil)
        #expect(status.expiresAtMs == 1_798_000_000_000)
        #expect(status.remainingSecs == 604_799)
        #expect(status.includeSnippets == false)
        #expect(status.modules.isEmpty)
        #expect(status.maxDays == 7)
        #expect(status.maxBytes == 52_428_800)
        #expect(status.logDir == "/Users/demo/Library/Logs/cc-moss")
        #expect(status.flightRecorderDir == "/Users/demo/Library/Logs/cc-moss/flight-recorder")
        #expect(status.bundlesDir == "/Users/demo/Library/Logs/cc-moss/bundles")
        #expect(status.logDirectoryURL.path == "/Users/demo/Library/Logs/cc-moss")
        #expect(status.bundlesDirectoryURL.path == "/Users/demo/Library/Logs/cc-moss/bundles")
        #expect(status.fileCount == 2)
        #expect(status.totalBytes == 12_345)
        #expect(status.events24h == 42)
        #expect(status.errors24h == 1)
        #expect(status.warnings24h == 3)
        #expect(status.lastErrorAt == "2026-12-16T04:00:00Z")
        #expect(status.lastErrorSummary == "slack: socket_disconnected — idle watchdog")

        let report = try DebugReportOutput.decode(Data(Self.reportFixtureJSON.utf8))
        #expect(report.schema == 1)
        #expect(report.ok == true)
        #expect(report.markdown.contains("# cc-moss Diagnostic Report"))
        #expect(report.savedPath == nil)

        let bundle = try DebugBundleResult.decode(Data(Self.bundleFixtureJSON.utf8))
        #expect(bundle.schema == 1)
        #expect(bundle.ok == true)
        #expect(bundle.filename == "cc-moss-diag-host-a-20261216-041500.zip")
        #expect(bundle.format == "zip")
        #expect(bundle.bytes == 48_120)
        #expect(bundle.files == ["manifest.json", "report.md"])
        #expect(bundle.eventsIncluded == 42)
        #expect(bundle.oslogIncluded == true)

        let clean = try DebugCleanResult.decode(Data(Self.cleanFixtureJSON.utf8))
        #expect(clean.schema == 1)
        #expect(clean.ok == true)
        #expect(clean.removedFiles == 4)
        #expect(clean.freedBytes == 98_304)
    }

    @Test func rejectsNewerSchemaVersion() {
        let future = #"{"schema":2,"ok":true,"removed_files":0,"freed_bytes":0}"#
        #expect(throws: SnapshotError.newerSchema(2)) {
            _ = try DebugCleanResult.decode(Data(future.utf8))
        }
    }

    // MARK: - Formatting & TTL Inference

    @Test func formatsBytesAndRemainingDurationsInBothLanguages() {
        #expect(DebugStatus.formatBytes(0) == "0 B")
        #expect(DebugStatus.formatBytes(512) == "512 B")
        #expect(!DebugStatus.formatBytes(12_345).isEmpty)
        #expect(!DebugStatus.formatBytes(5_242_880).isEmpty)

        func makeStatus(enabled: Bool, expiresAtMs: Int64 = 0, remainingSecs: UInt64? = nil, totalBytes: Int64 = 0) -> DebugStatus {
            DebugStatus(
                enabled: enabled,
                configEnabled: enabled,
                expiresAtMs: expiresAtMs,
                remainingSecs: remainingSecs,
                logDir: "/tmp/logs",
                flightRecorderDir: "/tmp/logs/fr",
                bundlesDir: "/tmp/logs/bundles",
                totalBytes: totalBytes
            )
        }

        let off = makeStatus(enabled: false)
        #expect(off.formattedRemaining(lang: .en) == "Off")
        #expect(off.formattedRemaining(lang: .zh) == "已关闭")
        #expect(off.formattedBytes == "0 B")

        let alwaysOn = makeStatus(enabled: true, expiresAtMs: 0, remainingSecs: nil)
        #expect(alwaysOn.formattedRemaining(lang: .en) == "Always on")
        #expect(alwaysOn.formattedRemaining(lang: .zh) == "一直开启")

        let daysAndHours = makeStatus(enabled: true, expiresAtMs: 1, remainingSecs: 6 * 86_400 + 23 * 3600)
        #expect(daysAndHours.formattedRemaining(lang: .en) == "6d 23h")
        #expect(daysAndHours.formattedRemaining(lang: .zh) == "6 天 23 小时")

        let hoursAndMinutes = makeStatus(enabled: true, expiresAtMs: 1, remainingSecs: 5 * 3600 + 12 * 60)
        #expect(hoursAndMinutes.formattedRemaining(lang: .en) == "5h 12m")
        #expect(hoursAndMinutes.formattedRemaining(lang: .zh) == "5 小时 12 分钟")

        let minutesOnly = makeStatus(enabled: true, expiresAtMs: 1, remainingSecs: 14 * 60)
        #expect(minutesOnly.formattedRemaining(lang: .en) == "14m")
        #expect(minutesOnly.formattedRemaining(lang: .zh) == "14 分钟")

        let underMinute = makeStatus(enabled: true, expiresAtMs: 1, remainingSecs: 30)
        #expect(underMinute.formattedRemaining(lang: .en) == "<1m")
        #expect(underMinute.formattedRemaining(lang: .zh) == "不到 1 分钟")
    }

    @Test func infersDebugTTLFromStatus() {
        func makeStatus(enabled: Bool, expiresAtMs: Int64, remainingSecs: UInt64?) -> DebugStatus {
            DebugStatus(
                enabled: enabled,
                configEnabled: enabled,
                expiresAtMs: expiresAtMs,
                remainingSecs: remainingSecs,
                logDir: "/tmp/logs",
                flightRecorderDir: "/tmp/logs/fr",
                bundlesDir: "/tmp/logs/bundles"
            )
        }

        #expect(DebugTTL.inferred(from: makeStatus(enabled: false, expiresAtMs: 0, remainingSecs: nil)) == .days7)
        #expect(DebugTTL.inferred(from: makeStatus(enabled: true, expiresAtMs: 0, remainingSecs: nil)) == .never)
        #expect(DebugTTL.inferred(from: makeStatus(enabled: true, expiresAtMs: 1, remainingSecs: 86_400)) == .hours24)
        #expect(DebugTTL.inferred(from: makeStatus(enabled: true, expiresAtMs: 1, remainingSecs: 604_799)) == .days7)

        #expect(DebugTTL.hours24.title(lang: .zh) == "24 小时")
        #expect(DebugTTL.days7.title(lang: .zh) == "7 天（推荐）")
        #expect(DebugTTL.never.title(lang: .zh) == "一直开启")
        #expect(DebugTTL.days7.title(lang: .en).contains("7 days"))
    }

    // MARK: - MossClient Diagnostics IPC

    @Test func clientInvokesExpectedCLIArgumentsForAllDebugCommands() async throws {
        let runner = DiagnosticsRecordingRunner(sequence: [
            CommandResult(status: 0, stdout: Data(Self.statusFixtureJSON.utf8), stderr: ""),
            CommandResult(status: 0, stdout: Data(Self.statusFixtureJSON.utf8), stderr: ""),
            CommandResult(status: 0, stdout: Data(Self.statusFixtureJSON.utf8), stderr: ""),
            CommandResult(status: 0, stdout: Data(Self.statusFixtureJSON.utf8), stderr: ""),
            CommandResult(status: 0, stdout: Data(Self.reportFixtureJSON.utf8), stderr: ""),
            CommandResult(status: 0, stdout: Data(Self.bundleFixtureJSON.utf8), stderr: ""),
            CommandResult(status: 0, stdout: Data(Self.cleanFixtureJSON.utf8), stderr: ""),
        ])
        let client = MossClient(executable: "/usr/local/bin/cc-moss", runner: runner)

        let s1 = try await client.debugStatus()
        #expect(s1.events24h == 42)

        let s2 = try await client.enableDebugMode(ttl: .hours24, includeSnippets: true)
        #expect(s2.enabled == true)

        _ = try await client.enableDebugMode(ttl: .never, includeSnippets: false)
        _ = try await client.disableDebugMode()

        let report = try await client.debugReport(since: "24h")
        #expect(report.ok == true)

        let bundle = try await client.exportDebugBundle(since: "24h", oslogPath: "/tmp/app.oslog")
        #expect(bundle.oslogIncluded == true)

        let cleaned = try await client.cleanDebugLogs(includeBundles: true)
        #expect(cleaned.removedFiles == 4)

        let calls = await runner.recordedArgs
        #expect(calls == [
            ["debug", "status", "--json"],
            ["debug", "on", "--ttl", "24h", "--include-snippets", "--json"],
            ["debug", "on", "--ttl", "never", "--json"],
            ["debug", "off", "--json"],
            ["debug", "report", "--since", "24h", "--json"],
            ["debug", "bundle", "--since", "24h", "--oslog", "/tmp/app.oslog", "--json"],
            ["debug", "clean", "--keep-days", "0", "--include-bundles", "--json"],
        ])
    }

    // MARK: - Command Registry Search

    @Test func commandRegistrySurfacesDiagnosticsCommandsForBilingualQueries() {
        let readyCtx = CommandCatalogContext(phaseReady: true, cliAvailable: true)
        let enCommands = CommandRegistry.globalCommands(context: readyCtx, lang: .en)
        let zhCommands = CommandRegistry.globalCommands(context: readyCtx, lang: .zh)

        let enDebugHits = Set(CommandRegistry.search("debug", in: enCommands).map(\.id))
        #expect(enDebugHits.contains(.exportDiagnostics))
        #expect(enDebugHits.contains(.copyDiagnosticSummary))
        #expect(enDebugHits.contains(.openLogsFolder))
        #expect(enDebugHits.contains(.openDiagnosticsSettings))

        let zhDiagHits = Set(CommandRegistry.search("诊断", in: zhCommands).map(\.id))
        #expect(zhDiagHits.contains(.exportDiagnostics))
        #expect(zhDiagHits.contains(.copyDiagnosticSummary))
        #expect(zhDiagHits.contains(.openDiagnosticsSettings))

        #expect(CommandRegistry.search("export", in: enCommands).first?.id == .exportDiagnostics)
        #expect(CommandRegistry.search("导出", in: zhCommands).first?.id == .exportDiagnostics)
        #expect(CommandRegistry.search("日志", in: zhCommands).contains { $0.id == .openLogsFolder })

        // When CLI is unavailable, CLI-backed diagnostics actions stay non-interactive
        // while Finder logs and Diagnostics Settings remain openable.
        let noCliCtx = CommandCatalogContext(phaseReady: false, cliAvailable: false)
        let noCliCommands = CommandRegistry.globalCommands(context: noCliCtx, lang: .en)
        #expect(noCliCommands.first { $0.id == .exportDiagnostics }?.blocksInteraction == true)
        #expect(noCliCommands.first { $0.id == .copyDiagnosticSummary }?.blocksInteraction == true)
        #expect(noCliCommands.first { $0.id == .openLogsFolder }?.blocksInteraction == false)
        #expect(noCliCommands.first { $0.id == .openDiagnosticsSettings }?.blocksInteraction == false)
    }

    // MARK: - OSLogCollector

    @Test func oslogCollectorExportsLogsAndWritesPrivateTempFileSafely() throws {
        MossLog.ui.debug("diagnostics unit test heartbeat")
        let exported = OSLogCollector.exportRecentAppLogs(windowSeconds: 300, maxEntries: 50)
        #expect(!exported.isEmpty)
        #expect(exported.hasPrefix("# cc-moss macOS App OSLog"))

        let tempURL = OSLogCollector.writeRecentLogsToTempFile(windowSeconds: 300, maxEntries: 50)
        #expect(tempURL != nil)
        if let tempURL {
            defer { try? FileManager.default.removeItem(at: tempURL) }
            let attrs = try FileManager.default.attributesOfItem(atPath: tempURL.path)
            let perms = (attrs[.posixPermissions] as? NSNumber)?.intValue
            #expect(perms == 0o600)
            let text = try String(contentsOf: tempURL, encoding: .utf8)
            #expect(text.hasPrefix("# cc-moss macOS App OSLog"))
        }
    }
}
