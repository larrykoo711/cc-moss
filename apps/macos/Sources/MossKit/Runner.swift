import Foundation

public struct CommandResult: Equatable, Sendable {
    public var status: Int32
    public var stdout: Data
    public var stderr: String

    public init(status: Int32, stdout: Data, stderr: String) {
        self.status = status
        self.stdout = stdout
        self.stderr = stderr
    }
}

public enum RunError: Error, Equatable {
    case timedOut(seconds: Double)
    case launchFailed(String)
}

/// Runs a command. The app talks to cc-moss only through this, so tests can
/// swap in a fake.
public protocol CommandRunner: Sendable {
    func run(_ executable: String, _ arguments: [String], timeout: Double) async throws -> CommandResult
    func run(_ executable: String, _ arguments: [String], stdin: Data?, timeout: Double) async throws -> CommandResult
}

public extension CommandRunner {
    func run(_ executable: String, _ arguments: [String], stdin: Data?, timeout: Double) async throws -> CommandResult {
        try await run(executable, arguments, timeout: timeout)
    }
}

/// The PATH a command gets: the executable's own folder, Homebrew, standard
/// user CLI install directories (`~/.local/bin`, Antigravity, Claude Code),
/// then the inherited and system paths. When launched from Finder/Dock with a
/// minimal PATH and embedded `cc-moss-cli`, this ensures `tmux`, `claude`, and
/// `agy` are always found.
public func augmentedPath(
    for executable: String,
    current: String?,
    home: String = NSHomeDirectory()
) -> String {
    var dirs = [
        (executable as NSString).deletingLastPathComponent,
        "/opt/homebrew/bin",
        "/usr/local/bin",
    ]
    if !home.isEmpty {
        dirs += [
            (home as NSString).appendingPathComponent(".local/bin"),
            (home as NSString).appendingPathComponent(".gemini/antigravity-cli/bin"),
            (home as NSString).appendingPathComponent(".claude/local"),
        ]
    }
    dirs += (current ?? "").split(separator: ":").map(String.init)
    dirs += ["/usr/bin", "/bin", "/usr/sbin", "/sbin"]
    var seen = Set<String>()
    return dirs.filter { !$0.isEmpty && seen.insert($0).inserted }.joined(separator: ":")
}

public struct ProcessRunner: CommandRunner {
    public var environment: [String: String]

    public init(environment: [String: String] = ProcessInfo.processInfo.environment) {
        self.environment = environment
    }

    public func run(_ executable: String, _ arguments: [String], timeout: Double) async throws -> CommandResult {
        try await run(executable, arguments, stdin: nil, timeout: timeout)
    }

    public func run(_ executable: String, _ arguments: [String], stdin: Data?, timeout: Double) async throws -> CommandResult {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: executable)
        process.arguments = arguments
        var env = environment
        env["PATH"] = augmentedPath(for: executable, current: env["PATH"])
        process.environment = env
        let out = Pipe(), err = Pipe()
        process.standardOutput = out
        process.standardError = err
        let inputPipe: Pipe?
        if stdin != nil {
            let pipe = Pipe()
            _ = fcntl(pipe.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
            process.standardInput = pipe
            inputPipe = pipe
        } else {
            process.standardInput = FileHandle.nullDevice
            inputPipe = nil
        }

        // Read both pipes while the process runs: a full pipe would block it.
        // On threads of their own: a blocking read on Swift's few shared
        // threads starves everything else, the timeout included (CI has three).
        let outData = Once<Data>(), errData = Once<Data>()
        Thread.detachNewThread { outData.fire(out.fileHandleForReading.readDataToEndOfFile()) }
        Thread.detachNewThread { errData.fire(err.fileHandleForReading.readDataToEndOfFile()) }
        let exited = Once<Void>(), timedOut = Once<Void>()
        process.terminationHandler = { _ in exited.fire(()) }
        do {
            try process.run()
        } catch {
            try? inputPipe?.fileHandleForWriting.close()
            try? inputPipe?.fileHandleForReading.close()
            throw RunError.launchFailed("\(error.localizedDescription)")
        }
        if let stdin, let inputPipe {
            Thread.detachNewThread {
                try? inputPipe.fileHandleForWriting.write(contentsOf: stdin)
                try? inputPipe.fileHandleForWriting.close()
            }
        }
        // Too slow, or nobody wants the answer any more: stop the command, then
        // still wait for it to end. Asking a running process for its exit
        // status raises an exception that takes the whole app down.
        let child = Child(process: process)
        let timer = DispatchWorkItem {
            if !exited.isSet { timedOut.fire(()); child.stop() }
        }
        DispatchQueue.global().asyncAfter(deadline: .now() + timeout, execute: timer)
        await withTaskCancellationHandler { await exited.value() } onCancel: { child.stop() }
        timer.cancel()
        let stdout = await outData.value()
        let stderr = String(decoding: await errData.value(), as: UTF8.self)
        if timedOut.isSet { throw RunError.timedOut(seconds: timeout) }
        try Task.checkCancellation()
        return CommandResult(status: process.terminationStatus, stdout: stdout, stderr: stderr)
    }
}

