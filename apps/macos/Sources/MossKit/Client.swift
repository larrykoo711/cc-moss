import Foundation
import OSLog

/// The app's only way to the session registry: the cc-moss CLI.
public struct MossClient: Sendable {
    public var executable: String
    public var runner: CommandRunner
    public var timeout: Double

    public init(executable: String, runner: CommandRunner = ProcessRunner(), timeout: Double = 10) {
        self.executable = executable
        self.runner = runner
        self.timeout = timeout
    }

    public enum Failure: Error, Equatable {
        /// cc-moss ran and said no; `message` is the first line it printed.
        case command(String)
        case newerSchema(Int)
        case unreadable(String)
        case timedOut
    }

    public func snapshot() async throws -> Snapshot {
        let signpostID = MossLog.ipcSignposter.makeSignpostID()
        let interval = MossLog.ipcSignposter.beginInterval("cli.snapshot", id: signpostID)
        let started = ContinuousClock.now
        defer { MossLog.ipcSignposter.endInterval("cli.snapshot", interval) }

        let result: CommandResult
        do {
            result = try await runner.run(executable, ["ls", "--json"], timeout: timeout)
        } catch RunError.timedOut {
            let elapsedMs = Self.elapsedMilliseconds(since: started)
            MossLog.ipc.error("cli.snapshot timed out after \(elapsedMs, privacy: .public)ms")
            if runner is ProcessRunner {
                emitDebugEvent(component: "ui", level: "error", event: "ipc_timeout", reason: "ls", durationMs: elapsedMs)
            }
            throw Failure.timedOut
        } catch {
            let elapsedMs = Self.elapsedMilliseconds(since: started)
            MossLog.ipc.error("cli.snapshot launch error after \(elapsedMs, privacy: .public)ms: \(String(describing: error), privacy: .private)")
            if runner is ProcessRunner {
                emitDebugEvent(component: "ui", level: "error", event: "ipc_error", reason: "ls", durationMs: elapsedMs)
            }
            throw Failure.command("\(error)")
        }
        let elapsedMs = Self.elapsedMilliseconds(since: started)
        guard result.status == 0 else {
            let out = String(decoding: result.stdout, as: UTF8.self)
            let message = firstLine(result.stderr)
                ?? extractJSONError(from: out)
                ?? L.t("cc-moss exited with \(result.status)", "cc-moss 退出码 \(result.status)")
            MossLog.ipc.error("cli.snapshot failed status=\(result.status, privacy: .public) duration=\(elapsedMs, privacy: .public)ms message=\(message, privacy: .private)")
            if runner is ProcessRunner {
                emitDebugEvent(
                    component: "ui",
                    level: "error",
                    event: "ipc_exit_nonzero",
                    reason: "ls:status=\(result.status)",
                    durationMs: elapsedMs
                )
            }
            throw Failure.command(message)
        }
        if elapsedMs > 1500 {
            MossLog.ipc.notice("cli.snapshot slow duration=\(elapsedMs, privacy: .public)ms")
        }
        do {
            return try Snapshot.decode(result.stdout)
        } catch SnapshotError.newerSchema(let n) {
            throw Failure.newerSchema(n)
        } catch {
            MossLog.ipc.error("cli.snapshot unreadable payload: \(String(describing: error), privacy: .private)")
            throw Failure.unreadable("\(error)")
        }
    }
}

extension MossClient {
    /// `0.1.1`, from `cc-moss --version`.
    public func version() async throws -> String {
        let out = try await plain(["--version"])
        return out.split(separator: " ").last.map(String.init) ?? out
    }

    /// Is there a newer cc-moss? From `cc-moss update --check --json`.
    public func updateInfo() async throws -> UpdateInfo {
        let out = try await plain(["update", "--check", "--json"], timeout: 20)
        do {
            return try UpdateInfo.decode(Data(out.utf8))
        } catch {
            throw Failure.unreadable("\(error)")
        }
    }

    /// A setting the CLI owns (`cc-moss config get <key> --json`), e.g. `ui.language`.
    public func config(_ key: String) async throws -> String {
        try ConfigValue.decode(Data(try await plain(["config", "get", key, "--json"]).utf8))
    }

    /// Change it through the CLI, which keeps the file's comments and layout.
    public func setConfig(_ key: String, _ value: String) async throws {
        _ = try ConfigValue.decode(Data(try await plain(["config", "set", key, value, "--json"]).utf8))
    }

    /// `cc-moss slack directory [--refresh] --json` (schema 1).
    public func slackDirectory(refresh: Bool = false) async throws -> SlackDirectory {
        var args = ["slack", "directory"]
        if refresh { args.append("--refresh") }
        args.append("--json")
        let out = try await plain(args, timeout: refresh ? 30 : 15)
        return try SlackDirectory.decode(Data(out.utf8))
    }

