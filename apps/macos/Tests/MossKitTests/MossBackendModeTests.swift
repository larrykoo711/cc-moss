import Foundation
import Testing
@testable import MossKit

@Suite struct MossBackendModeTests {
    private func configReply(key: String, value: String) -> CommandResult {
        CommandResult(
            status: 0,
            stdout: Data(#"{"schema":1,"ok":true,"key":"\#(key)","value":"\#(value)"}"#.utf8),
            stderr: ""
        )
    }

    @Test func testMossStatusDecodesBackendModeAndTccWithBackwardsCompat() throws {
        // Older CLI JSON omitting backend, mode, and tcc_documents_access decodes with safe defaults.
        let legacyJSON = #"{"schema":1,"enabled":true,"running":true,"since":"2026-12-01T08:00:00Z","restarts":0}"#
        let legacy = try MossStatus.decode(Data(legacyJSON.utf8))
        #expect(legacy.backend == .claude)
        #expect(legacy.mode == .steward)
        #expect(legacy.tccDocumentsAccess == nil)

        // Newer CLI JSON with explicit agy + host + missing TCC Documents access.
        let agyHostJSON = #"{"schema":1,"enabled":true,"running":true,"backend":"agy","mode":"host","tcc_documents_access":false}"#
        let agyHost = try MossStatus.decode(Data(agyHostJSON.utf8))
        #expect(agyHost.backend == .agy)
        #expect(agyHost.mode == .host)
        #expect(agyHost.tccDocumentsAccess == false)

        // Explicit claude + steward + TCC allowed.
        let claudeStewardJSON = #"{"schema":1,"enabled":true,"running":true,"backend":"claude","mode":"steward","tcc_documents_access":true}"#
        let claudeSteward = try MossStatus.decode(Data(claudeStewardJSON.utf8))
        #expect(claudeSteward.backend == .claude)
        #expect(claudeSteward.mode == .steward)
        #expect(claudeSteward.tccDocumentsAccess == true)

        // Null or unknown backend/mode values fall back safely without throwing.
        let unknownJSON = #"{"schema":1,"enabled":true,"running":false,"backend":"future-agent","mode":"superadmin","tcc_documents_access":null}"#
        let unknown = try MossStatus.decode(Data(unknownJSON.utf8))
        #expect(unknown.backend == .claude)
        #expect(unknown.mode == .steward)
        #expect(unknown.tccDocumentsAccess == nil)
    }

    @Test func testMossModeTransitionPolicyRequiresConfirmOnlyForHost() {
        // Steward -> Host requires explicit second confirmation.
        #expect(MossSwitchPolicy.modeSwitchRequiresConfirmation(from: .steward, to: .host))
        // Host -> Steward applies immediately without confirmation.
        #expect(!MossSwitchPolicy.modeSwitchRequiresConfirmation(from: .host, to: .steward))
        // No-op transitions require no confirmation.
        #expect(!MossSwitchPolicy.modeSwitchRequiresConfirmation(from: .steward, to: .steward))
        #expect(!MossSwitchPolicy.modeSwitchRequiresConfirmation(from: .host, to: .host))

        // Backend switch requires confirmation & restart whenever changing backend.
        #expect(MossSwitchPolicy.backendSwitchRequiresRestart(from: .claude, to: .agy))
        #expect(MossSwitchPolicy.backendSwitchRequiresRestart(from: .agy, to: .claude))
        #expect(!MossSwitchPolicy.backendSwitchRequiresRestart(from: .claude, to: .claude))
        #expect(!MossSwitchPolicy.backendSwitchRequiresRestart(from: .agy, to: .agy))
    }

    @Test func testMossBackendSwitchWritesConfigAndRestarts() async throws {
        // Writes moss.backend then triggers `moss restart`.
        let runner = RecordingRunner([
            configReply(key: "moss.backend", value: "agy"),
            CommandResult(status: 0, stdout: Data(), stderr: ""),
        ])
        let client = MossClient(executable: "/demo/cc-moss", runner: runner)
        try await client.switchMossBackend(.agy)
        #expect(await runner.calls == [
            ["config", "set", "moss.backend", "agy", "--json"],
            ["moss", "restart"],
        ])

