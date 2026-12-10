import Foundation
import Testing
@testable import MossKit

private actor ScriptedSkillRunner: CommandRunner {
    enum Step: Sendable {
        case reply(status: Int32, stdout: String, stderr: String = "")
        case fail(Error)
    }

    private var steps: [([String], Step)]
    private(set) var calls: [[String]] = []

    init(_ steps: [([String], Step)]) {
        self.steps = steps
    }

    func run(_ executable: String, _ arguments: [String], timeout: Double) async throws -> CommandResult {
        calls.append(arguments)
        for (prefix, step) in steps where arguments.starts(with: prefix) {
            switch step {
            case let .reply(status, stdout, stderr):
                return CommandResult(status: status, stdout: Data(stdout.utf8), stderr: stderr)
            case let .fail(err):
                throw err
            }
        }
        return CommandResult(status: 1, stdout: Data(), stderr: "unexpected command: \(arguments)")
    }

    func run(_ executable: String, _ arguments: [String], stdin: Data?, timeout: Double) async throws -> CommandResult {
        try await run(executable, arguments, timeout: timeout)
    }
}

@Suite struct ToolkitSkillStatusTests {
    @Test func installPlanIncludesSkillsInShownOrder() throws {
        #expect(InstallPlan.shown == ["hooks", "skills", "tmux", "starship", "shell"])

        let modernJSON = """
        {
          "schema": 1,
          "parts": [
            {"part": "shell", "state": "ready"},
            {"part": "hooks", "state": "ready"},
            {"part": "skills", "state": "changes", "summary": "update skill"},
            {"part": "starship", "state": "ready"},
            {"part": "tmux", "state": "ready"}
          ]
        }
        """
        let modern = try InstallPlan.decode(Data(modernJSON.utf8))
        #expect(modern.visible.map(\.part) == ["hooks", "skills", "tmux", "starship", "shell"])
        #expect(!modern.isReady)

        // Older CLI omits "skills": visible skips it without fabricating readiness.
        let legacyJSON = """
        {
          "schema": 1,
          "parts": [
            {"part": "hooks", "state": "ready"},
            {"part": "tmux", "state": "ready"},
            {"part": "starship", "state": "ready"},
            {"part": "shell", "state": "ready"}
          ]
        }
        """
        let legacy = try InstallPlan.decode(Data(legacyJSON.utf8))
        #expect(legacy.visible.map(\.part) == ["hooks", "tmux", "starship", "shell"])
        #expect(legacy.isReady)
        #expect(ToolkitSkillStatus.fromInstallPlan(legacy) == .unavailable)
    }

