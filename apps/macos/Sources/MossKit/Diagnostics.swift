import Foundation
import OSLog

/// Unified Apple OSLog registry and signposters for the cc-moss macOS app.
///
/// Inspect live logs with:
/// `log stream --level debug --predicate 'subsystem == "io.github.larrykoo711.cc-moss"'`
public enum MossLog {
    public static let subsystem = "io.github.larrykoo711.cc-moss"

    public static let app = Logger(subsystem: subsystem, category: "app")
    public static let ipc = Logger(subsystem: subsystem, category: "ipc")
    public static let panel = Logger(subsystem: subsystem, category: "panel")
    public static let settings = Logger(subsystem: subsystem, category: "settings")
    public static let events = Logger(subsystem: subsystem, category: "events")
    public static let permissions = Logger(subsystem: subsystem, category: "permissions")
    public static let link = Logger(subsystem: subsystem, category: "link")
    public static let moss = Logger(subsystem: subsystem, category: "moss")
    public static let slack = Logger(subsystem: subsystem, category: "slack")
    public static let ui = Logger(subsystem: subsystem, category: "ui")

    public static let ipcSignposter = OSSignposter(logger: ipc)
    public static let uiSignposter = OSSignposter(logger: ui)

    public static let consolePredicate = #"subsystem == "io.github.larrykoo711.cc-moss""#
}

/// Captures recent unified log entries emitted by this app process via `OSLogStore`
/// so `cc-moss debug bundle --oslog <path>` can include macOS App diagnostics.
public enum OSLogCollector {
    /// Exports recent `OSLogEntryLog` records for `MossLog.subsystem` within `windowSeconds`.
    /// Never throws fatally: returns a clean header note if `OSLogStore` is unavailable.
    public static func exportRecentAppLogs(
        windowSeconds: TimeInterval = 7200,
        maxEntries: Int = 2000
    ) -> String {
        let clampedWindow = max(0, windowSeconds)
        let clampedMax = max(1, maxEntries)
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]

        do {
            let store = try OSLogStore(scope: .currentProcessIdentifier)
            let startDate = Date().addingTimeInterval(-clampedWindow)
            let position = store.position(date: startDate)
            let predicate = NSPredicate(format: "subsystem == %@", MossLog.subsystem)
            let sequence = try store.getEntries(at: position, matching: predicate)

            var lines: [String] = []
            lines.reserveCapacity(min(clampedMax, 256))
            var totalMatched = 0

            for entry in sequence {
                guard let log = entry as? OSLogEntryLog else { continue }
                totalMatched += 1
                let ts = formatter.string(from: log.date)
                let level = levelLabel(log.level)
                let category = log.category.isEmpty ? "default" : log.category
                let message = log.composedMessage
                    .replacingOccurrences(of: "\r\n", with: " ")
                    .replacingOccurrences(of: "\n", with: " ")
                let formatted = "[\(ts)] [\(level)] [\(category)] \(message)"
                if lines.count >= clampedMax {
                    lines.removeFirst()
                }
                lines.append(formatted)
            }

            var output: [String] = [
                "# cc-moss macOS App OSLog (subsystem: \(MossLog.subsystem), window: \(Int(clampedWindow))s, entries: \(lines.count), total_matched: \(totalMatched))"
            ]
            if lines.isEmpty {
                output.append("# No matching OSLog entries recorded in window.")
            } else {
                output.append(contentsOf: lines)
            }
            return output.joined(separator: "\n") + "\n"
        } catch {
            return "# cc-moss macOS App OSLog unavailable: \(error.localizedDescription)\n"
        }
    }

    /// Writes recent app unified logs to a private (`0600`) temporary file for passing
    /// to `cc-moss debug bundle --oslog <path>`. Caller deletes the file after use.
    public static func writeRecentLogsToTempFile(
        windowSeconds: TimeInterval = 7200,
        maxEntries: Int = 2000
    ) -> URL? {
        let content = exportRecentAppLogs(windowSeconds: windowSeconds, maxEntries: maxEntries)
        let filename = "cc-moss-oslog-\(UUID().uuidString).log"
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(filename)
        let created = FileManager.default.createFile(
            atPath: url.path,
            contents: Data(content.utf8),
            attributes: [.posixPermissions: 0o600]
        )
        return created ? url : nil
    }

    private static func levelLabel(_ level: OSLogEntryLog.Level) -> String {
        switch level {
        case .debug: "DEBUG"
        case .info: "INFO"
        case .notice: "NOTICE"
        case .error: "ERROR"
        case .fault: "FAULT"
        case .undefined: "DEFAULT"
        @unknown default: "DEFAULT"
        }
    }
}

