import Foundation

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
        let result: CommandResult
        do {
            result = try await runner.run(executable, ["ls", "--json"], timeout: timeout)
        } catch RunError.timedOut {
            throw Failure.timedOut
        } catch {
            throw Failure.command("\(error)")
        }
        guard result.status == 0 else {
            let out = String(decoding: result.stdout, as: UTF8.self)
            throw Failure.command(
                firstLine(result.stderr)
                    ?? extractJSONError(from: out)
                    ?? L.t("cc-moss exited with \(result.status)", "cc-moss 退出码 \(result.status)")
            )
        }
        do {
            return try Snapshot.decode(result.stdout)
        } catch SnapshotError.newerSchema(let n) {
            throw Failure.newerSchema(n)
        } catch {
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

    /// What `cc-moss update --check` says, in its own words.
    public func updateCheck() async throws -> String {
        try await plain(["update", "--check"], timeout: 20)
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
    /// Rejects any non-loopback or non-HTTP URL fail-closed.
    public func webConsoleURL() async throws -> URL {
        let out = try await plain(["moss", "web", "--print-url"])
        guard let url = Self.parseLoopbackConsoleURL(out) else {
            throw Failure.unreadable(
                L.t("Unexpected console address.", "控制台地址格式不对。")
            )
        }
        return url
    }

    /// Resolve the Web Console URL via `cc-moss moss web --print-url` and open it with `opener`.
    @discardableResult
    public func openWebConsole(using opener: @Sendable (URL) async -> Bool) async throws -> URL {
        let url = try await webConsoleURL()
        guard await opener(url) else {
            throw Failure.command(
                L.t("Couldn't open the console in your browser.", "没能在浏览器里打开控制台。")
            )
        }
        return url
    }

    static func parseLoopbackConsoleURL(_ raw: String) -> URL? {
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
        return url
    }

    /// Run a command and return its output, or its error line as a failure.
    func plain(_ args: [String], stdin: Data? = nil, timeout: Double? = nil) async throws -> String {
        let r: CommandResult
        do {
            if let stdin {
                r = try await runner.run(executable, args, stdin: stdin, timeout: timeout ?? self.timeout)
            } else {
                r = try await runner.run(executable, args, timeout: timeout ?? self.timeout)
            }
        } catch RunError.timedOut {
            throw Failure.timedOut
        }
        let out = String(decoding: r.stdout, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
        guard r.status == 0 else {
            let fallbackOut = firstLine(out).flatMap { ($0 == "{" || $0 == "[") ? nil : $0 }
            throw Failure.command(
                firstLine(r.stderr)
                    ?? extractJSONError(from: out)
                    ?? fallbackOut
                    ?? "exit \(r.status)"
            )
        }
        return out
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
    guard let wire = try? JSONDecoder().decode(ErrorWire.self, from: data) else {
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
        let head = try JSONDecoder().decode(Head.self, from: data)
        guard head.schema <= 1 else { throw SnapshotError.newerSchema(head.schema) }
        return try JSONDecoder().decode(UpdateInfo.self, from: data)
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
            return try JSONDecoder().decode(Body.self, from: data).value
        } catch {
            throw MossClient.Failure.unreadable("\(error)")
        }
    }
}
