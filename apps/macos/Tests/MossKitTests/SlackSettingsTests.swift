import Foundation
import Testing
@testable import MossKit

/// Captures both CLI arguments and stdin payloads so tests can enforce the zero-token-in-argv invariant.
private actor StdinRecordingRunner: CommandRunner {
    struct Call: Equatable, Sendable {
        var arguments: [String]
        var stdin: Data?
    }

    private var replies: [CommandResult]
    private let responder: (@Sendable ([String], Data?) -> CommandResult)?
    private(set) var calls: [Call] = []

    init(_ replies: [CommandResult]) {
        self.replies = replies
        self.responder = nil
    }

    init(responder: @escaping @Sendable ([String], Data?) -> CommandResult) {
        self.replies = []
        self.responder = responder
    }

    func run(_ executable: String, _ arguments: [String], timeout: Double) async throws -> CommandResult {
        try await run(executable, arguments, stdin: nil, timeout: timeout)
    }

    func run(_ executable: String, _ arguments: [String], stdin: Data?, timeout: Double) async throws -> CommandResult {
        calls.append(Call(arguments: arguments, stdin: stdin))
        if let responder {
            return responder(arguments, stdin)
        }
        if replies.isEmpty {
            return CommandResult(status: 0, stdout: Data(), stderr: "")
        }
        return replies.removeFirst()
    }
}

@Suite struct SlackSettingsTests {
    // MARK: - Mutation 1: Owner formatting prefers friendly displayName over raw IDs

    @Test func testSlackOwnerDisplayPrefersDisplayName() {
        // Display name + distinct username -> "Alice Chen · @alice" (no raw ID).
        let withDistinctHandle = SlackOwnerDisplay.formatted(
            userId: "U0123456789",
            username: "alice",
            displayName: "Alice Chen",
            lang: .en
        )
        #expect(withDistinctHandle == "Alice Chen · @alice")
        #expect(!withDistinctHandle.contains("U0123456789"))

        // Display name matching username (case-insensitively) -> display name only.
        let matchingHandle = SlackOwnerDisplay.formatted(
            userId: "U0123456789",
            username: "@alice",
            displayName: "Alice",
            lang: .en
        )
        #expect(matchingHandle == "Alice")

        // Display name only -> display name without raw ID.
        let displayOnly = SlackOwnerDisplay.formatted(
            userId: "W0123456789",
            username: nil,
            displayName: "Alice Chen",
            lang: .en
        )
        #expect(displayOnly == "Alice Chen")

        // Leading '@' in username is normalized when displayName is absent.
        let usernameOnly = SlackOwnerDisplay.formatted(
            userId: "U0123456789",
            username: "@alice",
            displayName: nil,
            lang: .zh
        )
        #expect(usernameOnly == "@alice · U0123456789")

        // ID only when neither username nor display name is available.
        let idOnly = SlackOwnerDisplay.formatted(userId: "U0123456789", username: nil, displayName: nil, lang: .en)
        #expect(idOnly == "U0123456789")

        // Unbound displays localized Not set / 未设置.
        #expect(SlackOwnerDisplay.formatted(userId: nil, username: "alice", lang: .en) == "Not set")
        #expect(SlackOwnerDisplay.formatted(userId: "   ", username: "alice", lang: .zh) == "未设置")

        // SlackStatus.ownerDisplay does not attach stale identity when configured owner ID differs.
        let status = SlackStatus(
            connected: true,
            ownerUserId: "U0123456789",
            ownerUsername: "alice",
            ownerDisplayName: "Alice Chen"
        )
        #expect(status.ownerDisplay(fallbackOwnerUserId: "U0123456789", lang: .en) == "Alice Chen · @alice")
        #expect(status.ownerDisplay(fallbackOwnerUserId: "U0987654321", lang: .en) == "U0987654321")
        #expect(status.ownerDisplay(fallbackOwnerUserId: nil, lang: .en) == "Alice Chen · @alice")
    }

    // MARK: - Mutation 2: Remote Host kill switch requires valid Owner AND Host mode

