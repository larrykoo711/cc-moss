import Foundation
import Testing
@testable import MossKit

@Suite struct RunnerTests {
    @Test func augmentsPath() {
        let path = augmentedPath(for: "/home/u/.cargo/bin/cc-moss", current: "/usr/bin:/bin", home: "/home/u")
        #expect(path == "/home/u/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:/home/u/.local/bin:/home/u/.gemini/antigravity-cli/bin:/home/u/.claude/local:/usr/bin:/bin:/usr/sbin:/sbin")
    }

    @Test func capturesOutputAndStatus() async throws {
        let r = try await ProcessRunner().run("/bin/sh", ["-c", "echo out; echo err >&2; exit 3"], timeout: 5)
        #expect(r.status == 3)
        #expect(String(decoding: r.stdout, as: UTF8.self) == "out\n")
        #expect(r.stderr == "err\n")
    }

    @Test func passesAugmentedPathToTheChild() async throws {
        let r = try await ProcessRunner(environment: ["PATH": "/usr/bin:/bin"]).run("/bin/sh", ["-c", "echo $PATH"], timeout: 5)
        #expect(String(decoding: r.stdout, as: UTF8.self).hasPrefix("/bin:/opt/homebrew/bin:/usr/local/bin:"))
    }

    @Test func timesOut() async {
        let started = Date()
        await #expect(throws: RunError.timedOut(seconds: 0.5)) {
            _ = try await ProcessRunner().run("/bin/sleep", ["30"], timeout: 0.5)
        }
        #expect(Date().timeIntervalSince(started) < 5)
    }

    /// Leaving a settings page cancels its load while the command still runs:
    /// the child is stopped and the call ends with a cancellation, rather than
    /// asking a running process for its exit status (which aborts the app).
    @Test func cancellingStopsTheCommand() async {
        let started = Date()
        let run = Task { try await ProcessRunner().run("/bin/sleep", ["30"], timeout: 20) }
        try? await Task.sleep(nanoseconds: 200_000_000)
        run.cancel()
        await #expect(throws: CancellationError.self) { _ = try await run.value }
        #expect(Date().timeIntervalSince(started) < 5)
    }

    /// More slow commands at once than the machine has cores (CI has three):
    /// waiting on one must not hold a thread the others need to time out.
    @Test func manySlowCommandsAllTimeOut() async {
        let started = Date()
        await withTaskGroup(of: Bool.self) { group in
            for _ in 0..<(ProcessInfo.processInfo.activeProcessorCount + 2) {
                group.addTask {
                    do {
                        _ = try await ProcessRunner().run("/bin/sleep", ["30"], timeout: 0.5)
                        return false
                    } catch {
                        return error as? RunError == .timedOut(seconds: 0.5)
                    }
                }
            }
            for await timedOut in group { #expect(timedOut) }
        }
        #expect(Date().timeIntervalSince(started) < 5)
    }

    @Test func launchFailureThrowsAndDoesNotLeakDescriptors() async {
        func openFDCount() -> Int {
            (try? FileManager.default.contentsOfDirectory(atPath: "/dev/fd").count) ?? 0
        }

        // Warm up any one-time Foundation runtime descriptors first.
        do {
            _ = try await ProcessRunner().run("/nonexistent/cc-moss-missing-binary", [], stdin: Data("hi".utf8), timeout: 2)
            Issue.record("Expected launchFailed")
        } catch let error as RunError {
            if case .launchFailed = error {
                // expected
            } else {
                Issue.record("Expected launchFailed, got \(error)")
            }
        } catch {
            Issue.record("Unexpected error: \(error)")
        }

        let before = openFDCount()
        let iterations = 24
        for i in 0..<iterations {
            do {
                let input: Data? = (i % 2 == 0) ? Data("payload".utf8) : nil
                _ = try await ProcessRunner().run("/nonexistent/cc-moss-missing-binary", [], stdin: input, timeout: 2)
                Issue.record("Expected launchFailed on iteration \(i)")
            } catch let error as RunError {
                if case .launchFailed = error {
                    // expected
                } else {
                    Issue.record("Expected launchFailed, got \(error)")
                }
            } catch {
                Issue.record("Unexpected error: \(error)")
            }
        }
        let after = openFDCount()
        // Each leaked spawn would leave 4–6 open pipe FDs (96–144 FDs across 24 runs).
        #expect(after - before < 16, "FD count jumped from \(before) to \(after) across \(iterations) failed launches")
    }

    @Test func escalatesToSigkillWhenChildIgnoresSigterm() async {
        let started = Date()
        let runner = ProcessRunner(killGrace: 0.2)
        await #expect(throws: RunError.timedOut(seconds: 0.25)) {
            _ = try await runner.run("/bin/sh", ["-c", "trap '' TERM; exec /bin/sleep 30"], timeout: 0.25)
        }
        #expect(Date().timeIntervalSince(started) < 2.5)
    }

    @Test func capsRunawayStdoutAndStderrWithoutDeadlocking() async throws {
        let runner = ProcessRunner(maxOutputBytes: 4096)
        let r = try await runner.run(
            "/bin/sh",
            ["-c", "head -c 32768 /dev/zero | tr '\\0' 'o'; head -c 32768 /dev/zero | tr '\\0' 'e' >&2"],
            timeout: 5
        )
        #expect(r.status == 0)
        #expect(r.stdout.count == 4096)
        #expect(r.stderr.utf8.count == 4096)
    }

    // MARK: - BoundedSubprocess (T3.2)

    @Test func boundedSubprocessCapturesExitAndStderr() {
        let outcome = BoundedSubprocess.run(
            executable: "/bin/sh",
            arguments: ["-c", "echo bad >&2; exit 2"],
            timeout: 5
        )
        #expect(outcome == .exited(status: 2, stderr: "bad\n"))
    }

    @Test func boundedSubprocessTerminatesHungChildOnTimeout() {
        let started = Date()
        let outcome = BoundedSubprocess.run(
            executable: "/bin/sleep",
            arguments: ["30"],
            timeout: 0.3,
            killGrace: 0.2
        )
        let elapsed = Date().timeIntervalSince(started)
        if case let .timedOut(seconds, _) = outcome {
            #expect(seconds == 0.3)
        } else {
            Issue.record("Expected .timedOut, got \(outcome)")
        }
        #expect(elapsed < 2.0)
    }

    @Test func boundedSubprocessForceKillsChildIgnoringSigterm() {
        let started = Date()
        let outcome = BoundedSubprocess.run(
            executable: "/bin/sh",
            arguments: ["-c", "trap '' TERM; exec /bin/sleep 30"],
            timeout: 0.2,
            killGrace: 0.2
        )
        let elapsed = Date().timeIntervalSince(started)
        if case let .timedOut(seconds, _) = outcome {
            #expect(seconds == 0.2)
        } else {
            Issue.record("Expected .timedOut after SIGKILL fallback, got \(outcome)")
        }
        #expect(elapsed < 2.0)
    }

    @Test func boundedSubprocessHandlesMissingExecutable() {
        let outcome = BoundedSubprocess.run(
            executable: "/nonexistent/cc-moss-missing-binary",
            arguments: [],
            timeout: 2
        )
        if case let .launchFailed(message) = outcome {
            #expect(!message.isEmpty)
        } else {
            Issue.record("Expected .launchFailed, got \(outcome)")
        }
    }

    @Test func boundedSubprocessCapsLargeStderrWithoutCrashing() {
        // Emit >128KB to stderr (more than double `maxStderrBytes`) and exit cleanly:
        // reader thread must keep draining to EOF so the child never blocks on a full pipe,
        // while capping retained memory to `BoundedSubprocess.maxStderrBytes`.
        let outcome = BoundedSubprocess.run(
            executable: "/bin/sh",
            arguments: ["-c", "head -c 140000 /dev/zero | tr '\\0' 'x' >&2"],
            timeout: 5
        )
        if case let .exited(status, stderr) = outcome {
            #expect(status == 0)
            #expect(stderr.utf8.count == BoundedSubprocess.maxStderrBytes)
        } else {
            Issue.record("Expected .exited with capped stderr, got \(outcome)")
        }
    }

    @Test func boundedSubprocessTimeoutPreservesPartialStderrWithoutClosingRace() {
        let started = Date()
        let outcome = BoundedSubprocess.run(
            executable: "/bin/sh",
            arguments: ["-c", "echo partial-err >&2; exec /bin/sleep 30"],
            timeout: 0.3,
            killGrace: 0.2
        )
        let elapsed = Date().timeIntervalSince(started)
        if case let .timedOut(seconds, stderr) = outcome {
            #expect(seconds == 0.3)
            #expect(stderr.contains("partial-err"))
        } else {
            Issue.record("Expected .timedOut with partial stderr, got \(outcome)")
        }
        #expect(elapsed < 2.0)
    }
}