        // When Moss is not running (`restartIfRunning: false`), only config set runs.
        let stoppedRunner = RecordingRunner([
            configReply(key: "moss.backend", value: "claude"),
        ])
        let stoppedClient = MossClient(executable: "/demo/cc-moss", runner: stoppedRunner)
        try await stoppedClient.switchMossBackend(.claude, restartIfRunning: false)
        #expect(await stoppedRunner.calls == [
            ["config", "set", "moss.backend", "claude", "--json"],
        ])

        // Older CLI without `moss restart` falls back cleanly to `moss stop` + `moss start`.
        let fallbackRunner = RecordingRunner([
            configReply(key: "moss.backend", value: "agy"),
            CommandResult(status: 2, stdout: Data(), stderr: "error: unrecognized subcommand 'restart'\n"),
            CommandResult(status: 0, stdout: Data(), stderr: ""),
            CommandResult(status: 0, stdout: Data(), stderr: ""),
        ])
        let fallbackClient = MossClient(executable: "/demo/cc-moss", runner: fallbackRunner)
        try await fallbackClient.switchMossBackend(.agy)
        #expect(await fallbackRunner.calls == [
            ["config", "set", "moss.backend", "agy", "--json"],
            ["moss", "restart"],
            ["moss", "stop"],
            ["moss", "start"],
        ])

        // Real restart errors still propagate to the caller.
        let failingRunner = RecordingRunner([
            configReply(key: "moss.backend", value: "agy"),
            CommandResult(status: 1, stdout: Data(), stderr: "cc-moss: daemon is not running\n"),
        ])
        let failingClient = MossClient(executable: "/demo/cc-moss", runner: failingRunner)
        await #expect(throws: MossClient.Failure.command("cc-moss: daemon is not running")) {
            try await failingClient.switchMossBackend(.agy)
        }
    }

    @Test func testMossBackendAndModeConfigReadWriteAndLabels() async throws {
        #expect(AgentKind.mossBackendConfigKey == "moss.backend")
        #expect(MossMode.configKey == "moss.mode")
        #expect(MossMode(config: " HOST\n") == .host)
        #expect(MossMode(config: "steward") == .steward)
        #expect(MossMode(config: nil) == .steward)
        #expect(MossMode(config: "unknown") == .steward)

        #expect(MossMode.steward.shortLabel(lang: .en) == "Steward")
        #expect(MossMode.steward.shortLabel(lang: .zh) == "管家")
        #expect(MossMode.host.shortLabel(lang: .en) == "Host")
        #expect(MossMode.host.shortLabel(lang: .zh) == "主人")

        for mode in MossMode.allCases {
            for lang in [Lang.en, .zh] {
                let summary = mode.summary(lang: lang)
                #expect(!summary.isEmpty)
                #expect(!summary.contains("!") && !summary.contains("！"))
            }
        }

        // Read/write moss.backend and moss.mode through MossClient.
        let rwRunner = RecordingRunner([
            configReply(key: "moss.backend", value: "agy"),
            configReply(key: "moss.mode", value: "host"),
            configReply(key: "moss.mode", value: "steward"),
        ])
        let rwClient = MossClient(executable: "/demo/cc-moss", runner: rwRunner)
        #expect(await rwClient.mossBackend() == .agy)
        #expect(await rwClient.mossMode() == .host)
        try await rwClient.setMossMode(.steward)
        #expect(await rwRunner.calls == [
            ["config", "get", "moss.backend", "--json"],
            ["config", "get", "moss.mode", "--json"],
            ["config", "set", "moss.mode", "steward", "--json"],
        ])

        // Older CLI rejecting unknown config keys falls back safely.
        let legacyRunner = RecordingRunner([
            CommandResult(status: 1, stdout: Data(), stderr: "unknown key\n"),
            CommandResult(status: 1, stdout: Data(), stderr: "unknown key\n"),
        ])
        let legacyClient = MossClient(executable: "/demo/cc-moss", runner: legacyRunner)
        #expect(await legacyClient.mossBackend() == .claude)
        #expect(await legacyClient.mossMode() == .steward)
    }
}