/// A value that arrives once, from whichever thread has it; any number of
/// tasks can wait for it.
private final class Once<Value: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var stored: Value?
    private var waiters: [CheckedContinuation<Value, Never>] = []

    var isSet: Bool { lock.withLock { stored != nil } }

    /// The first value wins.
    func fire(_ value: Value) {
        let waiting: [CheckedContinuation<Value, Never>] = lock.withLock {
            guard stored == nil else { return [] }
            stored = value
            defer { waiters = [] }
            return waiters
        }
        waiting.forEach { $0.resume(returning: value) }
    }

    func value() async -> Value {
        await withCheckedContinuation { (c: CheckedContinuation<Value, Never>) in
            let ready: Value? = lock.withLock {
                if stored == nil { waiters.append(c) }
                return stored
            }
            if let ready { c.resume(returning: ready) }
        }
    }
}

/// The running process, handed to the timer and the cancel handler.
private struct Child: @unchecked Sendable {
    let process: Process
    func stop() { if process.isRunning { process.terminate() } }
}

/// Synchronous subprocess runner with wall-clock timeout (`SIGTERM`, grace window, then `SIGKILL`)
/// and a dedicated stderr draining thread so a full pipe or hung child can never deadlock the caller.
public enum BoundedSubprocess {
    public static let maxStderrBytes = 64 * 1024

    public enum Outcome: Equatable, Sendable {
        case exited(status: Int32, stderr: String)
        case timedOut(seconds: TimeInterval, stderr: String)
        case launchFailed(String)
    }

    private final class Buffer: @unchecked Sendable {
        private let lock = NSLock()
        private var data = Data()
        private let limit: Int

        init(limit: Int = BoundedSubprocess.maxStderrBytes) {
            self.limit = limit
        }

        func append(_ chunk: Data) {
            lock.withLock {
                guard data.count < limit else { return }
                data.append(chunk.prefix(limit - data.count))
            }
        }

        func string() -> String {
            lock.withLock { String(decoding: data, as: UTF8.self) }
        }
    }

    public static func run(
        executable: String,
        arguments: [String],
        environment: [String: String]? = nil,
        timeout: TimeInterval = 15,
        killGrace: TimeInterval = 1
    ) -> Outcome {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: executable)
        process.arguments = arguments
        if let environment { process.environment = environment }
        process.standardInput = FileHandle.nullDevice
        process.standardOutput = FileHandle.nullDevice
        let errPipe = Pipe()
        process.standardError = errPipe

        let exited = DispatchSemaphore(value: 0)
        process.terminationHandler = { _ in exited.signal() }

        do {
            try process.run()
        } catch {
            try? errPipe.fileHandleForReading.close()
            try? errPipe.fileHandleForWriting.close()
            return .launchFailed(error.localizedDescription)
        }

        let errBuffer = Buffer()
        let errDone = DispatchSemaphore(value: 0)
        let readHandle = errPipe.fileHandleForReading
        // The reader thread exclusively owns `readHandle` and closes it in `defer`,
        // using throwing `read(upToCount:)` so bad-descriptor or pipe errors never raise
        // an uncatchable Objective-C exception.
        Thread.detachNewThread {
            defer {
                try? readHandle.close()
                errDone.signal()
            }
            while true {
                guard let chunk = try? readHandle.read(upToCount: 4096), !chunk.isEmpty else { break }
                errBuffer.append(chunk)
            }
        }

        let waitResult = exited.wait(timeout: .now() + max(timeout, 0))
        if waitResult == .success {
            _ = errDone.wait(timeout: .now() + 1.0)
            return .exited(status: process.terminationStatus, stderr: errBuffer.string())
        }

        // Timed out: escalate SIGTERM -> killGrace -> SIGKILL so callers never hang forever.
        let pid = process.processIdentifier
        if process.isRunning {
            process.terminate()
        }
        if exited.wait(timeout: .now() + max(killGrace, 0)) == .timedOut {
            if process.isRunning, pid > 0 {
                _ = Darwin.kill(pid, SIGKILL)
            }
            _ = exited.wait(timeout: .now() + 2.0)
        }
        _ = errDone.wait(timeout: .now() + 0.25)
        return .timedOut(seconds: timeout, stderr: errBuffer.string())
    }
}

/// Answers every command with the same output. Used for demo screenshots
/// and tests, never to talk to a real cc-moss.
public struct CannedRunner: CommandRunner {
    public var result: CommandResult

    public init(stdout: Data, status: Int32 = 0, stderr: String = "") {
        result = CommandResult(status: status, stdout: stdout, stderr: stderr)
    }

    public func run(_ executable: String, _ arguments: [String], timeout: Double) async throws -> CommandResult {
        result
    }
}