    /// Ask `cc-moss moss web --print-url` for the authenticated loopback Web Console URL.
    /// Rejects any non-loopback or non-HTTP URL fail-closed. When `nextPath` is a safe
    /// relative console path (e.g. `"/status?tab=mesh"`), appends it as a strictly
    /// percent-encoded `next=` query parameter.
    public func webConsoleURL(nextPath: String? = nil) async throws -> URL {
        let out = try await plain(["moss", "web", "--print-url"])
        guard let url = Self.parseLoopbackConsoleURL(out, nextPath: nextPath) else {
            throw Failure.unreadable(
                L.t("Unexpected console address.", "控制台地址格式不对。")
            )
        }
        return url
    }

    /// Resolve the Web Console URL via `cc-moss moss web --print-url` and open it with `opener`.
    @discardableResult
    public func openWebConsole(
        nextPath: String? = nil,
        using opener: @Sendable (URL) async -> Bool
    ) async throws -> URL {
        let url = try await webConsoleURL(nextPath: nextPath)
        guard await opener(url) else {
            throw Failure.command(
                L.t("Couldn't open the console in your browser.", "没能在浏览器里打开控制台。")
            )
        }
        return url
    }

    private static let rfc3986Unreserved = CharacterSet(
        charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~"
    )

    /// Validates a relative Web Console deep-link path (e.g. `"/status?tab=mesh"`).
    /// Mirrors the Rust server's `sanitize_auth_next` contract: accepts only ASCII-graphic
    /// local relative paths (`<= 512` bytes) starting with a single `"/"`, rejecting `"//"`,
    /// backslashes, whitespace/control/non-ASCII characters, or embedded `"://"` schemes.
    public static func sanitizeConsoleNextPath(_ raw: String?) -> String? {
        guard let raw else { return nil }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty,
              trimmed.utf8.count <= 512,
              trimmed.hasPrefix("/"),
              !trimmed.hasPrefix("//"),
              !trimmed.contains("\\"),
              trimmed.utf8.allSatisfy({ $0 >= 0x21 && $0 <= 0x7E })
        else {
            return nil
        }
        let pathOnly = trimmed.split(maxSplits: 1, whereSeparator: { $0 == "?" || $0 == "#" }).first ?? Substring(trimmed)
        guard !pathOnly.contains("://") else {
            return nil
        }
        return trimmed
    }

    /// Appends (or replaces) a strictly percent-encoded `next=` query parameter on a validated
    /// `/auth` loopback URL when `nextPath` is a safe relative path; returns `base` unchanged
    /// when `nextPath` is `nil` or fails validation.
    public static func webConsoleURL(base: URL, nextPath: String?) -> URL {
        guard let safeNext = sanitizeConsoleNextPath(nextPath),
              let encodedNext = safeNext.addingPercentEncoding(withAllowedCharacters: rfc3986Unreserved),
              var comps = URLComponents(url: base, resolvingAgainstBaseURL: false)
        else {
            return base
        }
        var items = (comps.percentEncodedQueryItems ?? []).filter { $0.name != "next" }
        items.append(URLQueryItem(name: "next", value: encodedNext))
        comps.percentEncodedQueryItems = items
        return comps.url ?? base
    }

