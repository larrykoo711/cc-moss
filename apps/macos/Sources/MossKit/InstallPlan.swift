import Foundation

/// What `cc-moss install --dry-run --json` says about each part: ready, or
/// what installing would change. The welcome's "terminal tools" step.
public struct InstallPlan: Decodable, Equatable, Sendable {
    public struct Part: Decodable, Equatable, Sendable, Identifiable {
        public enum State: String, Decodable, Sendable {
            case ready, changes, skipped, unsupported
        }

        public var part: String
        public var state: State
        public var summary: String?
        public var id: String { part }

        public init(part: String, state: State, summary: String?) {
            self.part = part
            self.state = state
            self.summary = summary
        }
    }

    public struct AgentStatus: Decodable, Equatable, Sendable, Identifiable {
        public var id: String        // "claude" | "agy"
        public var installed: Bool
        public var path: String?
        /// `nil` when the CLI is older or couldn't verify auth (e.g. offline);
        /// `false` when explicitly signed out; `true` when verified signed in.
        public var loggedIn: Bool?
        public var ready: Bool?

        private enum CodingKeys: String, CodingKey {
            case id
            case installed
            case path
            case loggedIn = "logged_in"
            case ready
        }

        public init(
            id: String,
            installed: Bool,
            path: String? = nil,
            loggedIn: Bool? = nil,
            ready: Bool? = nil
        ) {
            self.id = id
            self.installed = installed
            self.path = path
            self.loggedIn = loggedIn
            self.ready = ready
        }

        /// Installed and not known to be signed out.
        public var isReady: Bool {
            installed && loggedIn != false && ready != false
        }

        /// Installed, but explicitly detected as not signed in yet.
        public var needsLogin: Bool {
            installed && (loggedIn == false || ready == false)
        }
    }

    public var schema: Int
    public var parts: [Part]
    public var agents: [AgentStatus]?
    public var missingTools: [String]?

    private enum CodingKeys: String, CodingKey {
        case schema
        case parts
        case agents
        case missingTools = "missing_tools"
    }

    public init(schema: Int, parts: [Part], agents: [AgentStatus]? = nil, missingTools: [String]? = nil) {
        self.schema = schema
        self.parts = parts
        self.agents = agents
        self.missingTools = missingTools
    }

    /// The parts the welcome shows, in this order (the app installs itself).
    public static let shown = ["hooks", "tmux", "starship", "shell"]

    public var visible: [Part] { Self.shown.compactMap { name in parts.first { $0.part == name } } }

    /// Nothing left to do.
    public var isReady: Bool { visible.allSatisfy { $0.state != .changes } }

    public func agentStatus(for kind: AgentKind) -> AgentStatus? {
        agents?.first(where: { $0.id == kind.rawValue })
    }

    public var hasClaude: Bool {
        agentStatus(for: .claude)?.installed ?? false
    }

    public var hasAgy: Bool {
        agentStatus(for: .agy)?.installed ?? false
    }

    public var hasAnyAgent: Bool {
        hasClaude || hasAgy || (agents?.contains(where: \.installed) ?? false)
    }

    public var missingTmux: Bool {
        missingTools?.contains("tmux") ?? false
    }

    /// Auto-selects the ready assistant when only one is installed or signed in.
    public var preferredAgent: AgentKind {
        let claudeReady = agentStatus(for: .claude)?.isReady ?? false
        let agyReady = agentStatus(for: .agy)?.isReady ?? false
        if !claudeReady && agyReady { return .agy }
        if !hasClaude && hasAgy { return .agy }
        return .claude
    }

    public static func decode(_ data: Data) throws -> InstallPlan {
        let plan = try JSONDecoder().decode(InstallPlan.self, from: data)
        if plan.schema > 1 { throw SnapshotError.newerSchema(plan.schema) }
        return plan
    }
}

extension MossClient {
    /// What installing would change; changes nothing.
    public func installPlan() async throws -> InstallPlan {
        let out = try await plain(["install", "--dry-run", "--json"], timeout: 30)
        do {
            return try InstallPlan.decode(Data(out.utf8))
        } catch {
            throw Failure.unreadable("\(error)")
        }
    }

    /// Install everything but the app itself (it is already running).
    public func installTools() async throws {
        _ = try await plain(["install", "--yes", "--skip", "app"], timeout: 120)
    }
}
