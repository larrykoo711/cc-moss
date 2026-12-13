import Foundation

/// The Sessions page as one flat list: section headings and rows, each with
/// an id that stays the same wherever the row goes (user 2026-10-19). One
/// list, not a list per section, so a row moving into Pinned (or out) is the
/// same row moving, never a second copy left behind with yesterday's look.
public enum SessionListItem: Identifiable, Equatable, Sendable {
    case pinnedHeader
    case needsYouHeader(Int)
    case projectHeader(Project, expanded: Bool = true, summary: FolderSummary = FolderSummary())
    case olderHeader
    /// A session, and whether it sits in Pinned (and so is pinned).
    case row(Session, pinned: Bool)
    /// While searching: a ranked result (closed: from the closed ones).
    case hit(SearchHit, closed: Bool)
    case closedHeader
    /// The folded "Archived (N)" group at the bottom of the list.
    case archivedHeader(Int)
    /// While searching: above the archived sessions that match.
    case archivedResultsHeader
    /// Nothing found, live or closed: offer to ask Moss.
    case noMatch(String)
    /// Results, but maybe not the one: a quiet "ask Moss" line above them.
    case askMoss(String)
    /// While searching: above the sessions found in what was said in them (F44).
    case saidHeader
    /// One of those.
    case said(SearchHit)

    public var id: String {
        switch self {
        case .pinnedHeader: "header:pinned"
        case .needsYouHeader: "header:needs-you"
        case let .projectHeader(p, _, _): "header:project:\(p.path)"
        case .olderHeader: "header:older"
        // The session's own id: also what scrolling to a session uses.
        case let .row(s, _): s.id
        case let .hit(h, closed): closed ? "closed:\(h.session.id)" : h.session.id
        case .closedHeader: "header:closed"
        case .archivedHeader: "header:archived"
        case .archivedResultsHeader: "header:archived-results"
        case .noMatch: "no-match"
        case .askMoss: "ask-moss"
        case .saidHeader: "header:said"
        case let .said(h): "said:\(h.session.id)"
        }
    }
}

public enum SessionList {
    /// While a query is typed: a quiet "ask Moss" line, one ranked list (no
    /// folders, no Pinned), then the archived ones that match in their own
    /// group, then the closed ones; nothing at all → the "ask Moss" card instead.
    public static func searchItems(query: String, live: [SearchHit], archived: [SearchHit] = [],
                                   closed: [SearchHit], said: [SearchHit] = []) -> [SessionListItem] {
        let q = query.trimmingCharacters(in: .whitespaces)
        if live.isEmpty && archived.isEmpty && closed.isEmpty && said.isEmpty { return [.noMatch(q)] }
        var out: [SessionListItem] = [.askMoss(q)]
        out += live.map { SessionListItem.hit($0, closed: false) }
        if !archived.isEmpty {
            out.append(.archivedResultsHeader)
            out += archived.map { .hit($0, closed: false) }
        }
        if !closed.isEmpty {
            out.append(.closedHeader)
            out += closed.map { .hit($0, closed: true) }
        }
        if !said.isEmpty {
            out.append(.saidHeader)
            out += said.map { .said($0) }
        }
        return out
    }

    /// Sorts sessions asking for attention by urgency (`permission` > `question` > `input` > other),
    /// breaking ties by most recently active first, then ascending `id`.
    public static func sortNeedsYou(_ sessions: [Session]) -> [Session] {
        sessions.sorted { a, b in
            if a.attentionRank != b.attentionRank { return a.attentionRank < b.attentionRank }
            if a.lastActiveAt != b.lastActiveAt { return a.lastActiveAt > b.lastActiveAt }
            return a.id < b.id
        }
    }

    /// `needsYou`: unpinned running sessions asking for attention, lifted above `projects`.
    /// `archived`: shown last, folded under "Archived (N)" unless expanded.
    /// `folderCollapse`: when provided, folders without active sessions collapse by default
    /// in the All tab (and expand by default in filtered tabs), while manual user toggles
    /// always win within the active `filterScope`.
    public static func items(pinned: [Session], needsYou: [Session] = [], projects: [Project], older: [Session],
                             olderExpanded: Bool, archived: [Session] = [], archivedExpanded: Bool = false,
                             folderCollapse: FolderCollapse? = nil,
                             filterScope: String? = nil) -> [SessionListItem] {
        var out: [SessionListItem] = []
        var seen = Set<String>()
        func add(_ s: Session, pinned: Bool) {
            // A session shows once: where it's pinned, else in Needs you, else in its folder.
            guard seen.insert(s.id).inserted else { return }
            out.append(.row(s, pinned: pinned))
        }
        if !pinned.isEmpty {
            out.append(.pinnedHeader)
            pinned.forEach { add($0, pinned: true) }
        }
        var triageSeen = seen
        let triage = sortNeedsYou(needsYou.filter { triageSeen.insert($0.id).inserted })
        if !triage.isEmpty {
            out.append(.needsYouHeader(triage.count))
            triage.forEach { add($0, pinned: false) }
        }
        for p in projects {
            let rows = p.sessions.filter { !seen.contains($0.id) }
            guard !rows.isEmpty else { continue }
            let summary = FolderSummary.make(rows)
            let expanded = folderCollapse?.isExpanded(path: p.path, summary: summary, filterScope: filterScope) ?? true
            out.append(.projectHeader(p, expanded: expanded, summary: summary))
            if expanded {
                rows.forEach { add($0, pinned: false) }
            }
        }
        if !older.isEmpty {
            out.append(.olderHeader)
            if olderExpanded { older.forEach { add($0, pinned: false) } }
        }
        if !archived.isEmpty {
            out.append(.archivedHeader(archived.count))
            if archivedExpanded { archived.forEach { add($0, pinned: false) } }
        }
        return out
    }
}