    static func parseLoopbackConsoleURL(_ raw: String, nextPath: String? = nil) -> URL? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty,
              !trimmed.contains(where: \.isNewline),
              !trimmed.contains("\\"),
              let url = URL(string: trimmed),
              let comps = URLComponents(url: url, resolvingAgainstBaseURL: false),
              url.scheme?.lowercased() == "http",
              url.user == nil,
              url.password == nil,
              comps.user == nil,
              comps.password == nil,
              let host = url.host?.lowercased(),
              host == "127.0.0.1" || host == "localhost" || host == "::1",
              let port = url.port,
              port >= 1024,
              url.path == "/auth"
        else {
            return nil
        }
        return webConsoleURL(base: url, nextPath: nextPath)
    }

    /// Run a command and return its output, or its error line as a failure.
    func plain(_ args: [String], stdin: Data? = nil, timeout: Double? = nil) async throws -> String {
        let subcommand = Self.subcommandLabel(for: args)
        let isDebugCommand = args.first == "debug"
        let signpostID = MossLog.ipcSignposter.makeSignpostID()
        let interval = MossLog.ipcSignposter.beginInterval("cli.plain", id: signpostID, "\(subcommand, privacy: .public)")
        let started = ContinuousClock.now
        defer { MossLog.ipcSignposter.endInterval("cli.plain", interval) }

        let r: CommandResult
        do {
            if let stdin {
                r = try await runner.run(executable, args, stdin: stdin, timeout: timeout ?? self.timeout)
            } else {
                r = try await runner.run(executable, args, timeout: timeout ?? self.timeout)
            }
        } catch RunError.timedOut {
            let elapsedMs = Self.elapsedMilliseconds(since: started)
            MossLog.ipc.error("cli '\(subcommand, privacy: .public)' timed out after \(elapsedMs, privacy: .public)ms")
            if !isDebugCommand, runner is ProcessRunner {
                emitDebugEvent(component: "ui", level: "error", event: "ipc_timeout", reason: subcommand, durationMs: elapsedMs)
            }
            throw Failure.timedOut
        } catch {
            let elapsedMs = Self.elapsedMilliseconds(since: started)
            MossLog.ipc.error("cli '\(subcommand, privacy: .public)' launch error after \(elapsedMs, privacy: .public)ms: \(String(describing: error), privacy: .private)")
            if !isDebugCommand, runner is ProcessRunner {
                emitDebugEvent(component: "ui", level: "error", event: "ipc_error", reason: subcommand, durationMs: elapsedMs)
            }
            throw error
        }
        let elapsedMs = Self.elapsedMilliseconds(since: started)
        let out = String(decoding: r.stdout, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
        guard r.status == 0 else {
            let fallbackOut = firstLine(out).flatMap { ($0 == "{" || $0 == "[") ? nil : $0 }
            let message = firstLine(r.stderr)
                ?? extractJSONError(from: out)
                ?? fallbackOut
                ?? "exit \(r.status)"
            MossLog.ipc.error("cli '\(subcommand, privacy: .public)' failed status=\(r.status, privacy: .public) duration=\(elapsedMs, privacy: .public)ms message=\(message, privacy: .private)")
            if !isDebugCommand, runner is ProcessRunner {
                emitDebugEvent(
                    component: "ui",
                    level: "error",
                    event: "ipc_exit_nonzero",
                    reason: "\(subcommand):status=\(r.status)",
                    durationMs: elapsedMs
                )
            }
            throw Failure.command(message)
        }
        if elapsedMs > 1500 {
            MossLog.ipc.notice("cli '\(subcommand, privacy: .public)' slow duration=\(elapsedMs, privacy: .public)ms")
        }
        return out
    }

    private static func subcommandLabel(for args: [String]) -> String {
        let verbs = args.prefix(while: { !$0.hasPrefix("-") }).prefix(2)
        if !verbs.isEmpty {
            return verbs.joined(separator: " ")
        }
        return args.first ?? "cli"
    }

    private static func elapsedMilliseconds(since start: ContinuousClock.Instant) -> Int {
        let elapsed = start.duration(to: .now)
        let comps = elapsed.components
        return Int(comps.seconds * 1000 + comps.attoseconds / 1_000_000_000_000_000)
    }
}

/// Extracts a human-readable `error` (or `message`) from a single- or multi-line
/// JSON payload returned on stdout when a `--json` CLI command exits non-zero.
func extractJSONError(from text: String) -> String? {
    let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard trimmed.hasPrefix("{"), let data = trimmed.data(using: .utf8) else {
        return nil
    }
    struct ErrorWire: Decodable {
        var error: String?
        var message: String?
    }
    guard let wire = MossWire.decodeIfPresent(ErrorWire.self, from: data) else {
        return nil
    }
    if let err = wire.error?.trimmingCharacters(in: .whitespacesAndNewlines), !err.isEmpty {
        return err
    }
    if let msg = wire.message?.trimmingCharacters(in: .whitespacesAndNewlines), !msg.isEmpty {
        return msg
    }
    return nil
}

/// The first non-empty line, without the `cc-moss:` / `error:` noise.
func firstLine(_ text: String) -> String? {
    text.split(whereSeparator: \.isNewline)
        .map { $0.trimmingCharacters(in: .whitespaces) }
        .first { !$0.isEmpty }
}

/// The answer of `cc-moss update --check --json` (schema 1).
public struct UpdateInfo: Decodable, Equatable, Sendable {
    public var current: String
    public var latest: String
    public var available: Bool
    public var notes: String?

    public static func decode(_ data: Data) throws -> UpdateInfo {
        struct Head: Decodable { var schema: Int }
        let head = try MossWire.decode(Head.self, from: data)
        guard head.schema <= 1 else { throw SnapshotError.newerSchema(head.schema) }
        return try MossWire.decode(UpdateInfo.self, from: data)
    }
}

/// The answer of `cc-moss config get|set --json` (schema 1).
enum ConfigValue {
    private struct Body: Decodable {
        var schema: Int
        var value: String
    }

    static func decode(_ data: Data) throws -> String {
        do {
            return try MossWire.decode(Body.self, from: data).value
        } catch {
            throw MossClient.Failure.unreadable("\(error)")
        }
    }
}
