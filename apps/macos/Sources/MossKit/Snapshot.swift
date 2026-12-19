import Foundation

/// One Claude Code session as `cc-moss ls --json` reports it (schema 1).
/// Fields the app does not use are left out; unknown fields are ignored.
public struct Session: Decodable, Equatable, Identifiable, Sendable {
    public struct Tmux: Decodable, Equatable, Sendable {
        public var socket: String?
        public var sessionId: String?
        public var sessionName: String?
        public var paneId: String?
    }

    public struct Notes: Decodable, Equatable, Sendable {
        public var goal: String?
        public var state: String?
        public var note: String?

        public init(goal: String? = nil, state: String? = nil, note: String? = nil) {
            self.goal = goal
            self.state = state
            self.note = note
        }
    }

    public struct Worktree: Decodable, Equatable, Sendable {
        public var root: String
        public var repo: String
    }

    /// Protocol-first activity state from `ls --json` (`Hook > OSC 7501 > Heuristic`).
    public struct Activity: Decodable, Equatable, Sendable {
        public var state: String
        public var source: String
        public var reason: String?
        public var detail: String?

        public init(state: String, source: String, reason: String? = nil, detail: String? = nil) {
            self.state = state
            self.source = source
            self.reason = reason
            self.detail = detail
        }
    }

    public var id: String
    /// Which coding assistant owns this session (`claude`, `agy`); defaults to `claude` for older CLIs.
    public var agent: String
    /// Which multiplexer backend hosts this session (`tmux`, `rex`); nil for older CLIs.
    public var backend: String?
    public var name: String?
    public var status: String
    public var sessionId: String
    public var cwd: String
    public var tmux: Tmux?
    public var busy: Bool
    public var lastPrompt: String?
    public var notes: Notes
    public var lastActiveAt: Date
    public var worktree: Worktree?
    /// Why the session is waiting on you right now (`permission`, `question`,
    /// `input`), or nil. Only running sessions carry one.
    public var attention: String?
    /// Resolved protocol-first activity state (`Hook > OSC 7501 > Heuristic`), or nil on older CLIs.
    public var activity: Activity?
    /// What cc-moss runs the session as: `moss` for Moss, else nil.
    public var role: String?
    /// When it was put away in Archived; nil while it's in the list.
    public var archivedAt: Date?
    /// Why it must restart to use the provider you switched to, or nil
    /// (always nil when it isn't running).
    public var providerRestart: ProviderRestart?
    /// A restart is pending in the queue, not already executing.
    public var restartQueued: Bool
    public var providerModel: ProviderModel?
    public var apiFailure: APIFailure?
    public var restoreSource: RestoreSourcePlan?
    public var workingDirectory: WorkingDirectoryCheck?
    /// Claude Code runs it in the background, outside any terminal: it opens
    /// with `claude attach`, takes no typing, and never moves into tmux.
    public var background: Bool
    /// Active background, sub-task, and scheduled-task counts from `ls --json`
    /// (`active_tasks`, schema 1, mirrored in `crates/cc-moss/src/cmd/ls.rs`).
    public var activeTasks: ActiveTasks?

    /// Typed assistant identity (`claude` or `agy`).
    public var agentKind: AgentKind { AgentKind(config: agent) }

    /// Hosted by the experimental Rex multiplexer backend (`backend == "rex"`).
    public var isRex: Bool { backend == "rex" }

    /// Moss, the session cc-moss keeps running itself.
    public var isMoss: Bool { role == "moss" }

    /// True when this session runs inside Moss's private internal tmux server
    /// (`.../cc-moss-moss`) rather than the user's interactive tmux server.
    public var isMossInternalWorker: Bool {
        if isMoss { return true }
        guard let sock = tmux?.socket else { return false }
        return sock == "cc-moss-moss" || sock.hasSuffix("/cc-moss-moss")
    }

    /// Whether desktop "stopped / Bring Back" bubbles and startup reminders
    /// should stay silent because the lifecycle belongs to Moss / background automation.
    public var suppressesUserInterruptedAlert: Bool {
        isMossInternalWorker || background
    }

    /// Put away in Archived: out of the main list, still searchable.
    public var isArchived: Bool { archivedAt != nil }