    @Test func testSlackHostCommandKillSwitchRequiresOwnerAndHostMode() {
        // Missing owner in steward mode -> refused.
        let bothMissingEn = SlackPolicyGuard.canEnableHostCommands(ownerUserId: nil, mossMode: .steward, lang: .en)
        #expect(!bothMissingEn.allowed)
        #expect(bothMissingEn.reason?.isEmpty == false)

        let bothMissingZh = SlackPolicyGuard.canEnableHostCommands(ownerUserId: "", mossMode: .steward, lang: .zh)
        #expect(!bothMissingZh.allowed)
        #expect(bothMissingZh.reason?.isEmpty == false)

        // Missing or invalid owner even in host mode -> refused.
        let missingOwnerInHost = SlackPolicyGuard.canEnableHostCommands(ownerUserId: nil, mossMode: .host, lang: .en)
        #expect(!missingOwnerInHost.allowed)
        #expect(missingOwnerInHost.reason?.contains("Owner") == true)

        let invalidOwnerInHost = SlackPolicyGuard.canEnableHostCommands(ownerUserId: "@alice", mossMode: .host, lang: .zh)
        #expect(!invalidOwnerInHost.allowed)
        #expect(invalidOwnerInHost.reason?.contains("Owner") == true)

        // Valid owner in steward mode -> refused.
        let stewardWithOwnerEn = SlackPolicyGuard.canEnableHostCommands(ownerUserId: "U0123456789", mossMode: .steward, lang: .en)
        #expect(!stewardWithOwnerEn.allowed)
        #expect(stewardWithOwnerEn.reason?.contains("Host") == true)

        let stewardWithOwnerZh = SlackPolicyGuard.canEnableHostCommands(ownerUserId: "W0123456789", mossMode: .steward, lang: .zh)
        #expect(!stewardWithOwnerZh.allowed)
        #expect(stewardWithOwnerZh.reason?.contains("主人") == true)

        // Valid owner + Host mode -> allowed with no blocking reason.
        let allowedU = SlackPolicyGuard.canEnableHostCommands(ownerUserId: "U0123456789", mossMode: .host, lang: .en)
        #expect(allowedU.allowed)
        #expect(allowedU.reason == nil)

        let allowedW = SlackPolicyGuard.canEnableHostCommands(ownerUserId: "W0123456789", mossMode: .host, lang: .zh)
        #expect(allowedW.allowed)
        #expect(allowedW.reason == nil)
    }

    // MARK: - Mutation 3: Presence state transitions & Slack routing

    @Test func testSlackPresenceStateTransitions() throws {
        // Active below threshold.
        let active0 = SlackPresenceEvaluator.evaluate(idleSeconds: 0, screenLocked: false, awayAfterMinutes: 10)
        #expect(active0 == .activeAtMac)
        #expect(!SlackPresenceEvaluator.shouldRouteToSlack(state: active0, presenceRouteEnabled: true))

        let justUnder = SlackPresenceEvaluator.evaluate(idleSeconds: 599.9, screenLocked: false, awayAfterMinutes: 10)
        #expect(justUnder == .activeAtMac)
        #expect(!SlackPresenceEvaluator.shouldRouteToSlack(state: justUnder, presenceRouteEnabled: true))

        // At and above threshold -> .idleAway.
        let exactThreshold = SlackPresenceEvaluator.evaluate(idleSeconds: 600, screenLocked: false, awayAfterMinutes: 10)
        #expect(exactThreshold == .idleAway)
        #expect(SlackPresenceEvaluator.shouldRouteToSlack(state: exactThreshold, presenceRouteEnabled: true))
        #expect(!SlackPresenceEvaluator.shouldRouteToSlack(state: exactThreshold, presenceRouteEnabled: false))

        // Different threshold (5 minutes = 300s).
        #expect(SlackPresenceEvaluator.evaluate(idleSeconds: 299, screenLocked: false, awayAfterMinutes: 5) == .activeAtMac)
        #expect(SlackPresenceEvaluator.evaluate(idleSeconds: 300, screenLocked: false, awayAfterMinutes: 5) == .idleAway)

        // Screen lock wins immediately even at 0 idle seconds.
        let locked = SlackPresenceEvaluator.evaluate(idleSeconds: 0, screenLocked: true, awayAfterMinutes: 30)
        #expect(locked == .screenLocked)
        #expect(SlackPresenceEvaluator.shouldRouteToSlack(state: locked, presenceRouteEnabled: true))
        #expect(!SlackPresenceEvaluator.shouldRouteToSlack(state: locked, presenceRouteEnabled: false))

        // Presence hint store writes and reads back cleanly with 0600 permissions.
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("cc-moss-presence-\(UUID().uuidString)").path
        defer { try? FileManager.default.removeItem(atPath: dir) }
        let hint = SlackPresenceHint(state: .idleAway, routeToSlack: true, idleSeconds: 612, awayAfterMinutes: 10)
        try SlackPresenceStore.write(hint, stateDir: dir)
        let readBack = SlackPresenceStore.read(stateDir: dir)
        #expect(readBack == hint)
        let attrs = try FileManager.default.attributesOfItem(atPath: SlackPresenceStore.path(stateDir: dir))
        #expect((attrs[.posixPermissions] as? Int) == 0o600)

        // Removing clears presence.json and ignores missing file on repeat.
        SlackPresenceStore.remove(stateDir: dir)
        #expect(SlackPresenceStore.read(stateDir: dir) == nil)
        SlackPresenceStore.remove(stateDir: dir)
    }

    // MARK: - Security Red Line: Tokens MUST pass via stdin JSON, NEVER argv

