import Foundation

/// Per-folder session counts rendered on the trailing edge of a collapsed
/// working-directory separator bar and used to decide default expansion.
public struct FolderSummary: Equatable, Sendable {
    public var total: Int
    public var working: Int
    public var needsYou: Int
    public var waiting: Int
    public var interrupted: Int

    public init(total: Int = 0, working: Int = 0, needsYou: Int = 0, waiting: Int = 0, interrupted: Int = 0) {
        self.total = total
        self.working = working
        self.needsYou = needsYou
        self.waiting = waiting
        self.interrupted = interrupted
    }

    /// True when the folder holds at least one actively working or attention-needing session.
    /// Folders with no active sessions collapse by default unless the user expanded them.
    public var hasActive: Bool { working > 0 || needsYou > 0 }

    /// Summarize the visible sessions belonging to one working directory.
    public static func make(_ sessions: [Session]) -> FolderSummary {
        var working = 0
        var needsYou = 0
        var waiting = 0
        var interrupted = 0
        for s in sessions {
            switch s.state {
            case .working: working += 1
            case .needsYou: needsYou += 1
            case .waiting: waiting += 1
            case .interrupted: interrupted += 1
            case .closed: break
            }
        }
        return FolderSummary(
            total: sessions.count,
            working: working,
            needsYou: needsYou,
            waiting: waiting,
            interrupted: interrupted
        )
    }

    /// Concise summary label for VoiceOver and tooltips.
    public func accessibilityText(lang: Lang = L.lang) -> String {
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }
        var parts: [String] = []
        if needsYou > 0 { parts.append(t("\(needsYou) needs you", "\(needsYou) 需要你")) }
        if working > 0 { parts.append(t("\(working) working", "\(working) 在忙")) }
        if waiting > 0 { parts.append(t("\(waiting) waiting", "\(waiting) 待命")) }
        if interrupted > 0 { parts.append(t("\(interrupted) interrupted", "\(interrupted) 已中断")) }
        if parts.isEmpty { return t("\(total) sessions", "\(total) 个会话") }
        return parts.joined(separator: " · ")
    }
}

/// Persistent user expand/collapse overrides for working-directory folder groups.
///
/// Folders without an explicit user override default to expanded when they
/// contain an active session (`working` / `needsYou`) in the All tab, or expanded
/// by default in state-filtered tabs. Manual user toggles always win in every tab
/// and are scoped per filter tab so collapsing a folder in one tab never mutates
/// the All tab or another filter tab.
public struct FolderCollapse: Equatable, Sendable {
    /// Explicit per-directory user overrides keyed by canonical folder path (All tab)
    /// or `"filter:<scope>:<path>"` (filtered tabs).
    public private(set) var overrides: [String: Bool]

    public init(_ overrides: [String: Bool] = [:]) {
        self.overrides = overrides
    }

    /// Storage key for `path` within `filterScope` (`nil` = All tab, backwards-compatible raw path).
    public static func storageKey(path: String, filterScope: String? = nil) -> String {
        guard let filterScope, !filterScope.isEmpty else { return path }
        return "filter:\(filterScope):\(path)"
    }

    /// Whether a working-directory group should render expanded right now.
    public func isExpanded(path: String, summary: FolderSummary, filterScope: String? = nil) -> Bool {
        if let manual = overrides[Self.storageKey(path: path, filterScope: filterScope)] {
            return manual
        }
        if let filterScope, !filterScope.isEmpty { return true }
        return summary.hasActive
    }

    /// Record an explicit manual expand or collapse choice for `path` within `filterScope`.
    public mutating func setExpanded(_ expanded: Bool, for path: String, filterScope: String? = nil) {
        overrides[Self.storageKey(path: path, filterScope: filterScope)] = expanded
    }

    /// Toggle a folder's current rendered state and persist it as an explicit override within `filterScope`.
    public mutating func toggle(path: String, currentlyExpanded: Bool, filterScope: String? = nil) {
        overrides[Self.storageKey(path: path, filterScope: filterScope)] = !currentlyExpanded
    }

    public static let key = "folderCollapseOverrides"

    public static func load(_ defaults: UserDefaults = .standard) -> FolderCollapse {
        guard let raw = defaults.dictionary(forKey: key) else { return FolderCollapse() }
        var parsed: [String: Bool] = [:]
        for (path, val) in raw {
            if let boolVal = val as? Bool {
                parsed[path] = boolVal
            }
        }
        return FolderCollapse(parsed)
    }

    public func save(_ defaults: UserDefaults = .standard) {
        defaults.set(overrides, forKey: Self.key)
    }
}