/// Answers `ls --json` with canned output.
struct FakeRunner: CommandRunner {
    var result: CommandResult
    func run(_ executable: String, _ arguments: [String], timeout: Double) async throws -> CommandResult { result }
}

@Suite struct ClientTests {
    @Test func reportsTheFirstErrorLine() async {
        let client = MossClient(executable: "/x/cc-moss", runner: FakeRunner(result: .init(status: 1, stdout: Data(), stderr: "\ncc-moss: registry is locked\nmore\n")))
        await #expect(throws: MossClient.Failure.command("cc-moss: registry is locked")) {
            _ = try await client.snapshot()
        }
    }

    @Test func newerSchemaIsItsOwnFailure() async {
        let client = MossClient(executable: "/x/cc-moss", runner: FakeRunner(result: .init(status: 0, stdout: snapshotData([], schema: 3), stderr: "")))
        await #expect(throws: MossClient.Failure.newerSchema(3)) {
            _ = try await client.snapshot()
        }
    }

    @Test func versionIsTheLastWord() async throws {
        let client = MossClient(executable: "/x/cc-moss", runner: FakeRunner(result: .init(status: 0, stdout: Data("cc-moss 0.2.0\n".utf8), stderr: "")))
        #expect(try await client.version() == "0.2.0")
    }

    @Test func decodesUpdateInfo() throws {
        let json = #"{"schema":1,"current":"0.1.1","latest":"0.2.0","available":true,"notes":"https://example.com/tag/v0.2.0"}"#
        let info = try UpdateInfo.decode(Data(json.utf8))
        #expect(info.available && info.latest == "0.2.0" && info.notes != nil)
        #expect(throws: SnapshotError.newerSchema(2)) {
            try UpdateInfo.decode(Data(#"{"schema":2}"#.utf8))
        }
    }
}
