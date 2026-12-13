import Foundation

/// What a session is doing, as the picker shows it.
public enum SessionState: String, Equatable, Sendable {
    /// Running and asking for your attention (permission, question, or input).
    case needsYou
    /// Claude is working on a turn.
    case working
    /// The turn is over; it is your move.
    case waiting
    /// The process is gone without anyone ending it: it can be brought back.
    case interrupted
    case closed

    /// True for any live session still running (whether asking for attention, working, or idle).
    public var isRunning: Bool {
        switch self {
        case .needsYou, .working, .waiting: true
        case .interrupted, .closed: false
        }
    }

    /// For the summary strip, where segments must fit side by side.
    public var shortLabel: String {
        switch self {
        case .needsYou: L.t("Needs you", "需要你")
        case .working: L.t("Working", "在忙")
        case .waiting: L.t("Waiting", "等你回话")
        case .interrupted: L.t("Interrupted", "已中断")
        case .closed: L.t("Closed", "已结束")
        }
    }

    public var label: String {
        switch self {
        case .needsYou: L.t("Needs you", "需要你")
        case .working: L.t("Working", "在忙")
        case .waiting: L.t("Waiting for your reply", "等你回话")
        case .interrupted: L.t("Interrupted", "已中断")
        case .closed: L.t("Closed", "已结束")
        }
    }
}

extension Session {
    public var state: SessionState {
        switch status {
        case "running":
            if needsYou { return .needsYou }
            if let activity, activity.source == "osc7501" {
                switch activity.state {
                case "working":
                    return .working
                case "idle", "done":
                    return .waiting
                default:
                    break
                }
            }
            return busy ? .working : .waiting
        case "interrupted":
            return .interrupted
        default:
            return .closed
        }
    }

    /// Priority rank inside the "Needs you" triage section:
    /// `permission` (0) > `question` (1) > `input` (2) > any other non-empty attention (3).
    public var attentionRank: Int {
        switch effectiveAttention {
        case "permission": 0
        case "question": 1
        case "input": 2
        default: 3
        }
    }

    /// Plain-language reason badge for a running session asking for attention.
    public var attentionHint: String? {
        attentionHint(lang: L.lang)
    }

    public func attentionHint(lang: Lang) -> String? {
        guard needsYou else { return nil }
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }
        switch effectiveAttention {
        case "permission": return t("Needs your OK", "等你同意")
        case "question": return t("Has a question", "有个问题")
        case "input": return t("Waiting for your reply", "等你回话")
        default: return t("Needs you", "需要你")
        }
    }

    /// The session's name; unnamed ones fall back like the picker does: the
    /// tmux session name without its host prefix, else the start of the id.
    public var title: String {
        if let name, !name.isEmpty { return name }
        if isMoss { return "Moss" }
        if let tmuxName = tmux?.sessionName, !tmuxName.isEmpty {
            if let cut = tmuxName.firstIndex(of: "_") {
                let rest = tmuxName[tmuxName.index(after: cut)...]
                if !rest.isEmpty { return String(rest) }
            }
            return tmuxName
        }
        return String(sessionId.prefix(8))
    }

    /// The second line: your note if there is one, else the last thing you said.
    public var subtitle: String? {
        let note = [notes.note, notes.state, notes.goal]
            .compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }
            .first { !$0.isEmpty }
        if let note { return note }
        let prompt = lastPrompt?.trimmingCharacters(in: .whitespacesAndNewlines)
        return prompt?.isEmpty == false ? prompt : nil
    }

    /// True when the note, not the last prompt, fills the second line.
    public var subtitleIsNote: Bool {
        [notes.note, notes.state, notes.goal].contains { $0?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false }
    }

    /// Sessions living in tmux (required for tmux-only operations such as in-place restart).
    public var inTmux: Bool { tmux?.sessionId != nil || tmux?.sessionName != nil }

    /// Sessions hosted by a managed multiplexer backend (`tmux` or experimental `rex`).
    public var inHostBackend: Bool { inTmux || isRex }

    /// It opens in a terminal from here: in a managed host backend (`tmux` or `rex`),
    /// or run by Claude Code in the background (`cc-moss attach` opens all of them).
    public var canOpen: Bool { inHostBackend || background }
}