/// Auto-expiration TTL choices for Debug Mode (`cc-moss debug on --ttl <value>`).
public enum DebugTTL: String, CaseIterable, Equatable, Hashable, Sendable {
    case hours24 = "24h"
    case days7 = "7d"
    case never = "never"

    public func title(lang: Lang = L.lang) -> String {
        switch self {
        case .hours24: lang == .zh ? "24 小时" : "24 hours"
        case .days7: lang == .zh ? "7 天（推荐）" : "7 days (Recommended)"
        case .never: lang == .zh ? "一直开启" : "Always on"
        }
    }

    /// Infers the closest TTL preset from a live `DebugStatus` snapshot.
    public static func inferred(from status: DebugStatus) -> DebugTTL {
        guard status.configEnabled || status.enabled else { return .days7 }
        if status.expiresAtMs == 0 && status.remainingSecs == nil {
            return .never
        }
        guard let remaining = status.remainingSecs else {
            return status.expiresAtMs == 0 ? .never : .days7
        }
        if remaining <= 24 * 3600 + 60 {
            return .hours24
        }
        return .days7
    }
}

/// Live status returned by `cc-moss debug status|on|off --json` (schema 1).
public struct DebugStatus: Decodable, Equatable, Sendable {
    public var schema: Int
    public var enabled: Bool
    public var configEnabled: Bool
    public var envOverride: String?
    public var expiresAtMs: Int64
    public var remainingSecs: UInt64?
    public var includeSnippets: Bool
    public var modules: [String]
    public var maxDays: Int
    public var maxBytes: Int64
    public var logDir: String
    public var flightRecorderDir: String
    public var bundlesDir: String
    public var fileCount: Int
    public var totalBytes: Int64
    public var events24h: Int
    public var errors24h: Int
    public var warnings24h: Int
    public var lastErrorAt: String?
    public var lastErrorSummary: String?

    public init(
        schema: Int = 1,
        enabled: Bool,
        configEnabled: Bool,
        envOverride: String? = nil,
        expiresAtMs: Int64 = 0,
        remainingSecs: UInt64? = nil,
        includeSnippets: Bool = false,
        modules: [String] = [],
        maxDays: Int = 7,
        maxBytes: Int64 = 52_428_800,
        logDir: String,
        flightRecorderDir: String,
        bundlesDir: String,
        fileCount: Int = 0,
        totalBytes: Int64 = 0,
        events24h: Int = 0,
        errors24h: Int = 0,
        warnings24h: Int = 0,
        lastErrorAt: String? = nil,
        lastErrorSummary: String? = nil
    ) {
        self.schema = schema
        self.enabled = enabled
        self.configEnabled = configEnabled
        self.envOverride = envOverride
        self.expiresAtMs = expiresAtMs
        self.remainingSecs = remainingSecs
        self.includeSnippets = includeSnippets
        self.modules = modules
        self.maxDays = maxDays
        self.maxBytes = maxBytes
        self.logDir = logDir
        self.flightRecorderDir = flightRecorderDir
        self.bundlesDir = bundlesDir
        self.fileCount = fileCount
        self.totalBytes = totalBytes
        self.events24h = events24h
        self.errors24h = errors24h
        self.warnings24h = warnings24h
        self.lastErrorAt = lastErrorAt
        self.lastErrorSummary = lastErrorSummary
    }

    enum CodingKeys: String, CodingKey {
        case schema
        case enabled
        case configEnabled = "config_enabled"
        case envOverride = "env_override"
        case expiresAtMs = "expires_at_ms"
        case remainingSecs = "remaining_secs"
        case includeSnippets = "include_snippets"
        case modules
        case maxDays = "max_days"
        case maxBytes = "max_bytes"
        case logDir = "log_dir"
        case flightRecorderDir = "flight_recorder_dir"
        case bundlesDir = "bundles_dir"
        case fileCount = "file_count"
        case totalBytes = "total_bytes"
        case events24h = "events_24h"
        case errors24h = "errors_24h"
        case warnings24h = "warnings_24h"
        case lastErrorAt = "last_error_at"
        case lastErrorSummary = "last_error_summary"
    }