    @Test func testConnectSlackPassesTokensOnlyViaStdinNeverInArgv() async throws {
        let botToken = "xox" + "b-000000000000-000000000000-DemoFakeBotToken01"
        let appToken = "xap" + "p-1-A0123456789-0000000000000-DemoFakeAppToken02"
        let runner = StdinRecordingRunner([
            CommandResult(status: 0, stdout: Data(#"{"schema":1,"ok":true}"#.utf8), stderr: ""),
        ])
        let client = MossClient(executable: "/demo/cc-moss", runner: runner)
        try await client.connectSlack(botToken: botToken, appToken: appToken, ownerUserId: "U0123456789")

        let calls = await runner.calls
        #expect(calls.count == 1)
        let call = try #require(calls.first)
        #expect(call.arguments == ["slack", "connect", "--stdin-json"])

        // Red line: no token or token prefix may ever appear in argv.
        for arg in call.arguments {
            #expect(!arg.contains(botToken))
            #expect(!arg.contains(appToken))
            #expect(!arg.contains("xoxb-"))
            #expect(!arg.contains("xapp-"))
        }

        // Tokens are delivered strictly via stdin JSON.
        let stdinData = try #require(call.stdin)
        let json = try #require(JSONSerialization.jsonObject(with: stdinData) as? [String: Any])
        #expect(json["bot_token"] as? String == botToken)
        #expect(json["app_token"] as? String == appToken)
        #expect(json["owner_user_id"] as? String == "U0123456789")
    }

    @Test func testProcessRunnerPipesStdinCleanly() async throws {
        let payload = Data(#"{"token_check":"stdin-ok"}"#.utf8)
        let result = try await ProcessRunner().run("/bin/cat", [], stdin: payload, timeout: 5)
        #expect(result.status == 0)
        #expect(result.stdout == payload)
    }

    // MARK: - Keychain Locked Decoding & Backwards Compatibility

    @Test func testSlackStatusDecodesKeychainLockedAndLegacyPayloads() throws {
        // Minimal payload with missing optional fields decodes cleanly.
        let minimal = try SlackStatus.decode(Data(#"{"schema":1,"connected":false}"#.utf8))
        #expect(!minimal.connected)
        #expect(!minimal.keychainLocked)
        #expect(minimal.workspaceName == nil)
        #expect(minimal.ownerUserId == nil)

        // Keychain locked (exit 36) is explicitly distinguished from unconfigured.
        let lockedJSON = #"""
        {
          "schema": 1,
          "connected": false,
          "workspace_name": "demo-workspace",
          "owner_user_id": "U0123456789",
          "owner_username": "alice",
          "keychain_locked": true,
          "last_error": "keychain locked (exit 36)"
        }
        """#
        let locked = try SlackStatus.decode(Data(lockedJSON.utf8))
        #expect(!locked.connected)
        #expect(locked.keychainLocked)
        #expect(locked.workspaceName == "demo-workspace")
        #expect(locked.ownerDisplay(lang: .en) == "@alice · U0123456789")

        // Also supports string `keychain_status: "locked"` for CLI flexibility.
        let lockedAlt = try SlackStatus.decode(Data(#"{"schema":1,"connected":false,"keychain_status":"locked"}"#.utf8))
        #expect(lockedAlt.keychainLocked)

        // Connected payload.
        let connectedJSON = #"""
        {
          "schema": 1,
          "connected": true,
          "workspace_name": "demo-workspace",
          "bot_user_id": "U0987654321",
          "bot_name": "moss",
          "owner_user_id": "U0123456789",
          "owner_username": "alice",
          "owner_display_name": "Alice"
        }
        """#
        let connected = try SlackStatus.decode(Data(connectedJSON.utf8))
        #expect(connected.connected)
        #expect(!connected.keychainLocked)
        #expect(connected.workspaceName == "demo-workspace")
        #expect(connected.botName == "moss")
        #expect(connected.ownerDisplay(lang: .en) == "Alice")

        // Newer schema is rejected cleanly.
        #expect(throws: MossClient.Failure.newerSchema(2)) {
            try SlackStatus.decode(Data(#"{"schema":2,"connected":true}"#.utf8))
        }
    }

    // MARK: - Slack ID, Token, List Validation & Manifest Safety

    @Test func testSlackIdAndTokenValidation() {
        // User IDs: U or W, 8-16 uppercase alphanumeric chars.
        #expect(SlackPolicyGuard.isValidUserId("U0123456789"))
        #expect(SlackPolicyGuard.isValidUserId("W01234567"))
        #expect(SlackPolicyGuard.isValidUserId("U1234567")) // 8 chars
        #expect(SlackPolicyGuard.isValidUserId("U123456789012345")) // 16 chars
        #expect(!SlackPolicyGuard.isValidUserId("U123456")) // too short (7)
        #expect(!SlackPolicyGuard.isValidUserId("U1234567890123456")) // too long (17)
        #expect(!SlackPolicyGuard.isValidUserId("u0123456789")) // lowercase
        #expect(!SlackPolicyGuard.isValidUserId("C0123456789")) // channel prefix
        #expect(!SlackPolicyGuard.isValidUserId("@alice"))

        // Channel IDs: C, D, or G, 8-16 uppercase alphanumeric chars.
        #expect(SlackPolicyGuard.isValidChannelId("C0123456789"))
        #expect(SlackPolicyGuard.isValidChannelId("D0123456789"))
        #expect(SlackPolicyGuard.isValidChannelId("G0123456789"))
        #expect(!SlackPolicyGuard.isValidChannelId("U0123456789"))
        #expect(!SlackPolicyGuard.isValidChannelId("c0123456789"))
        #expect(!SlackPolicyGuard.isValidChannelId("C123456"))
        #expect(!SlackPolicyGuard.isValidChannelId("#general"))

        // Tokens.
        #expect(SlackPolicyGuard.isValidBotToken("xox" + "b-0000000000-DemoToken"))
        #expect(!SlackPolicyGuard.isValidBotToken("xap" + "p-1-0000000000-DemoToken"))
        #expect(!SlackPolicyGuard.isValidBotToken("xox" + "b-has space-123456"))
        #expect(SlackPolicyGuard.isValidAppToken("xap" + "p-1-A012345678-DemoToken"))
        #expect(!SlackPolicyGuard.isValidAppToken("xox" + "b-0000000000-DemoToken"))

        // List validation & deduplication.
        let users = SlackPolicyGuard.validateUserIdList("U0123456789, W0123456789, bad-id, U0123456789")
        #expect(users.valid == ["U0123456789", "W0123456789"])
        #expect(users.invalid == ["bad-id"])

        let channels = SlackPolicyGuard.validateChannelIdList(#"["C0123456789","G0987654321"]"#)
        #expect(channels.valid == ["C0123456789", "G0987654321"])
        #expect(channels.invalid.isEmpty)

        // Fallback manifest matches canonical Rust manifest.rs (17 sorted bot scopes,
        // modern agent_view, is_mcp_enabled: false, and 10 sorted bot_events).
        let yaml = SlackManifestFallback.yaml
        #expect(yaml.contains("display_name: Moss"))
        #expect(yaml.contains("messages_tab_enabled: true"))
        #expect(yaml.contains("messages_tab_read_only_enabled: false"))
        #expect(!yaml.contains("assistant_view:"))
        #expect(yaml.contains("agent_view:"))
        #expect(yaml.contains("agent_description: Local Moss assistant for cc-moss."))
        #expect(yaml.contains("suggested_prompts: []"))
        #expect(yaml.contains("pkce_enabled: false"))
        #expect(yaml.contains("is_mcp_enabled: false"))
        #expect(yaml.contains("socket_mode_enabled: true"))
        #expect(yaml.contains("token_rotation_enabled: false"))
        #expect(yaml.contains("app_level_token_rotation_enabled: false"))
        #expect(yaml.contains("is_enabled: true"))

        let expectedBotScopes = [
            "app_mentions:read",
            "assistant:write",
            "canvases:write",
            "channels:history",
            "channels:read",
            "chat:write",
            "files:read",
            "files:write",
            "groups:history",
            "groups:read",
            "im:history",
            "im:read",
            "im:write",
            "mpim:history",
            "mpim:read",
            "reactions:write",
            "users:read",
        ]
        #expect(expectedBotScopes.count == 17)
        for scope in expectedBotScopes {
            #expect(yaml.contains("      - \(scope)"))
        }

        let expectedBotEvents = [
            "agent_session_stopped",
            "app_home_opened",
            "app_mention",
            "assistant_thread_context_changed",
            "assistant_thread_started",
            "message.channels",
            "message.groups",
            "message.im",
            "message.mpim",
            "reaction_added",
        ]
        #expect(expectedBotEvents.count == 10)
        for event in expectedBotEvents {
            #expect(yaml.contains("      - \(event)"))
        }

        // Verify parsed YAML list sections have exact counts and alphabetical order.
        let lines = yaml.components(separatedBy: .newlines)
        let botScopeLines = lines.drop { !$0.contains("    bot:") }.dropFirst().prefix { $0.hasPrefix("      - ") }
            .map { String($0.dropFirst("      - ".count)) }
        #expect(botScopeLines == expectedBotScopes)
        let botEventLines = lines.drop { !$0.contains("    bot_events:") }.dropFirst().prefix { $0.hasPrefix("      - ") }
            .map { String($0.dropFirst("      - ".count)) }
        #expect(botEventLines == expectedBotEvents)
    }

    // MARK: - MossClient Slack CLI Contract

    @Test func testMossClientSlackCommands() async throws {
        let runner = StdinRecordingRunner([
            CommandResult(status: 0, stdout: Data(#"{"schema":1,"connected":true,"workspace_name":"demo-workspace","bot_name":"moss","owner_user_id":"U0123456789","owner_username":"alice"}"#.utf8), stderr: ""),
            CommandResult(status: 0, stdout: Data("display_information:\n  name: cc-moss\n".utf8), stderr: ""),
            CommandResult(status: 0, stdout: Data(#"{"schema":1,"ok":true,"workspace_name":"demo-workspace","bot_name":"moss"}"#.utf8), stderr: ""),
            CommandResult(status: 0, stdout: Data(#"{"schema":1,"ok":true,"key":"slack.allow_dm","value":"false"}"#.utf8), stderr: ""),
            CommandResult(status: 0, stdout: Data(), stderr: ""),
        ])
        let client = MossClient(executable: "/demo/cc-moss", runner: runner)

        let status = try await client.slackStatus()
        #expect(status.connected)
        #expect(status.workspaceName == "demo-workspace")

        let manifest = try await client.slackManifest()
        #expect(manifest.contains("cc-moss"))

        let testSummary = try await client.testSlack()
        #expect(testSummary.contains("demo-workspace"))

        try await client.setSlackSetting(key: SlackConfigSnapshot.allowDmKey, value: "false")
        try await client.disconnectSlack()

        let calls = await runner.calls.map(\.arguments)
        #expect(calls == [
            ["slack", "status", "--json"],
            ["slack", "manifest"],
            ["slack", "test", "--json"],
            ["config", "set", "slack.allow_dm", "false", "--json"],
            ["slack", "disconnect"],
        ])

        // Older CLI lacking slack.* keys falls back to defaults matching Rust `SlackConfig::default()`.
        let legacyRunner = StdinRecordingRunner(Array(repeating: CommandResult(status: 1, stdout: Data(), stderr: "unknown key\n"), count: 12))
        let legacyClient = MossClient(executable: "/demo/cc-moss", runner: legacyRunner)
        let cfg = await legacyClient.slackConfig()
        #expect(cfg == SlackConfigSnapshot())
        #expect(!cfg.enabled)
        #expect(cfg.allowDm)
        #expect(cfg.presenceRoute)
        #expect(cfg.forwardAsk)
        #expect(cfg.allowedUserIds.isEmpty)
        #expect(cfg.allowedChannelIds.isEmpty)
        #expect(!cfg.allowHostCommands)
        #expect(cfg.awayAfterMinutes == 10)
        #expect(cfg.homeChannelId.isEmpty)
        #expect(cfg.quietHours.isEmpty)
    }

    // MARK: - T4.3: Backward-Compatible Status Capability Fields, Config Keys & Validators

    @Test func testSlackStatusDecodesNewCapabilityFieldsWithLegacyDefaults() throws {
        // Legacy payload without the 3 new fields defaults cleanly to false / 0 / 0.
        let legacyJSON = #"""
        {
          "schema": 1,
          "connected": true,
          "workspace_name": "demo-workspace",
          "owner_user_id": "U0123456789"
        }
        """#
        let legacy = try SlackStatus.decode(Data(legacyJSON.utf8))
        #expect(legacy.connected)
        #expect(!legacy.fileScopesReady)
        #expect(legacy.pendingSkillProposals == 0)
        #expect(legacy.pendingStepUpCount == 0)
        #expect(legacy.pendingApprovalCount == 0)

        // Full new payload decodes all 3 capability/approval counters accurately.
        let fullJSON = #"""
        {
          "schema": 1,
          "connected": true,
          "workspace_name": "demo-workspace",
          "bot_user_id": "U0987654321",
          "bot_name": "moss",
          "owner_user_id": "U0123456789",
          "owner_username": "alice",
          "file_scopes_ready": true,
          "pending_skill_proposals": 2,
          "pending_step_up_count": 1
        }
        """#
        let full = try SlackStatus.decode(Data(fullJSON.utf8))
        #expect(full.connected)
        #expect(full.fileScopesReady)
        #expect(full.pendingSkillProposals == 2)
        #expect(full.pendingStepUpCount == 1)
        #expect(full.pendingApprovalCount == 3)

        // Negative values clamp cleanly to 0.
        let clamped = try SlackStatus.decode(Data(#"{"schema":1,"connected":true,"pending_skill_proposals":-3,"pending_step_up_count":-1}"#.utf8))
        #expect(clamped.pendingSkillProposals == 0)
        #expect(clamped.pendingStepUpCount == 0)
        #expect(clamped.pendingApprovalCount == 0)
    }

    @Test func testSlackConfigReadsAndWritesHomeChannelAndQuietHours() async throws {
        let values: [String: String] = [
            SlackConfigSnapshot.enabledKey: "true",
            SlackConfigSnapshot.ownerUserIdKey: "U0123456789",
            SlackConfigSnapshot.allowDmKey: "true",
            SlackConfigSnapshot.allowedUserIdsKey: "",
            SlackConfigSnapshot.allowedChannelIdsKey: "C0123456789",
            SlackConfigSnapshot.alertTargetKey: "",
            SlackConfigSnapshot.homeChannelIdKey: "C0123456789",
            SlackConfigSnapshot.quietHoursKey: "23:00-08:00",
            SlackConfigSnapshot.presenceRouteKey: "true",
            SlackConfigSnapshot.awayAfterMinutesKey: "15",
            SlackConfigSnapshot.forwardAskKey: "true",
            SlackConfigSnapshot.allowHostCommandsKey: "false",
        ]
        let runner = StdinRecordingRunner { args, _ in
            if args.count == 4, args[0] == "config", args[1] == "get", args[3] == "--json",
               let val = values[args[2]] {
                let json = #"{"schema":1,"key":"\#(args[2])","value":"\#(val)"}"#
                return CommandResult(status: 0, stdout: Data(json.utf8), stderr: "")
            }
            if args.count == 5, args[0] == "config", args[1] == "set", args[4] == "--json" {
                let json = #"{"schema":1,"key":"\#(args[2])","value":"\#(args[3])"}"#
                return CommandResult(status: 0, stdout: Data(json.utf8), stderr: "")
            }
            return CommandResult(status: 1, stdout: Data(), stderr: "unknown key\n")
        }
        let client = MossClient(executable: "/demo/cc-moss", runner: runner)

        let cfg = await client.slackConfig()
        #expect(cfg.enabled)
        #expect(cfg.ownerUserId == "U0123456789")
        #expect(cfg.homeChannelId == "C0123456789")
        #expect(cfg.quietHours == "23:00-08:00")
        #expect(cfg.awayAfterMinutes == 15)

        let getCalls = await runner.calls.map(\.arguments)
        #expect(getCalls.contains(["config", "get", "slack.home_channel_id", "--json"]))
        #expect(getCalls.contains(["config", "get", "slack.quiet_hours", "--json"]))

        try await client.setSlackSetting(key: SlackConfigSnapshot.homeChannelIdKey, value: "G0123456789")
        try await client.setSlackSetting(key: SlackConfigSnapshot.quietHoursKey, value: "00:00-06:30")

        let allCalls = await runner.calls.map(\.arguments)
        #expect(allCalls.suffix(2) == [
            ["config", "set", "slack.home_channel_id", "G0123456789", "--json"],
            ["config", "set", "slack.quiet_hours", "00:00-06:30", "--json"],
        ])

        // Partial legacy CLI: older keys succeed while new keys return unknown key -> graceful empty defaults.
        let partialLegacyRunner = StdinRecordingRunner { args, _ in
            if args.count == 4, args[0] == "config", args[1] == "get", args[2] == SlackConfigSnapshot.ownerUserIdKey {
                return CommandResult(status: 0, stdout: Data(#"{"schema":1,"key":"slack.owner_user_id","value":"U0123456789"}"#.utf8), stderr: "")
            }
            return CommandResult(status: 1, stdout: Data(), stderr: "unknown key\n")
        }
        let partialCfg = await MossClient(executable: "/demo/cc-moss", runner: partialLegacyRunner).slackConfig()
        #expect(partialCfg.ownerUserId == "U0123456789")
        #expect(partialCfg.homeChannelId.isEmpty)
        #expect(partialCfg.quietHours.isEmpty)
    }

    @Test func testHomeChannelAndQuietHoursValidation() {
        // Home channel: C or G + 8-16 uppercase alnum; rejects U/W/D/short/lowercase.
        #expect(SlackPolicyGuard.isValidHomeChannelId("C0123456789"))
        #expect(SlackPolicyGuard.isValidHomeChannelId("G0123456789"))
        #expect(SlackPolicyGuard.isValidHomeChannelId("C1234567")) // 8 chars
        #expect(SlackPolicyGuard.isValidHomeChannelId("G123456789012345")) // 16 chars
        #expect(SlackPolicyGuard.isValidHomeChannelId("  C0123456789  "))
        #expect(!SlackPolicyGuard.isValidHomeChannelId("U0123456789"))
        #expect(!SlackPolicyGuard.isValidHomeChannelId("W0123456789"))
        #expect(!SlackPolicyGuard.isValidHomeChannelId("D0123456789"))
        #expect(!SlackPolicyGuard.isValidHomeChannelId("C123456")) // too short (7)
        #expect(!SlackPolicyGuard.isValidHomeChannelId("C1234567890123456")) // too long (17)
        #expect(!SlackPolicyGuard.isValidHomeChannelId("c0123456789")) // lowercase
        #expect(!SlackPolicyGuard.isValidHomeChannelId("#ops"))
        #expect(!SlackPolicyGuard.isValidHomeChannelId(""))

        let blankHome = SlackPolicyGuard.validateHomeChannelId("   ", lang: .en)
        #expect(blankHome.value.isEmpty)
        #expect(blankHome.error == nil)

        let validHome = SlackPolicyGuard.validateHomeChannelId(" G0123456789 ", lang: .zh)
        #expect(validHome.value == "G0123456789")
        #expect(validHome.error == nil)

        let badHomeEn = SlackPolicyGuard.validateHomeChannelId("D0123456789", lang: .en)
        #expect(badHomeEn.error != nil)
        #expect(badHomeEn.error?.contains("!") == false)

        let badHomeZh = SlackPolicyGuard.validateHomeChannelId("U0123456789", lang: .zh)
        #expect(badHomeZh.error != nil)
        #expect(badHomeZh.error?.contains("!") == false)

        // Quiet hours: 24-hour HH:MM-HH:MM with start != end.
        #expect(SlackPolicyGuard.isValidQuietHours("23:00-08:00"))
        #expect(SlackPolicyGuard.isValidQuietHours("00:00-06:30"))
        #expect(SlackPolicyGuard.isValidQuietHours("00:00-23:59"))
        #expect(SlackPolicyGuard.isValidQuietHours("  22:15-07:45  "))
        #expect(SlackPolicyGuard.parseQuietHours("23:00-08:00")?.startMinutes == 23 * 60)
        #expect(SlackPolicyGuard.parseQuietHours("23:00-08:00")?.endMinutes == 8 * 60)
        #expect(SlackPolicyGuard.parseQuietHours("00:00-06:30")?.startMinutes == 0)
        #expect(SlackPolicyGuard.parseQuietHours("00:00-06:30")?.endMinutes == 6 * 60 + 30)

        #expect(!SlackPolicyGuard.isValidQuietHours("25:00-08:00"))
        #expect(!SlackPolicyGuard.isValidQuietHours("23:60-08:00"))
        #expect(!SlackPolicyGuard.isValidQuietHours("08:00-08:00"))
        #expect(!SlackPolicyGuard.isValidQuietHours("00:00-00:00"))
        #expect(!SlackPolicyGuard.isValidQuietHours("24:00-08:00"))
        #expect(!SlackPolicyGuard.isValidQuietHours("8:00-23:00"))
        #expect(!SlackPolicyGuard.isValidQuietHours("23:00 - 08:00"))
        #expect(!SlackPolicyGuard.isValidQuietHours("23:00-08:00-09:00"))
        #expect(!SlackPolicyGuard.isValidQuietHours("ab:cd-ef:gh"))
        #expect(!SlackPolicyGuard.isValidQuietHours(""))

        let blankQuiet = SlackPolicyGuard.validateQuietHours("", lang: .en)
        #expect(blankQuiet.value.isEmpty)
        #expect(blankQuiet.error == nil)

        let validQuiet = SlackPolicyGuard.validateQuietHours(" 23:00-08:00 ", lang: .zh)
        #expect(validQuiet.value == "23:00-08:00")
        #expect(validQuiet.error == nil)

        let badQuietEn = SlackPolicyGuard.validateQuietHours("08:00-08:00", lang: .en)
        #expect(badQuietEn.error != nil)
        #expect(badQuietEn.error?.contains("!") == false)

        let badQuietZh = SlackPolicyGuard.validateQuietHours("25:00-08:00", lang: .zh)
        #expect(badQuietZh.error != nil)
        #expect(badQuietZh.error?.contains("!") == false)
    }

    // MARK: - P1-1: Multi-line JSON error on exit 1 surfaces real error message (never "{")

    @Test func testSlackTestExtractsMultilineJSONErrorOnNonZeroExit() async {
        let errorJSON = """
        {
          "schema": 1,
          "ok": false,
          "keychain_locked": false,
          "error": "auth.test failed: invalid_auth"
        }
        """
        let runner = StdinRecordingRunner([
            CommandResult(status: 1, stdout: Data(errorJSON.utf8), stderr: ""),
            CommandResult(status: 1, stdout: Data("{\n  \"ok\": false\n}\n".utf8), stderr: ""),
        ])
        let client = MossClient(executable: "/demo/cc-moss", runner: runner)

        do {
            _ = try await client.testSlack()
            Issue.record("Expected testSlack() to throw Failure.command on exit 1")
        } catch let MossClient.Failure.command(message) {
            #expect(message == "auth.test failed: invalid_auth")
            #expect(message != "{")
        } catch {
            Issue.record("Unexpected error type: \(error)")
        }

        // JSON payload with no error/message field falls back to exit status, never literal "{".
        do {
            _ = try await client.testSlack()
            Issue.record("Expected testSlack() to throw Failure.command on exit 1")
        } catch let MossClient.Failure.command(message) {
            #expect(message == "exit 1")
            #expect(message != "{")
        } catch {
            Issue.record("Unexpected error type: \(error)")
        }
    }

    // MARK: - Bot/Owner Identity & Avatar Fields + Slack Directory Decoding

    @Test func testSlackStatusDecodesIdentityAndAvatarFields() throws {
        // Legacy payload omitting the 3 new identity/avatar fields decodes cleanly with nil defaults.
        let legacy = try SlackStatus.decode(Data(#"{"schema":1,"connected":true,"workspace_name":"demo-ws"}"#.utf8))
        #expect(legacy.botDisplayName == nil)
        #expect(legacy.botAvatarPath == nil)
        #expect(legacy.ownerAvatarPath == nil)

        // Full payload with bot_display_name, bot_avatar_path, and owner_avatar_path.
        let json = #"""
        {
          "schema": 1,
          "connected": true,
          "workspace_name": "demo-workspace",
          "bot_user_id": "U0987654321",
          "bot_name": "moss",
          "bot_display_name": "  Moss Assistant  ",
          "bot_avatar_path": "/tmp/cc-moss-test/bot-avatar.png",
          "owner_user_id": "U0123456789",
          "owner_username": "alice",
          "owner_display_name": "Alice Chen",
          "owner_avatar_path": "/tmp/cc-moss-test/owner-avatar.png"
        }
        """#
        let status = try SlackStatus.decode(Data(json.utf8))
        #expect(status.connected)
        #expect(status.botDisplayName == "Moss Assistant")
        #expect(status.botAvatarPath == "/tmp/cc-moss-test/bot-avatar.png")
        #expect(status.ownerAvatarPath == "/tmp/cc-moss-test/owner-avatar.png")
        #expect(status.ownerDisplay(lang: .en) == "Alice Chen · @alice")
    }

    @Test func testSlackDirectoryDecodesMembersAndChannelsAndClientInvokesCLI() async throws {
        let directoryJSON = #"""
        {
          "schema": 1,
          "connected": true,
          "refreshed": true,
          "workspace_name": "demo-workspace",
          "bot_user_id": "U0987654321",
          "bot_name": "moss",
          "bot_display_name": "Moss",
          "bot_avatar_path": "/tmp/cc-moss-test/bot.png",
          "owner_user_id": "U0123456789",
          "members": [
            {
              "user_id": "U0123456789",
              "display_name": "Alice Chen",
              "username": "alice",
              "avatar_path": "/tmp/cc-moss-test/alice.png",
              "is_owner": true,
              "is_bot": false,
              "is_whitelisted": true
            },
            {
              "user_id": "U0987654321",
              "username": "moss",
              "is_owner": false,
              "is_bot": true,
              "is_whitelisted": false
            }
          ],
          "channels": [
            {
              "channel_id": "C0123456789",
              "name": "ops-alerts",
              "is_private": false,
              "is_whitelisted": true
            },
            {
              "channel_id": "G0987654321",
              "name": "core-team",
              "is_private": true,
              "is_whitelisted": false
            }
          ]
        }
        """#

        let decoded = try SlackDirectory.decode(Data(directoryJSON.utf8))
        #expect(decoded.connected)
        #expect(decoded.refreshed)
        #expect(decoded.workspaceName == "demo-workspace")
        #expect(decoded.botUserId == "U0987654321")
        #expect(decoded.botName == "moss")
        #expect(decoded.botDisplayName == "Moss")
        #expect(decoded.botAvatarPath == "/tmp/cc-moss-test/bot.png")
        #expect(decoded.ownerUserId == "U0123456789")

        #expect(decoded.members.count == 2)
        let alice = try #require(decoded.member(for: "U0123456789"))
        #expect(alice.id == "U0123456789")
        #expect(alice.displayName == "Alice Chen")
        #expect(alice.username == "alice")
        #expect(alice.avatarPath == "/tmp/cc-moss-test/alice.png")
        #expect(alice.isOwner)
        #expect(!alice.isBot)
        #expect(alice.isWhitelisted)

        // Member with omitted display_name gracefully falls back to username.
        let bot = try #require(decoded.member(for: "U0987654321"))
        #expect(bot.displayName == "moss")
        #expect(bot.isBot)
        #expect(!bot.isOwner)

        #expect(decoded.channels.count == 2)
        let ops = try #require(decoded.channel(for: "C0123456789"))
        #expect(ops.id == "C0123456789")
        #expect(ops.name == "ops-alerts")
        #expect(!ops.isPrivate)
        #expect(ops.isWhitelisted)

        let core = try #require(decoded.channel(for: "G0987654321"))
        #expect(core.name == "core-team")
        #expect(core.isPrivate)
        #expect(!core.isWhitelisted)

        // Newer schema is rejected cleanly.
        #expect(throws: MossClient.Failure.newerSchema(2)) {
            try SlackDirectory.decode(Data(#"{"schema":2,"connected":true}"#.utf8))
        }

        // Client passes exact argv for cached and refreshed directory reads.
        let runner = StdinRecordingRunner([
            CommandResult(status: 0, stdout: Data(directoryJSON.utf8), stderr: ""),
            CommandResult(status: 0, stdout: Data(directoryJSON.utf8), stderr: ""),
        ])
        let client = MossClient(executable: "/demo/cc-moss", runner: runner)
        _ = try await client.slackDirectory(refresh: false)
        _ = try await client.slackDirectory(refresh: true)

        let calls = await runner.calls.map(\.arguments)
        #expect(calls == [
            ["slack", "directory", "--json"],
            ["slack", "directory", "--refresh", "--json"],
        ])
    }
}
