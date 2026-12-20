import Foundation
import Testing
@testable import MossKit

private actor WebRecordingRunner: CommandRunner {
    private let reply: CommandResult
    private(set) var recordedArgs: [[String]] = []

    init(_ reply: CommandResult) {
        self.reply = reply
    }

    func run(_ executable: String, _ arguments: [String], timeout: Double) async throws -> CommandResult {
        recordedArgs.append(arguments)
        return reply
    }

    func run(_ executable: String, _ arguments: [String], stdin: Data?, timeout: Double) async throws -> CommandResult {
        try await run(executable, arguments, timeout: timeout)
    }
}

private actor OpenedBox {
    var urls: [URL] = []
    func record(_ url: URL) { urls.append(url) }
}

@Suite struct WebConsoleTests {
    @Test func openWebConsoleInvokesPrintUrlAndOpensLoopbackAddress() async throws {
        let token = String(repeating: "a", count: 64)
        let expected = "http://127.0.0.1:17420/auth?token=\(token)"
        let runner = WebRecordingRunner(CommandResult(status: 0, stdout: Data((expected + "\n").utf8), stderr: ""))
        let client = MossClient(executable: "/usr/local/bin/cc-moss", runner: runner)
        let box = OpenedBox()

        let url = try await client.openWebConsole { opened in
            await box.record(opened)
            return true
        }

        let calls = await runner.recordedArgs
        #expect(calls == [["moss", "web", "--print-url"]])
        #expect(url.absoluteString == expected)
        #expect(await box.urls == [url])
    }

    @Test func openWebConsoleAppendsEncodedNextPathDeepLinkCleanly() async throws {
        let token = String(repeating: "c", count: 64)
        let base = "http://127.0.0.1:17420/auth?token=\(token)"
        let expected = "\(base)&next=%2Fstatus%3Ftab%3Dmesh"
        let runner = WebRecordingRunner(CommandResult(status: 0, stdout: Data((base + "\n").utf8), stderr: ""))
        let client = MossClient(executable: "/usr/local/bin/cc-moss", runner: runner)
        let box = OpenedBox()

        let url = try await client.openWebConsole(nextPath: MeshRuntimeStatus.consoleNextPath) { opened in
            await box.record(opened)
            return true
        }

        let calls = await runner.recordedArgs
        #expect(calls == [["moss", "web", "--print-url"]])
        #expect(url.absoluteString == expected)
        #expect(await box.urls == [url])
    }

    @Test func webConsoleDeepLinkBuilderEncodesReplacesAndRejectsUnsafeNextPaths() throws {
        let token = String(repeating: "d", count: 64)
        let base = try #require(URL(string: "http://127.0.0.1:17420/auth?token=\(token)"))

        // Nil or blank nextPath leaves base URL unchanged
        #expect(MossClient.webConsoleURL(base: base, nextPath: nil).absoluteString == base.absoluteString)
        #expect(MossClient.webConsoleURL(base: base, nextPath: "   ").absoluteString == base.absoluteString)

        // Encodes `/`, `?`, `=`, `&` strictly per RFC 3986
        let meshURL = MossClient.webConsoleURL(base: base, nextPath: "/status?tab=mesh")
        #expect(meshURL.absoluteString == "http://127.0.0.1:17420/auth?token=\(token)&next=%2Fstatus%3Ftab%3Dmesh")

        let multiParam = MossClient.webConsoleURL(base: base, nextPath: "/status?tab=mesh&peer=host-a")
        #expect(
            multiParam.absoluteString
                == "http://127.0.0.1:17420/auth?token=\(token)&next=%2Fstatus%3Ftab%3Dmesh%26peer%3Dhost-a"
        )

        // Replaces any pre-existing `next` query item without duplicating
        let replaced = MossClient.webConsoleURL(base: meshURL, nextPath: "/status?tab=overview")
        #expect(replaced.absoluteString == "http://127.0.0.1:17420/auth?token=\(token)&next=%2Fstatus%3Ftab%3Doverview")

        // Rejects unsafe open-redirect or header-injection nextPath candidates
        for unsafe in [
            "",
            "   ",
            "status?tab=mesh",
            "//evil.example/steal",
            "https://evil.example/status",
            "/\\evil.example",
            "/https://evil.example",
            "/status with spaces",
            "/status\r\nSet-Cookie: a=1",
            "/status\u{0000}tab=mesh",
        ] {
            #expect(MossClient.sanitizeConsoleNextPath(unsafe) == nil)
            #expect(MossClient.webConsoleURL(base: base, nextPath: unsafe).absoluteString == base.absoluteString)
        }

