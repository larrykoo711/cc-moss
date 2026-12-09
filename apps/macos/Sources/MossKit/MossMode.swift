import Foundation

/// How much control Moss has when acting on sessions and workspaces.
public enum MossMode: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case steward
    case host

    /// Shared with the CLI's `[moss] mode`.
    public static let configKey = "moss.mode"

    /// What the CLI printed (or omitted); unknown or empty values fall back to `.steward`.
    public init(config: String?) {
        let value = config?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        self = value == MossMode.host.rawValue ? .host : .steward
    }

    /// Compact label used in Settings › Moss and the Moss chat header pill.
    public func shortLabel(lang: Lang = L.lang) -> String {
        switch self {
        case .steward: lang == .zh ? "管家" : "Steward"
        case .host: lang == .zh ? "主人" : "Host"
        }
    }

    public var shortLabel: String { shortLabel() }

    /// One-line description for tooltips and mode summaries.
    public func summary(lang: Lang = L.lang) -> String {
        switch self {
        case .steward:
            lang == .zh ? "只管会话，需要确认的动作先问你。" : "Watches sessions and asks before risky actions."
        case .host:
            lang == .zh ? "允许远程托管与跨目录操作，全程写入审计日志。" : "Allows remote control and cross-workspace actions with audit logging."
        }
    }

    public var summary: String { summary() }
}

/// Pure transition rules for switching Moss's backend and permission mode.
public enum MossSwitchPolicy: Sendable {
    /// Switching Moss's assistant backend always requires confirmation and an automatic restart.
    public static func backendSwitchRequiresRestart(from: AgentKind, to: AgentKind) -> Bool {
        from != to
    }

    /// Entering `.host` mode requires explicit second confirmation; returning to `.steward` is immediate.
    public static func modeSwitchRequiresConfirmation(from: MossMode, to: MossMode) -> Bool {
        from == .steward && to == .host
    }
}

extension MossClient {
    /// `cc-moss config get moss.backend` — falls back to `.claude` on older CLIs.
    public func mossBackend() async -> AgentKind {
        guard let raw = try? await config(AgentKind.mossBackendConfigKey) else { return .claude }
        return AgentKind(config: raw)
    }

    /// Writes `moss.backend` and restarts Moss when requested so the new backend takes effect.
    public func switchMossBackend(_ backend: AgentKind, restartIfRunning: Bool = true) async throws {
        try await setConfig(AgentKind.mossBackendConfigKey, backend.rawValue)
        guard restartIfRunning else { return }
        do {
            _ = try await plain(["moss", "restart"], timeout: 20)
        } catch let Failure.command(message) where Self.isUnsupportedMossRestart(message) {
            _ = try await plain(["moss", "stop"], timeout: 20)
            _ = try await plain(["moss", "start"], timeout: 20)
        }
    }

    /// `cc-moss config get moss.mode` — falls back to `.steward` on older CLIs.
    public func mossMode() async -> MossMode {
        guard let raw = try? await config(MossMode.configKey) else { return .steward }
        return MossMode(config: raw)
    }

    /// `cc-moss config set moss.mode …`.
    public func setMossMode(_ mode: MossMode) async throws {
        try await setConfig(MossMode.configKey, mode.rawValue)
    }

    private static func isUnsupportedMossRestart(_ message: String) -> Bool {
        let lower = message.lowercased()
        return lower.contains("unrecognized subcommand")
            || lower.contains("unknown subcommand")
            || lower.contains("unexpected argument 'restart'")
    }
}