    @Test func decodesStructuredToolkitSkillFiveStates() async throws {
        let cases: [(String, Int32, ToolkitSkillStatus)] = [
            // All detected agents current -> .current
            (
                #"{"schema":1,"ok":true,"checks":[],"toolkit_skill":{"name":"cc-moss-toolkit","expected_version":"0.4.0","targets":[{"agent":"claude","path":"/tmp/c","state":"current","installed_version":"0.4.0","expected_version":"0.4.0"},{"agent":"agy","path":"/tmp/a","state":"unsupported","installed_version":null,"expected_version":"0.4.0"}]}}"#,
                0,
                .current
            ),
            // Current + foreign -> .current (matches Rust doctor/skills aggregate)
            (
                #"{"schema":1,"ok":true,"checks":[],"toolkit_skill":{"name":"cc-moss-toolkit","expected_version":"0.4.0","targets":[{"agent":"claude","state":"current"},{"agent":"agy","state":"foreign"}]}}"#,
                0,
                .current
            ),
            // Any missing or outdated -> .needsUpdate
            (
                #"{"schema":1,"ok":true,"checks":[],"toolkit_skill":{"name":"cc-moss-toolkit","expected_version":"0.4.0","targets":[{"agent":"claude","state":"missing"},{"agent":"agy","state":"unsupported"}]}}"#,
                0,
                .needsUpdate
            ),
            (
                #"{"schema":1,"ok":false,"checks":[],"toolkit_skill":{"name":"cc-moss-toolkit","expected_version":"0.4.0","targets":[{"agent":"claude","state":"current"},{"agent":"agy","state":"outdated"}]}}"#,
                1,
                .needsUpdate
            ),
            // Only foreign / unsafe_foreign (plus optional unsupported) -> .custom
            (
                #"{"schema":1,"ok":true,"checks":[],"toolkit_skill":{"name":"cc-moss-toolkit","expected_version":"0.4.0","targets":[{"agent":"claude","state":"foreign"},{"agent":"agy","state":"unsupported"}]}}"#,
                0,
                .custom
            ),
            (
                #"{"schema":1,"ok":true,"checks":[],"toolkit_skill":{"name":"cc-moss-toolkit","expected_version":"0.4.0","targets":[{"agent":"claude","state":"unsafe_foreign"}]}}"#,
                0,
                .custom
            ),
            // All unsupported or empty targets (no error/warn) -> .notApplicable
            (
                #"{"schema":1,"ok":true,"checks":[],"toolkit_skill":{"name":"cc-moss-toolkit","expected_version":"0.4.0","targets":[{"agent":"claude","state":"unsupported"},{"agent":"agy","state":"unsupported"}]}}"#,
                0,
                .notApplicable
            ),
            (
                #"{"schema":1,"ok":true,"checks":[],"toolkit_skill":{"name":"cc-moss-toolkit","expected_version":"0.4.0","targets":[]}}"#,
                0,
                .notApplicable
            ),
            // Structured error / unreadable / unknown state -> .unavailable (never misclassified as .needsUpdate)
            (
                #"{"schema":1,"ok":true,"checks":[{"status":"warn","name":"toolkit skill","detail":"HOME is not set"}],"toolkit_skill":{"name":"cc-moss-toolkit","status":"error","error":"HOME is not set","targets":[]}}"#,
                0,
                .unavailable
            ),
            (
                #"{"schema":1,"ok":true,"checks":[],"toolkit_skill":{"name":"cc-moss-toolkit","error":"permission denied"}}"#,
                0,
                .unavailable
            ),
            (
                #"{"schema":1,"ok":true,"checks":[],"toolkit_skill":{"name":"cc-moss-toolkit","targets":[{"agent":"claude","state":"unrecognized"}]}}"#,
                0,
                .unavailable
            ),
            (
                #"{"schema":1,"ok":true,"checks":[],"toolkit_skill":"malformed"}"#,
                0,
                .unavailable
            ),
            // Older doctor.rs `unwrap_or_default()` on `status_for` Err produces empty targets + warn check -> .unavailable
            (
                #"{"schema":1,"ok":true,"checks":[{"status":"warn","name":"toolkit skill","detail":"HOME is not set"}],"toolkit_skill":{"name":"cc-moss-toolkit","expected_version":"0.4.0","targets":[]}}"#,
                0,
                .unavailable
            ),
        ]

        for (json, exitStatus, expected) in cases {
            #expect(try ToolkitSkillStatus.decodeDoctor(Data(json.utf8)) == expected)
            let runner = ScriptedSkillRunner([
                (["doctor", "--json"], .reply(status: exitStatus, stdout: json)),
            ])
            let client = MossClient(executable: "/usr/local/bin/cc-moss", runner: runner)
            #expect(await client.toolkitSkillStatus() == expected)
            #expect(await runner.calls == [["doctor", "--json"]])
        }
    }

    @Test func structuredToolkitSkillIgnoresLocalizedChecksNames() throws {
        // Even if `checks` uses Chinese localized check names (e.g. "内置技能" / "工具技能"),
        // structured `toolkit_skill` takes precedence and decodes cleanly.
        let zhCurrent = #"{"schema":1,"ok":true,"checks":[{"status":"warn","name":"内置技能","detail":"旧提示"}],"toolkit_skill":{"name":"cc-moss-toolkit","expected_version":"0.4.0","targets":[{"agent":"claude","state":"current"}]}}"#
        let zhCustom = #"{"schema":1,"ok":true,"checks":[{"status":"warn","name":"工具技能","detail":"你自己改过的"}],"toolkit_skill":{"name":"cc-moss-toolkit","expected_version":"0.4.0","targets":[{"agent":"claude","state":"foreign"}]}}"#
        let zhNeedsUpdate = #"{"schema":1,"ok":true,"checks":[{"status":"ok","name":"工具技能","detail":"忽略"}],"toolkit_skill":{"name":"cc-moss-toolkit","expected_version":"0.4.0","targets":[{"agent":"agy","state":"outdated"}]}}"#

        #expect(try ToolkitSkillStatus.decodeDoctor(Data(zhCurrent.utf8)) == .current)
        #expect(try ToolkitSkillStatus.decodeDoctor(Data(zhCustom.utf8)) == .custom)
        #expect(try ToolkitSkillStatus.decodeDoctor(Data(zhNeedsUpdate.utf8)) == .needsUpdate)
    }