    public var logDirectoryURL: URL {
        URL(fileURLWithPath: logDir, isDirectory: true)
    }

    public var bundlesDirectoryURL: URL {
        URL(fileURLWithPath: bundlesDir, isDirectory: true)
    }

    public var formattedBytes: String {
        Self.formatBytes(totalBytes)
    }

    public func formattedRemaining(lang: Lang = L.lang) -> String {
        guard enabled else {
            return lang == .zh ? "已关闭" : "Off"
        }
        guard let secs = remainingSecs else {
            return lang == .zh ? "一直开启" : "Always on"
        }
        if secs >= 86_400 {
            let days = secs / 86_400
            let hours = (secs % 86_400) / 3600
            if hours > 0 {
                return lang == .zh ? "\(days) 天 \(hours) 小时" : "\(days)d \(hours)h"
            }
            return lang == .zh ? "\(days) 天" : "\(days)d"
        }
        if secs >= 3600 {
            let hours = secs / 3600
            let minutes = (secs % 3600) / 60
            if minutes > 0 {
                return lang == .zh ? "\(hours) 小时 \(minutes) 分钟" : "\(hours)h \(minutes)m"
            }
            return lang == .zh ? "\(hours) 小时" : "\(hours)h"
        }
        if secs >= 60 {
            let minutes = secs / 60
            return lang == .zh ? "\(minutes) 分钟" : "\(minutes)m"
        }
        return lang == .zh ? "不到 1 分钟" : "<1m"
    }

    public static func formatBytes(_ bytes: Int64) -> String {
        let clamped = max(0, bytes)
        if clamped == 0 { return "0 B" }
        if clamped < 1000 { return "\(clamped) B" }
        let formatter = ByteCountFormatter()
        formatter.countStyle = .file
        formatter.allowedUnits = [.useKB, .useMB, .useGB]
        formatter.includesUnit = true
        formatter.isAdaptive = true
        return formatter.string(fromByteCount: clamped)
    }

    public static func decode(_ data: Data) throws -> DebugStatus {
        struct Head: Decodable { var schema: Int }
        let head = try MossWire.decode(Head.self, from: data)
        guard head.schema <= 1 else { throw SnapshotError.newerSchema(head.schema) }
        return try MossWire.decode(DebugStatus.self, from: data)
    }
}

/// Output of `cc-moss debug report --since <window> --json` (schema 1).
public struct DebugReportOutput: Decodable, Equatable, Sendable {
    public var schema: Int
    public var ok: Bool
    public var markdown: String
    public var savedPath: String?

    enum CodingKeys: String, CodingKey {
        case schema
        case ok
        case markdown
        case savedPath = "saved_path"
    }

    public static func decode(_ data: Data) throws -> DebugReportOutput {
        struct Head: Decodable { var schema: Int }
        let head = try MossWire.decode(Head.self, from: data)
        guard head.schema <= 1 else { throw SnapshotError.newerSchema(head.schema) }
        return try MossWire.decode(DebugReportOutput.self, from: data)
    }
}

/// Output of `cc-moss debug bundle --since <window> [--oslog <path>] --json` (schema 1).
public struct DebugBundleResult: Decodable, Equatable, Sendable {
    public var schema: Int
    public var ok: Bool
    public var path: String
    public var format: String
    public var bytes: Int64
    public var files: [String]
    public var eventsIncluded: Int
    public var oslogIncluded: Bool

    enum CodingKeys: String, CodingKey {
        case schema
        case ok
        case path
        case format
        case bytes
        case files
        case eventsIncluded = "events_included"
        case oslogIncluded = "oslog_included"
    }

    public var fileURL: URL {
        URL(fileURLWithPath: path)
    }

    public var filename: String {
        fileURL.lastPathComponent
    }

    public var formattedBytes: String {
        DebugStatus.formatBytes(bytes)
    }

    public static func decode(_ data: Data) throws -> DebugBundleResult {
        struct Head: Decodable { var schema: Int }
        let head = try MossWire.decode(Head.self, from: data)
        guard head.schema <= 1 else { throw SnapshotError.newerSchema(head.schema) }
        return try MossWire.decode(DebugBundleResult.self, from: data)
    }
}

/// Output of `cc-moss debug clean --keep-days 0 [--include-bundles] --json` (schema 1).
public struct DebugCleanResult: Decodable, Equatable, Sendable {
    public var schema: Int
    public var ok: Bool
    public var removedFiles: Int
    public var freedBytes: Int64

