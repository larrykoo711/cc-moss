import Foundation

/// Running background, sub-task, and scheduled-task counts reported by
/// `cc-moss ls --json` under `"active_tasks": { "background", "subagent", "cron" }`
/// (schema: 1, protocol literal mirrored in `crates/cc-moss/src/cmd/ls.rs`).
public struct ActiveTasks: Decodable, Equatable, Sendable {
    /// Highest-priority badge overlaid on a running session's status icon.
    public enum BadgeKind: Equatable, Sendable {
        case subagent
        case cron
        case background
    }

    public static let empty = ActiveTasks()
    public static let maxTooltipLineZH = 22
    public static let maxTooltipLineEN = 60

    public let background: Int
    public let subagent: Int
    public let cron: Int

    public init(background: Int = 0, subagent: Int = 0, cron: Int = 0) {
        self.background = max(0, background)
        self.subagent = max(0, subagent)
        self.cron = max(0, cron)
    }

    enum CodingKeys: String, CodingKey {
        case background, subagent, cron
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        background = max(0, (try? c.decodeIfPresent(Int.self, forKey: .background)) ?? 0)
        subagent = max(0, (try? c.decodeIfPresent(Int.self, forKey: .subagent)) ?? 0)
        cron = max(0, (try? c.decodeIfPresent(Int.self, forKey: .cron)) ?? 0)
    }

    public var total: Int {
        let s1 = background.addingReportingOverflow(subagent)
        let first = s1.overflow ? Int.max : s1.partialValue
        let s2 = first.addingReportingOverflow(cron)
        return s2.overflow ? Int.max : s2.partialValue
    }

    public var hasAny: Bool { background > 0 || subagent > 0 || cron > 0 }

    /// Single badge chosen by strict priority: `subagent > cron > background`.
    public var primaryBadge: BadgeKind? {
        if subagent > 0 { return .subagent }
        if cron > 0 { return .cron }
        if background > 0 { return .background }
        return nil
    }

    /// Plain-language summary for hover tooltips and VoiceOver (no technical jargon).
    public func summaryText(lang: Lang = L.lang) -> String? {
        guard hasAny else { return nil }
        let kinds = (subagent > 0 ? 1 : 0) + (cron > 0 ? 1 : 0) + (background > 0 ? 1 : 0)
        if kinds == 1 {
            if subagent > 0 {
                return lang == .zh
                    ? "\(subagent) 个子任务在跑"
                    : "\(subagent) sub-task\(subagent == 1 ? "" : "s") running"
            }
            if cron > 0 {
                return lang == .zh
                    ? "\(cron) 个定时任务在跑"
                    : "\(cron) scheduled task\(cron == 1 ? "" : "s") active"
            }
            return lang == .zh
                ? "\(background) 个后台任务在跑"
                : "\(background) background task\(background == 1 ? "" : "s") running"
        }
        if kinds == 2 {
            if lang == .zh {
                var parts: [String] = []
                if subagent > 0 { parts.append("\(subagent) 个子任务") }
                if cron > 0 { parts.append("\(cron) 个定时任务") }
                if background > 0 { parts.append("\(background) 个后台任务") }
                return parts.joined(separator: "、")
            }
            var parts: [String] = []
            if subagent > 0 { parts.append("\(subagent) sub-task\(subagent == 1 ? "" : "s")") }
            if cron > 0 { parts.append("\(cron) scheduled task\(cron == 1 ? "" : "s")") }
            if background > 0 { parts.append("\(background) background task\(background == 1 ? "" : "s")") }
            return parts.joined(separator: ", ")
        }
        if lang == .zh {
            return "子任务 \(subagent)、定时任务 \(cron)、后台任务 \(background)"
        }
        return "\(subagent) sub-task\(subagent == 1 ? "" : "s"), \(cron) scheduled task\(cron == 1 ? "" : "s"), \(background) background task\(background == 1 ? "" : "s")"
    }

    /// Combines the status icon's base label with active-task summary while keeping
    /// every line inside the design-voice length budget (≤ 22 ZH chars / ≤ 60 EN chars).
    public func iconTooltip(base: String, lang: Lang = L.lang) -> String {
        guard let summary = summaryText(lang: lang) else { return base }
        let single = "\(base) · \(summary)"
        let budget = lang == .zh ? Self.maxTooltipLineZH : Self.maxTooltipLineEN
        return single.count <= budget ? single : "\(base)\n\(summary)"
    }

    /// Spoken label combining status and active-task summary for VoiceOver.
    public func iconAccessibilityLabel(base: String, lang: Lang = L.lang) -> String {
        guard let summary = summaryText(lang: lang) else { return base }
        return lang == .zh ? "\(base)，\(summary)" : "\(base), \(summary)"
    }
}

extension Session {
    /// Active tasks eligible for UI display: hidden for archived or non-running sessions.
    public var visibleActiveTasks: ActiveTasks? {
        guard !isArchived, state.isRunning, let tasks = activeTasks, tasks.hasAny else { return nil }
        return tasks
    }

    /// The highest-priority corner badge for this session's status icon, or `nil` when hidden.
    public var activeTaskBadge: ActiveTasks.BadgeKind? {
        visibleActiveTasks?.primaryBadge
    }
}