    enum CodingKeys: String, CodingKey {
        case id, agent, backend, name, status, sessionId, cwd, tmux, busy, lastPrompt, notes, lastActiveAt, worktree, attention, activity, role
        case archivedAt, providerRestart, restartQueued, providerModel, apiFailure, restoreSource, workingDirectory
        case background, activeTasks
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        let rawAgent = (try? c.decodeIfPresent(String.self, forKey: .agent))?.trimmingCharacters(in: .whitespacesAndNewlines)
        agent = (rawAgent?.isEmpty == false ? rawAgent! : AgentKind.claude.rawValue)
        name = try c.decodeIfPresent(String.self, forKey: .name)
        status = try c.decode(String.self, forKey: .status)
        sessionId = try c.decode(String.self, forKey: .sessionId)
        cwd = try c.decode(String.self, forKey: .cwd)
        tmux = try c.decodeIfPresent(Tmux.self, forKey: .tmux)
        busy = try c.decodeIfPresent(Bool.self, forKey: .busy) ?? false
        lastPrompt = try c.decodeIfPresent(String.self, forKey: .lastPrompt)
        notes = try c.decodeIfPresent(Notes.self, forKey: .notes) ?? Notes()
        lastActiveAt = try c.decode(Date.self, forKey: .lastActiveAt)
        worktree = try c.decodeIfPresent(Worktree.self, forKey: .worktree)
        attention = try c.decodeIfPresent(String.self, forKey: .attention)
        role = try c.decodeIfPresent(String.self, forKey: .role)
        // Newer fields: an older cc-moss leaves them out, and a shape we
        // don't expect must not cost the session.
        backend = try? c.decodeIfPresent(String.self, forKey: .backend)
        activity = try? c.decodeIfPresent(Activity.self, forKey: .activity)
        archivedAt = (try? c.decodeIfPresent(Date.self, forKey: .archivedAt)) ?? nil
        providerRestart = ((try? c.decodeIfPresent(String.self, forKey: .providerRestart)) ?? nil).map(ProviderRestart.init)
        restartQueued = (try? c.decodeIfPresent(Bool.self, forKey: .restartQueued)) ?? false
        providerModel = try? c.decodeIfPresent(ProviderModel.self, forKey: .providerModel)
        apiFailure = try? c.decodeIfPresent(APIFailure.self, forKey: .apiFailure)
        restoreSource = try? c.decodeIfPresent(RestoreSourcePlan.self, forKey: .restoreSource)
        workingDirectory = try? c.decodeIfPresent(WorkingDirectoryCheck.self, forKey: .workingDirectory)
        background = (try? c.decodeIfPresent(Bool.self, forKey: .background)) ?? false
        activeTasks = try? c.decodeIfPresent(ActiveTasks.self, forKey: .activeTasks)
    }
}

/// Everything `cc-moss ls --json` says.
public struct Snapshot: Equatable, Sendable {
    /// The `ls --json` schema this app understands.
    public static let supportedSchema = 1

    public var stateDir: String?
    public var sessions: [Session]
    /// The provider Claude Code's settings point at now: the base URL's
    /// host, nil for the default (or an older cc-moss that doesn't say).
    public var providerHost: String?
    public var capabilities: CLICapabilities

    public init(stateDir: String?, sessions: [Session], providerHost: String? = nil, capabilities: CLICapabilities = .init()) {
        self.stateDir = stateDir
        self.sessions = sessions
        self.providerHost = providerHost
        self.capabilities = capabilities
    }
}

public enum SnapshotError: Error, Equatable {
    /// The CLI speaks a newer schema than this app.
    case newerSchema(Int)
    case invalid(String)
}

extension Snapshot {
    private struct Wire: Decodable {
        var schema: Int
        var stateDir: String?
        var sessions: [Session]?
        var provider: Provider?
        var capabilities: CLICapabilities
        enum CodingKeys: String, CodingKey { case schema, stateDir, sessions, provider, capabilities }
        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            schema = try c.decode(Int.self, forKey: .schema)
            stateDir = try c.decodeIfPresent(String.self, forKey: .stateDir)
            sessions = try c.decodeIfPresent([Session].self, forKey: .sessions)
            provider = try c.decodeIfPresent(Provider.self, forKey: .provider)
            capabilities = (try? c.decodeIfPresent(CLICapabilities.self, forKey: .capabilities)) ?? .init()
        }
    }
    private struct Provider: Decodable { var host: String? }

    public static func decode(_ data: Data) throws -> Snapshot {
        let decoder = MossWire.makeDecoder(snakeCase: true)
        decoder.dateDecodingStrategy = .custom { d in
            let raw = try d.singleValueContainer().decode(String.self)
            guard let date = parseTimestamp(raw) else {
                throw DecodingError.dataCorrupted(.init(codingPath: d.codingPath, debugDescription: "bad time \(raw)"))
            }
            return date
        }
        // Read the schema first: a newer CLI may have changed shapes we
        // would otherwise misreport as corrupt.
        struct Head: Decodable { var schema: Int }
        let head: Head
        do {
            head = try decoder.decode(Head.self, from: data)
        } catch {
            throw SnapshotError.invalid("\(error)")
        }
        if head.schema > supportedSchema {
            throw SnapshotError.newerSchema(head.schema)
        }
        do {
            let wire = try decoder.decode(Wire.self, from: data)
            return Snapshot(stateDir: wire.stateDir, sessions: wire.sessions ?? [], providerHost: wire.provider?.host, capabilities: wire.capabilities)
        } catch {
            throw SnapshotError.invalid("\(error)")
        }
    }
}

/// RFC 3339 as the CLI writes it, with or without fractional seconds.
func parseTimestamp(_ raw: String) -> Date? {
    let withFraction = ISO8601DateFormatter()
    withFraction.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
    if let d = withFraction.date(from: raw) { return d }
    let plain = ISO8601DateFormatter()
    plain.formatOptions = [.withInternetDateTime]
    return plain.date(from: raw)
}
