import Foundation
import Testing
@testable import MossKit

@Suite struct AgentSupportTests {
    private let validUUID = "00000000-0000-4000-8000-000000000456"

    private func configReply(key: String, value: String) -> CommandResult {
        CommandResult(
            status: 0,
            stdout: Data(#"{"schema":1,"ok":true,"key":"\#(key)","value":"\#(value)"}"#.utf8),
            stderr: ""
        )
    }

    @Test func testSessionDecodesAgentAndDefaultsToClaude() throws {
        var missingAgent = sessionJSON(id: "OLD", name: "legacy")
        missingAgent.removeValue(forKey: "agent")

        var nullAgent = sessionJSON(id: "NULL", name: "nullable")
        nullAgent["agent"] = NSNull()

        var badAgent = sessionJSON(id: "BAD", name: "unexpected-type")
        badAgent["agent"] = 42

        let claude = with(sessionJSON(id: "CL", name: "claude-job"), ["agent": "claude"])
        let agy = with(sessionJSON(id: "AG", name: "agy-job"), ["agent": "agy"])

        let snap = try Snapshot.decode(snapshotData([missingAgent, nullAgent, badAgent, claude, agy]))
        #expect(snap.sessions.count == 5)

        #expect(snap.sessions[0].agent == "claude")
        #expect(snap.sessions[0].agentKind == .claude)

        #expect(snap.sessions[1].agent == "claude")
        #expect(snap.sessions[1].agentKind == .claude)

        #expect(snap.sessions[2].agent == "claude")
        #expect(snap.sessions[2].agentKind == .claude)

        #expect(snap.sessions[3].agent == "claude")
        #expect(snap.sessions[3].agentKind == .claude)

        #expect(snap.sessions[4].agent == "agy")
        #expect(snap.sessions[4].agentKind == .agy)
    }

    @Test func testNewSessionArgumentsIncludeAgent() {
        #expect(NewSession.arguments(name: "rate-limit", directory: "/demo/api", agent: .agy)
            == ["new", "rate-limit", "-C", "/demo/api", "--agent", "agy", "--detach", "--json"])
        #expect(NewSession.arguments(name: "auth-fix", directory: "/demo/api", agent: .claude)
            == ["new", "auth-fix", "-C", "/demo/api", "--agent", "claude", "--detach", "--json"])
        // Legacy 2-arg overload preserves backwards-compatible shape.
        #expect(NewSession.arguments(name: "legacy", directory: "/demo/api")
            == ["new", "legacy", "-C", "/demo/api", "--detach", "--json"])

        #expect(NewSession.plan(name: "  rate-limit ", directory: "/demo/api", agent: .agy, sessions: [])
            == .create(["new", "rate-limit", "-C", "/demo/api", "--agent", "agy", "--detach", "--json"]))
        guard case .invalid = NewSession.plan(name: "-bad", directory: "/demo/api", agent: .agy, sessions: []) else {
            Issue.record("Leading dash name must still be rejected for agy")
            return
        }
    }

    @Test func testNewSessionReceiptDecodesAgyAndClaude() throws {
        // Claude receipt requires a valid UUID.
        let claudeValid = try JSONSerialization.data(withJSONObject: [
            "schema": 1, "result": "starting", "agent": "claude",
            "session_id": validUUID, "name": "auth", "cwd": "/demo/app",
        ])
        let decodedClaude = try NewSessionReceipt.decode(claudeValid)
        #expect(decodedClaude.agentKind == .claude)
        #expect(decodedClaude.sessionId == validUUID)

        let claudeBadID = try JSONSerialization.data(withJSONObject: [
            "schema": 1, "result": "starting", "agent": "claude",
            "session_id": "pending-not-a-uuid", "name": "auth", "cwd": "/demo/app",
        ])
        #expect(throws: SnapshotError.self) {
            _ = try NewSessionReceipt.decode(claudeBadID)
        }

        // AGY receipt accepts both UUID and deferred pending non-UUID identifiers.
        let agyPending = try JSONSerialization.data(withJSONObject: [
            "schema": 1, "result": "starting", "agent": "agy",
            "session_id": "pending-agy-01", "name": "rate-limit", "cwd": "/demo/app",
            "slot_id": "SLOT9",
            "tmux": ["socket": "/tmp/tmux-1/default", "session_id": "$9", "session_name": "host_rate-limit", "pane_id": "%9"],
        ])
        let decodedPending = try NewSessionReceipt.decode(agyPending)
        #expect(decodedPending.agentKind == .agy)
        #expect(decodedPending.sessionId == "pending-agy-01")
        #expect(decodedPending.slotId == "SLOT9")

        // AGY deferred receipt matches registered session by exact slot once SessionStart updates its UUID.
        var row = sessions([with(sessionJSON(id: "SLOT9", name: "rate-limit", status: "running"), ["agent": "agy"])])[0]
        row.sessionId = validUUID
        #expect(decodedPending.registeredSession(in: [row])?.id == "SLOT9")

        // AGY receipt with null session_id backed by tmux pane also decodes and never matches by name alone.
        let agyPaneOnly = try JSONSerialization.data(withJSONObject: [
            "schema": 1, "result": "starting", "agent": "agy",
            "session_id": NSNull(), "name": "rate-limit", "cwd": "/demo/app",
            "tmux": ["socket": "/tmp/tmux-1/default", "session_id": "$1", "session_name": "host-a_rate-limit", "pane_id": "%1"],
        ])
        let decodedPaneOnly = try NewSessionReceipt.decode(agyPaneOnly)
        #expect(decodedPaneOnly.agentKind == .agy)
        #expect(decodedPaneOnly.registeredSession(in: [row])?.id == "SLOT9")

        // Control characters in session_id are still rejected even for AGY.
        let agyControl = try JSONSerialization.data(withJSONObject: [
            "schema": 1, "result": "starting", "agent": "agy",
            "session_id": "bad\nid", "name": "rate-limit", "cwd": "/demo/app",
        ])
        #expect(throws: SnapshotError.self) {
            _ = try NewSessionReceipt.decode(agyControl)
        }
    }

    @Test func testDefaultAgentSettingKeyMatchesContract() async throws {
        #expect(AgentKind.defaultAgentConfigKey == "sessions.default_agent")
        #expect(AgentKind.configKey == "sessions.default_agent")
        #expect(AgentKind.claude.displayName == "Claude Code")
        #expect(AgentKind.agy.displayName == "Antigravity")
        #expect(AgentKind.claude.shortName == "Claude")
        #expect(AgentKind.agy.shortName == "AGY")
        #expect(AgentKind(config: " AGY\n") == .agy)
        #expect(AgentKind(config: "claude") == .claude)
        #expect(AgentKind(config: nil) == .claude)
        #expect(AgentKind(config: "unknown") == .claude)

        // Reads through `config get sessions.default_agent --json`.
        let getRunner = RecordingRunner([configReply(key: "sessions.default_agent", value: "agy")])
        let getClient = MossClient(executable: "/demo/cc-moss", runner: getRunner)
        #expect(await getClient.defaultAgent() == .agy)
        #expect(await getRunner.calls == [["config", "get", "sessions.default_agent", "--json"]])

        // Gracefully falls back to `.claude` when an older CLI rejects the key.
        let oldRunner = RecordingRunner([CommandResult(status: 1, stdout: Data(), stderr: "unknown key\n")])
        let oldClient = MossClient(executable: "/demo/cc-moss", runner: oldRunner)
        #expect(await oldClient.defaultAgent() == .claude)

        // Writes through `config set sessions.default_agent <value> --json`.
        let setRunner = RecordingRunner([configReply(key: "sessions.default_agent", value: "agy")])
        let setClient = MossClient(executable: "/demo/cc-moss", runner: setRunner)
        try await setClient.setDefaultAgent(.agy)
        #expect(await setRunner.calls == [["config", "set", "sessions.default_agent", "agy", "--json"]])

        // Refusal propagates as a failure.
        let refuseRunner = RecordingRunner([CommandResult(status: 1, stdout: Data(), stderr: "cc-moss: invalid value\n")])
        let refuseClient = MossClient(executable: "/demo/cc-moss", runner: refuseRunner)
        await #expect(throws: MossClient.Failure.self) {
            try await refuseClient.setDefaultAgent(.agy)
        }
    }

    @Test func testClientCreateNewSessionPassesAgentFlag() async throws {
        let receiptJSON = #"{"schema":1,"result":"starting","agent":"agy","session_id":"pending-agy-42","name":"api","cwd":"/demo/api"}"#
        let runner = Recorder(stdout: receiptJSON)
        let client = MossClient(executable: "/demo/cc-moss", runner: runner)
        let receipt = try await client.createNewSession(
            name: "api",
            directory: "/demo/api",
            agent: .agy,
            capabilities: .init(workingDirectory: 1, newReceipt: 1, agents: ["claude", "agy"])
        )
        #expect(receipt.agentKind == .agy)
        #expect(receipt.sessionId == "pending-agy-42")
        #expect(await runner.calls == [["new", "api", "-C", "/demo/api", "--agent", "agy", "--detach", "--json"]])
    }

    @Test func testCLICapabilitiesAgentsBackwardCompatibility() throws {
        let withBoth = Data(#"{"schema":1,"sessions":[],"capabilities":{"working_directory":1,"new_receipt":1,"agents":["claude","agy"]}}"#.utf8)
        let snapBoth = try Snapshot.decode(withBoth)
        #expect(snapBoth.capabilities.supportsAgy)
        #expect(snapBoth.capabilities.allowsAgy)

        let claudeOnly = Data(#"{"schema":1,"sessions":[],"capabilities":{"working_directory":1,"new_receipt":1,"agents":["claude"]}}"#.utf8)
        let snapClaude = try Snapshot.decode(claudeOnly)
        #expect(!snapClaude.capabilities.supportsAgy)
        #expect(!snapClaude.capabilities.allowsAgy)

        let legacy = Data(#"{"schema":1,"sessions":[],"capabilities":{"working_directory":1,"new_receipt":1}}"#.utf8)
        let snapLegacy = try Snapshot.decode(legacy)
        #expect(!snapLegacy.capabilities.supportsAgy)
        #expect(snapLegacy.capabilities.allowsAgy)
    }

    @Test func testSessionEffortHasFiveConcreteLevelsAndDefaultsToMedium() async throws {
        #expect(SessionEffort.configKey == "sessions.default_effort")
        #expect(SessionEffort.allCases == [.low, .medium, .high, .xhigh, .max])
        #expect(SessionEffort.allCases.map { $0.label(lang: .zh) } == ["低", "中", "高", "极高", "最大"])
        #expect(SessionEffort.allCases.map { $0.label(lang: .en) } == ["Low", "Med", "High", "XHigh", "Max"])

        // Unset, empty, legacy "auto", and unknown values all resolve to `.medium`.
        #expect(SessionEffort(config: nil) == .medium)
        #expect(SessionEffort(config: "") == .medium)
        #expect(SessionEffort(config: "auto") == .medium)
        #expect(SessionEffort(config: " AUTO ") == .medium)
        #expect(SessionEffort(config: "turbo") == .medium)
        #expect(SessionEffort(config: " HIGH\n") == .high)
        #expect(SessionEffort(config: "xhigh") == .xhigh)

        // Reads through `config get sessions.default_effort --json`, falling back to `.medium`.
        let getRunner = RecordingRunner([configReply(key: "sessions.default_effort", value: "high")])
        let getClient = MossClient(executable: "/demo/cc-moss", runner: getRunner)
        #expect(await getClient.defaultEffort() == .high)

        let legacyRunner = RecordingRunner([configReply(key: "sessions.default_effort", value: "auto")])
        let legacyClient = MossClient(executable: "/demo/cc-moss", runner: legacyRunner)
        #expect(await legacyClient.defaultEffort() == .medium)

        let oldRunner = RecordingRunner([CommandResult(status: 1, stdout: Data(), stderr: "unknown key\n")])
        let oldClient = MossClient(executable: "/demo/cc-moss", runner: oldRunner)
        #expect(await oldClient.defaultEffort() == .medium)

        let setRunner = RecordingRunner([configReply(key: "sessions.default_effort", value: "xhigh")])
        let setClient = MossClient(executable: "/demo/cc-moss", runner: setRunner)
        try await setClient.setDefaultEffort(.xhigh)
        #expect(await setRunner.calls == [["config", "set", "sessions.default_effort", "xhigh", "--json"]])
    }
}