    @Test func legacyDoctorFallbackTreatsReadFailureAsUnavailable() throws {
        let homeMissing = #"{"schema":1,"ok":true,"checks":[{"status":"warn","name":"toolkit skill","detail":"HOME is not set"}]}"#
        let permDenied = #"{"schema":1,"ok":true,"checks":[{"status":"warn","name":"toolkit skill","detail":"Permission denied (os error 13)"}]}"#
        let outdated = #"{"schema":1,"ok":true,"checks":[{"status":"warn","name":"toolkit skill","detail":"cc-moss-toolkit is out of date (claude)"}]}"#
        let zhMissing = #"{"schema":1,"ok":true,"checks":[{"status":"warn","name":"toolkit skill","detail":"cc-moss-toolkit 还没装（claude）"}]}"#

        #expect(try ToolkitSkillStatus.decodeDoctor(Data(homeMissing.utf8)) == .unavailable)
        #expect(try ToolkitSkillStatus.decodeDoctor(Data(permDenied.utf8)) == .unavailable)
        #expect(try ToolkitSkillStatus.decodeDoctor(Data(outdated.utf8)) == .needsUpdate)
        #expect(try ToolkitSkillStatus.decodeDoctor(Data(zhMissing.utf8)) == .needsUpdate)
    }

    @Test func decodesDoctorFourStatesEvenOnNonZeroExit() async throws {
        let cases: [(String, Int32, ToolkitSkillStatus)] = [
            (#"{"schema":1,"ok":true,"checks":[{"status":"ok","name":"toolkit skill","detail":"v0.4.0"}]}"#, 0, .current),
            (#"{"schema":1,"ok":false,"checks":[{"status":"fail","name":"tmux","detail":"missing"},{"status":"note","name":"toolkit skill","detail":"your own"}]}"#, 1, .custom),
            (#"{"schema":1,"ok":false,"checks":[{"status":"warn","name":"toolkit skill","detail":"out of date"}]}"#, 1, .needsUpdate),
            (#"{"schema":1,"ok":false,"checks":[{"status":"fail","name":"toolkit skill","detail":"broken"}]}"#, 1, .needsUpdate),
            (#"{"schema":1,"ok":true,"checks":[{"status":"ok","name":"tmux","detail":"3.5a"}]}"#, 0, .notApplicable),
        ]

        for (json, exitStatus, expected) in cases {
            #expect(try ToolkitSkillStatus.decodeDoctor(Data(json.utf8)) == expected)
            let runner = ScriptedSkillRunner([
                (["doctor", "--json"], .reply(status: exitStatus, stdout: json)),
            ])
            let client = MossClient(executable: "/usr/local/bin/cc-moss", runner: runner)
            let got = await client.toolkitSkillStatus()
            #expect(got == expected)
            #expect(await runner.calls == [["doctor", "--json"]])
        }
    }

    @Test func fallsBackToInstallPlanForOlderCLI() async {
        let cases: [(String, ToolkitSkillStatus)] = [
            ("ready", .current),
            ("changes", .needsUpdate),
            ("skipped", .notApplicable),
            ("unsupported", .notApplicable),
        ]
        for (state, expected) in cases {
            let installJSON = #"{"schema":1,"parts":[{"part":"skills","state":"\#(state)"}]}"#
            let runner = ScriptedSkillRunner([
                (["doctor", "--json"], .reply(status: 2, stdout: "", stderr: "error: unexpected argument '--json'")),
                (["install", "--dry-run", "--json"], .reply(status: 0, stdout: installJSON)),
            ])
            let client = MossClient(executable: "/usr/local/bin/cc-moss", runner: runner)
            #expect(await client.toolkitSkillStatus() == expected)
            #expect(await runner.calls == [["doctor", "--json"], ["install", "--dry-run", "--json"]])
        }

        // Older CLI that neither supports `doctor --json` nor includes `"skills"` in install plan -> `.unavailable`.
        let legacyInstall = #"{"schema":1,"parts":[{"part":"hooks","state":"ready"}]}"#
        let runner = ScriptedSkillRunner([
            (["doctor", "--json"], .reply(status: 2, stdout: "", stderr: "error: unexpected argument '--json'")),
            (["install", "--dry-run", "--json"], .reply(status: 0, stdout: legacyInstall)),
        ])
        let client = MossClient(executable: "/usr/local/bin/cc-moss", runner: runner)
        #expect(await client.toolkitSkillStatus() == .unavailable)
    }

    @Test func handlesTimeoutLaunchFailedAndNewerSchema() async {
        // Newer schema throws from decodeDoctor and returns .unavailable from client without calling install,
        // even when a future schema renames `checks` to another field such as `results`.
        for newer in [#"{"schema":2,"checks":[]}"#, #"{"schema":2,"results":[]}"#] {
            #expect(throws: MossClient.Failure.newerSchema(2)) {
                _ = try ToolkitSkillStatus.decodeDoctor(Data(newer.utf8))
            }
            let newerRunner = ScriptedSkillRunner([
                (["doctor", "--json"], .reply(status: 0, stdout: newer)),
                (["install", "--dry-run", "--json"], .reply(status: 0, stdout: #"{"schema":1,"parts":[{"part":"skills","state":"ready"}]}"#)),
            ])
            let newerClient = MossClient(executable: "/usr/local/bin/cc-moss", runner: newerRunner)
            #expect(await newerClient.toolkitSkillStatus() == .unavailable)
            #expect(await newerRunner.calls == [["doctor", "--json"]])
        }

        // Timeout returns .unavailable without piling on a second slow install call.
        let timeoutRunner = ScriptedSkillRunner([
            (["doctor", "--json"], .fail(RunError.timedOut(seconds: 15))),
        ])
        let timeoutClient = MossClient(executable: "/usr/local/bin/cc-moss", runner: timeoutRunner)
        #expect(await timeoutClient.toolkitSkillStatus() == .unavailable)
        #expect(await timeoutRunner.calls == [["doctor", "--json"]])

        // Missing or unlaunchable binary short-circuits without spawning installPlan().
        let launchRunner = ScriptedSkillRunner([
            (["doctor", "--json"], .fail(RunError.launchFailed("No such file"))),
        ])
        let launchClient = MossClient(executable: "/missing/cc-moss", runner: launchRunner)
        #expect(await launchClient.toolkitSkillStatus() == .unavailable)
        #expect(await launchRunner.calls == [["doctor", "--json"]])
    }

    @Test func updateCallsSetupSkillsOnly() async throws {
        let runner = ScriptedSkillRunner([
            (["setup", "--skills-only", "--yes"], .reply(status: 0, stdout: "ok\n")),
        ])
        let client = MossClient(executable: "/usr/local/bin/cc-moss", runner: runner)
        try await client.updateToolkitSkills()
        #expect(await runner.calls == [["setup", "--skills-only", "--yes"]])
    }

    @Test func visibleCopyObeysDesignVoiceRules() {
        let bannedTerms = [
            "CLI", "hook", "SKILL.md", "cc-moss-toolkit", "setup --skills-only",
            "tmux", "subagent", "cron", "PID", "进程", "请", "您", "!", "！",
        ]
        let allStates: [ToolkitSkillStatus] = [.current, .needsUpdate, .custom, .notApplicable, .unavailable]

        for lang in [Lang.zh, .en] {
            let title = ToolkitSkillStatus.rowTitle(lang: lang)
            let detail = ToolkitSkillStatus.rowDetail(lang: lang)
            let button = ToolkitSkillStatus.updateButtonTitle(lang: lang)
            let welcome = ToolkitSkillStatus.welcomePartLabel(lang: lang)
            let timeoutErr = ToolkitSkillStatus.updateErrorSummary(for: MossClient.Failure.timedOut, lang: lang)
            let genericErr = ToolkitSkillStatus.updateErrorSummary(
                for: MossClient.Failure.command("setup --skills-only failed (exit 1)"),
                lang: lang
            )
            let statuses = allStates.map { $0.statusText(lang: lang) }
            let syncOutcomes = allStates.map { $0.syncOutcomeMessage(lang: lang) }

            #expect(!genericErr.contains("--skills-only"))
            #expect(!genericErr.contains("exit 1"))
            #expect(Set(syncOutcomes).count == allStates.count, "Every sync outcome state should give a distinct honest message")

            for text in [title, detail, button, welcome, timeoutErr, genericErr] + statuses + syncOutcomes {
                #expect(!text.isEmpty)
                for term in bannedTerms {
                    #expect(!text.localizedCaseInsensitiveContains(term), "Banned term '\(term)' in '\(text)'")
                }
                if lang == .zh {
                    #expect(text.count <= 22, "ZH copy too long (\(text.count)): \(text)")
                } else {
                    #expect(text.count <= 60, "EN copy too long (\(text.count)): \(text)")
                }
            }
            if lang == .zh {
                #expect(title.count <= 6, "ZH row title too long: \(title)")
            } else {
                #expect(title.split(separator: " ").count <= 4, "EN row title too many words: \(title)")
            }
        }
    }
}