        // Non-loopback base URL is still rejected even with a valid nextPath
        #expect(
            MossClient.parseLoopbackConsoleURL(
                "https://evil.example:17420/auth?token=\(token)",
                nextPath: "/status?tab=mesh"
            ) == nil
        )
    }

    @Test func openWebConsoleThrowsWhenOpenerReturnsFalse() async {
        let token = String(repeating: "b", count: 64)
        let expected = "http://127.0.0.1:17420/auth?token=\(token)"
        let runner = WebRecordingRunner(CommandResult(status: 0, stdout: Data((expected + "\n").utf8), stderr: ""))
        let client = MossClient(executable: "/usr/local/bin/cc-moss", runner: runner)
        let box = OpenedBox()

        do {
            _ = try await client.openWebConsole { opened in
                await box.record(opened)
                return false
            }
            Issue.record("Expected openWebConsole to throw when opener returns false")
        } catch let MossClient.Failure.command(message) {
            #expect(!message.isEmpty)
        } catch {
            Issue.record("Unexpected error: \(error)")
        }

        #expect(await box.urls.map(\.absoluteString) == [expected])
    }

    @Test func webConsoleURLRejectsNonLoopbackOrMalformedDestinations() async {
        for bad in [
            "https://evil.example/auth?token=abc",
            "http://evil.example:17420/auth?token=abc",
            "http://evil.example\\@127.0.0.1:17420/auth",
            "http://user@127.0.0.1:17420/auth",
            "http://user:pass@127.0.0.1:17420/auth",
            "http://127.0.0.1:80/auth",
            "http://127.0.0.1/auth",
            "http://127.0.0.1:17420/other",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "",
        ] {
            let runner = WebRecordingRunner(CommandResult(status: 0, stdout: Data(bad.utf8), stderr: ""))
            let client = MossClient(executable: "/usr/local/bin/cc-moss", runner: runner)
            do {
                _ = try await client.webConsoleURL()
                Issue.record("Expected rejection for \(bad)")
            } catch let failure as MossClient.Failure {
                if case .unreadable = failure {
                    // Expected
                } else {
                    Issue.record("Unexpected failure kind for \(bad): \(failure)")
                }
            } catch {
                Issue.record("Unexpected error for \(bad): \(error)")
            }
        }
    }

    @Test func slackStatusDecodesWithNewBotAvatarFields() throws {
        let json = """
        {
          "schema": 1,
          "connected": true,
          "workspace_name": "Demo",
          "bot_user_id": "U0BOT12345",
          "bot_name": "moss",
          "bot_display_name": "Moss",
          "bot_avatar_file": "bot-avatar.png",
          "owner_user_id": "U0123456789",
          "keychain_locked": false,
          "file_scopes_ready": true,
          "pending_skill_proposals": 1,
          "pending_step_up_count": 2
        }
        """
        let status = try SlackStatus.decode(Data(json.utf8))
        #expect(status.connected == true)
        #expect(status.botUserId == "U0BOT12345")
        #expect(status.botName == "moss")
        #expect(status.pendingApprovalCount == 3)
    }

    @Test func mossStatusDecodesWebEnabledWithBackwardsCompatDefault() throws {
        let withExplicitFalse = """
        {"schema":1,"enabled":true,"running":true,"daemon_running":true,"mode":"host","web_enabled":false}
        """
        let decodedOff = try MossStatus.decode(Data(withExplicitFalse.utf8))
        #expect(decodedOff.mode == .host)
        #expect(decodedOff.webEnabled == false)

        let olderCli = """
        {"schema":1,"enabled":true,"running":true,"daemon_running":true,"mode":"host"}
        """
        let decodedDefault = try MossStatus.decode(Data(olderCli.utf8))
        #expect(decodedDefault.webEnabled == true)
    }

    @Test func webConsoleAvailabilityUnlocksStewardAndGuardsDaemonAndConfig() {
        // 1. CLI missing -> disabled
        let noCli = WebConsoleAvailability.evaluate(status: nil, cliAvailable: false, lang: .zh)
        #expect(noCli.enabled == false)
        #expect(noCli.reason?.contains("cc-moss") == true)

        // 2. Loading (status == nil) -> fail-closed disabled
        let loading = WebConsoleAvailability.evaluate(status: nil, cliAvailable: true, lang: .en)
        #expect(loading.enabled == false)
        #expect(loading.reason?.isEmpty == false)

        // 3. Moss turned off with running daemon + web.enabled -> enabled (universal console)!
        let mossOff = WebConsoleAvailability.evaluate(
            status: MossStatus(enabled: false, running: false, daemonRunning: true, mode: .steward, webEnabled: true),
            lang: .zh
        )
        #expect(mossOff.enabled == true)
        #expect(mossOff.reason == nil)

        // 4. Steward mode with running daemon + web.enabled -> enabled!
        let steward = WebConsoleAvailability.evaluate(
            status: MossStatus(enabled: true, running: true, daemonRunning: true, mode: .steward, webEnabled: true),
            lang: .en
        )
        #expect(steward.enabled == true)
        #expect(steward.reason == nil)

        // 5. Daemon stopped -> disabled
        let noDaemon = WebConsoleAvailability.evaluate(
            status: MossStatus(enabled: true, running: false, daemonRunning: false, mode: .host, webEnabled: true),
            lang: .zh
        )
        #expect(noDaemon.enabled == false)
        #expect(noDaemon.reason?.contains("后台服务") == true)

        // 6. web.enabled = false -> disabled
        let webOff = WebConsoleAvailability.evaluate(
            status: MossStatus(enabled: true, running: true, daemonRunning: true, mode: .host, webEnabled: false),
            lang: .en
        )
        #expect(webOff.enabled == false)
        #expect(webOff.reason == "Web console is turned off in Settings.")
        let webOffZH = WebConsoleAvailability.evaluate(
            status: MossStatus(enabled: true, running: true, daemonRunning: true, mode: .host, webEnabled: false),
            lang: .zh
        )
        #expect(webOffZH.reason == "已在设置中关闭 Web 控制台。")

        // 7. Full moss-kube active + daemon running + web.enabled = true -> enabled!
        let ready = WebConsoleAvailability.evaluate(
            status: MossStatus(enabled: true, running: true, daemonRunning: true, mode: .host, webEnabled: true),
            lang: .zh
        )
        #expect(ready.enabled == true)
        #expect(ready.reason == nil)
    }
}