    enum CodingKeys: String, CodingKey {
        case schema
        case ok
        case removedFiles = "removed_files"
        case freedBytes = "freed_bytes"
    }

    public var formattedFreedBytes: String {
        DebugStatus.formatBytes(freedBytes)
    }

    public static func decode(_ data: Data) throws -> DebugCleanResult {
        struct Head: Decodable { var schema: Int }
        let head = try MossWire.decode(Head.self, from: data)
        guard head.schema <= 1 else { throw SnapshotError.newerSchema(head.schema) }
        return try MossWire.decode(DebugCleanResult.self, from: data)
    }
}

extension MossClient {
    /// Reads the current Debug Mode and Flight Recorder status (`cc-moss debug status --json`).
    public func debugStatus() async throws -> DebugStatus {
        let out = try await plain(["debug", "status", "--json"])
        return try decodeDiagnostic(DebugStatus.decode, from: out)
    }

    /// Enables Debug Mode (`cc-moss debug on --ttl <ttl> [--include-snippets] --json`).
    public func enableDebugMode(
        ttl: DebugTTL = .days7,
        includeSnippets: Bool = false
    ) async throws -> DebugStatus {
        var args = ["debug", "on", "--ttl", ttl.rawValue]
        if includeSnippets {
            args.append("--include-snippets")
        }
        args.append("--json")
        let out = try await plain(args)
        return try decodeDiagnostic(DebugStatus.decode, from: out)
    }

    /// Disables Debug Mode (`cc-moss debug off --json`).
    public func disableDebugMode() async throws -> DebugStatus {
        let out = try await plain(["debug", "off", "--json"])
        return try decodeDiagnostic(DebugStatus.decode, from: out)
    }

    /// Generates a redacted Markdown diagnostic report (`cc-moss debug report --since <since> --json`).
    public func debugReport(since: String = "24h") async throws -> DebugReportOutput {
        let out = try await plain(["debug", "report", "--since", since, "--json"], timeout: 20)
        return try decodeDiagnostic(DebugReportOutput.decode, from: out)
    }

    /// Exports a redacted diagnostic archive (`cc-moss debug bundle --since <since> [--oslog <path>] --json`).
    public func exportDebugBundle(
        since: String = "24h",
        oslogPath: String? = nil
    ) async throws -> DebugBundleResult {
        var args = ["debug", "bundle", "--since", since]
        if let oslogPath, !oslogPath.isEmpty {
            args.append(contentsOf: ["--oslog", oslogPath])
        }
        args.append("--json")
        let out = try await plain(args, timeout: 30)
        return try decodeDiagnostic(DebugBundleResult.decode, from: out)
    }

    /// Removes local diagnostic logs and optionally exported bundles (`cc-moss debug clean --keep-days 0 ... --json`).
    public func cleanDebugLogs(includeBundles: Bool = true) async throws -> DebugCleanResult {
        var args = ["debug", "clean", "--keep-days", "0"]
        if includeBundles {
            args.append("--include-bundles")
        }
        args.append("--json")
        let out = try await plain(args, timeout: 15)
        return try decodeDiagnostic(DebugCleanResult.decode, from: out)
    }

    /// Best-effort fire-and-forget structured event emitter (`cc-moss debug emit ...`).
    /// Bypasses `plain(_:)` so failures never trigger recursive debug emissions.
    public func emitDebugEvent(
        component: String = "ui",
        level: String = "warn",
        event: String,
        reason: String? = nil,
        durationMs: Int? = nil
    ) {
        var args = [
            "debug", "emit",
            "--component", component,
            "--level", level,
            "--event", event,
        ]
        if let reason, !reason.isEmpty {
            args.append(contentsOf: ["--reason", reason])
        }
        if let durationMs {
            args.append(contentsOf: ["--duration-ms", "\(max(0, durationMs))"])
        }
        let executable = self.executable
        let runner = self.runner
        Task.detached(priority: .utility) {
            _ = try? await runner.run(executable, args, timeout: 5)
        }
    }

    private func decodeDiagnostic<T>(_ decoder: (Data) throws -> T, from raw: String) throws -> T {
        do {
            return try decoder(Data(raw.utf8))
        } catch SnapshotError.newerSchema(let n) {
            throw Failure.newerSchema(n)
        } catch {
            throw Failure.unreadable("\(error)")
        }
    }
}
