import Foundation

/// The coding assistant running inside a managed session.
public enum AgentKind: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case claude
    case agy

    /// Shared with the CLI's `[sessions] default_agent`.
    public static let defaultAgentConfigKey = "sessions.default_agent"
    public static let configKey = defaultAgentConfigKey
    /// Shared with the CLI's `[moss] backend`.
    public static let mossBackendConfigKey = "moss.backend"

    /// What the CLI printed (or omitted); unknown or empty values fall back to Claude.
    public init(config: String?) {
        let value = config?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        self = value == AgentKind.agy.rawValue ? .agy : .claude
    }

    /// Full product name, used in the new-session switch and tooltips.
    public var displayName: String {
        switch self {
        case .claude: "Claude Code"
        case .agy: "Antigravity"
        }
    }

    /// Compact badge label for session rows.
    public var shortName: String {
        switch self {
        case .claude: "Claude"
        case .agy: "AGY"
        }
    }

    /// Compact label for settings segmented switches.
    public var settingsLabel: String {
        switch self {
        case .claude: "Claude"
        case .agy: "Antigravity"
        }
    }

    /// The corresponding authentic brand glyph.
    public var brandGlyph: BrandGlyph {
        switch self {
        case .claude: .claude
        case .agy: .agy
        }
    }
}

/// Default reasoning effort passed via `--effort` when creating new sessions (`sessions.default_effort`).
public enum SessionEffort: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case auto
    case low
    case medium
    case high
    case xhigh
    case max

    public static let configKey = "sessions.default_effort"

    public init(config: String?) {
        let value = config?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() ?? ""
        self = SessionEffort(rawValue: value) ?? .auto
    }

    public func label(lang: Lang = L.lang) -> String {
        switch self {
        case .auto: lang == .zh ? "默认" : "Auto"
        case .low: lang == .zh ? "低" : "Low"
        case .medium: lang == .zh ? "中" : "Med"
        case .high: lang == .zh ? "高" : "High"
        case .xhigh: lang == .zh ? "极高" : "XHigh"
        case .max: lang == .zh ? "最大" : "Max"
        }
    }
}

extension MossClient {
    /// `cc-moss config get sessions.default_agent` — falls back to `.claude` on older CLIs.
    public func defaultAgent() async -> AgentKind {
        guard let raw = try? await config(AgentKind.defaultAgentConfigKey) else { return .claude }
        return AgentKind(config: raw)
    }

    /// `cc-moss config set sessions.default_agent …`.
    public func setDefaultAgent(_ agent: AgentKind) async throws {
        try await setConfig(AgentKind.defaultAgentConfigKey, agent.rawValue)
    }

    /// `cc-moss config get sessions.default_effort` — falls back to `.auto` on older CLIs.
    public func defaultEffort() async -> SessionEffort {
        guard let raw = try? await config(SessionEffort.configKey) else { return .auto }
        return SessionEffort(config: raw)
    }

    /// `cc-moss config set sessions.default_effort …`.
    public func setDefaultEffort(_ effort: SessionEffort) async throws {
        try await setConfig(SessionEffort.configKey, effort.rawValue)
    }
}
