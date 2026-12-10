import Foundation
import Testing
@testable import MossKit

@Suite struct ActiveTasksTests {
    @Test func decodesValidPartialMissingAndMalformedActiveTasks() throws {
        // Complete payload.
        let full = try Snapshot.decode(snapshotData([
            with(sessionJSON(id: "FULL"), ["active_tasks": ["background": 1, "subagent": 2, "cron": 3]]),
        ]))
        let fullTasks = try #require(full.sessions.first?.activeTasks)
        #expect(fullTasks == ActiveTasks(background: 1, subagent: 2, cron: 3))
        #expect(fullTasks.total == 6)
        #expect(fullTasks.hasAny)

        // Partial object defaults missing fields to 0.
        let partial = try Snapshot.decode(snapshotData([
            with(sessionJSON(id: "PARTIAL"), ["active_tasks": ["subagent": 2]]),
        ]))
        #expect(partial.sessions.first?.activeTasks == ActiveTasks(background: 0, subagent: 2, cron: 0))

        // Empty object decodes to all-zero (hasAny == false).
        let empty = try Snapshot.decode(snapshotData([
            with(sessionJSON(id: "EMPTY"), ["active_tasks": [String: Any]()]),
        ]))
        let emptyTasks = try #require(empty.sessions.first?.activeTasks)
        #expect(emptyTasks == ActiveTasks.empty)
        #expect(!emptyTasks.hasAny)
        #expect(emptyTasks.total == 0)

        // Negative values clamp to 0; non-int inner fields fall back to 0 without failing decode.
        let clamped = try Snapshot.decode(snapshotData([
            with(sessionJSON(id: "CLAMP"), ["active_tasks": ["background": -4, "subagent": 1, "cron": -2]]),
            with(sessionJSON(id: "MIXED"), ["active_tasks": ["background": "oops", "cron": 2]]),
        ]))
        #expect(clamped.sessions[0].activeTasks == ActiveTasks(background: 0, subagent: 1, cron: 0))
        #expect(clamped.sessions[1].activeTasks == ActiveTasks(background: 0, subagent: 0, cron: 2))

        // Direct initializer also clamps negatives to 0.
        #expect(ActiveTasks(background: -1, subagent: -2, cron: -3) == ActiveTasks.empty)

        // Older CLI without `active_tasks` decodes to nil.
        let legacy = try Snapshot.decode(snapshotData([sessionJSON(id: "LEGACY")]))
        #expect(legacy.sessions.first?.activeTasks == nil)

        // Malformed non-object shapes and explicit null degrade to nil without losing the session.
        let malformed = try Snapshot.decode(snapshotData([
            with(sessionJSON(id: "STR"), ["active_tasks": "bad-shape"]),
            with(sessionJSON(id: "NUM"), ["active_tasks": 42]),
            with(sessionJSON(id: "ARR"), ["active_tasks": [1, 2, 3]]),
            with(sessionJSON(id: "NULL"), ["active_tasks": NSNull()]),
        ]))
        #expect(malformed.sessions.count == 4)
        #expect(malformed.sessions.allSatisfy { $0.activeTasks == nil })

        // Inner null, fractional Double, and Bool values fall back to 0 cleanly.
        let innerWeird = try Snapshot.decode(snapshotData([
            with(sessionJSON(id: "WEIRD"), ["active_tasks": ["background": NSNull(), "subagent": 1.5, "cron": true]]),
        ]))
        #expect(innerWeird.sessions.first?.activeTasks == ActiveTasks.empty)

        // Extreme Int.max counts never overflow total or hasAny.
        let extreme = ActiveTasks(background: Int.max, subagent: 1, cron: 2)
        #expect(extreme.hasAny)
        #expect(extreme.total == Int.max)
    }

    @Test func primaryBadgeRespectsPrioritySubagentOverCronOverBackground() {
        // Exhaustive 8-combination truth table: subagent > cron > background.
        let cases: [(bg: Int, sub: Int, cron: Int, expected: ActiveTasks.BadgeKind?)] = [
            (0, 0, 0, nil),
            (1, 0, 0, .background),
            (0, 0, 1, .cron),
            (3, 0, 1, .cron),
            (0, 1, 0, .subagent),
            (2, 1, 0, .subagent),
            (0, 1, 2, .subagent),
            (4, 2, 3, .subagent),
        ]

        for c in cases {
            let tasks = ActiveTasks(background: c.bg, subagent: c.sub, cron: c.cron)
            #expect(tasks.primaryBadge == c.expected, "Expected \(String(describing: c.expected)) for \(tasks)")
            #expect(tasks.hasAny == (c.expected != nil))
            #expect(tasks.total == c.bg + c.sub + c.cron)
        }
    }

    @Test func badgeHiddenWhenArchivedOrNotRunning() throws {
        let nonEmpty: [String: Any] = ["background": 1, "subagent": 2, "cron": 1]
        let allZero: [String: Any] = ["background": 0, "subagent": 0, "cron": 0]
        let list = try Snapshot.decode(snapshotData([
            with(sessionJSON(id: "WORK", status: "running", busy: true), ["active_tasks": nonEmpty]),
            with(sessionJSON(id: "WAIT", status: "running", busy: false), ["active_tasks": ["background": 0, "subagent": 0, "cron": 1]]),
            with(sessionJSON(id: "NEED", status: "running", busy: false, attention: "permission"), ["active_tasks": ["background": 2, "subagent": 0, "cron": 0]]),
            with(sessionJSON(id: "ZERO", status: "running", busy: true), ["active_tasks": allZero]),
            with(sessionJSON(id: "INT", status: "interrupted", busy: false), ["active_tasks": nonEmpty]),
            with(sessionJSON(id: "CLS", status: "closed", busy: false), ["active_tasks": nonEmpty]),
            with(sessionJSON(id: "ARC", status: "running", busy: true), ["archived_at": "2026-10-16T11:00:00Z", "active_tasks": nonEmpty]),
        ])).sessions

        // Running live sessions surface their highest-priority badge.
        #expect(list[0].state == .working)
        #expect(list[0].activeTaskBadge == .subagent)
        #expect(list[0].visibleActiveTasks == ActiveTasks(background: 1, subagent: 2, cron: 1))

        #expect(list[1].state == .waiting)
        #expect(list[1].activeTaskBadge == .cron)

        #expect(list[2].state == .needsYou)
        #expect(list[2].activeTaskBadge == .background)

        // All-zero, interrupted, closed, and archived sessions never render a badge.
        #expect(list[3].activeTaskBadge == nil)
        #expect(list[3].visibleActiveTasks == nil)

        #expect(list[4].state == .interrupted)
        #expect(list[4].activeTaskBadge == nil)
        #expect(list[4].visibleActiveTasks == nil)

        #expect(list[5].state == .closed)
        #expect(list[5].activeTaskBadge == nil)
        #expect(list[5].visibleActiveTasks == nil)

        #expect(list[6].isArchived)
        #expect(list[6].activeTaskBadge == nil)
        #expect(list[6].visibleActiveTasks == nil)
    }

    @Test func copyCompliesWithDesignVoiceAndLengthBudgetsInBothLanguages() {
        let bannedTerms = [
            "subagent", "cron", "daemon", "pid", "进程", "后台进程", "子代理",
            "cli", "hook", "tmux", "请", "您", "!", "！",
        ]

        // Exact copy verification in Chinese.
        L.$override.withValue(.zh) {
            #expect(ActiveTasks.empty.summaryText() == nil)
            #expect(ActiveTasks.empty.iconTooltip(base: "在忙") == "在忙")
            #expect(ActiveTasks.empty.iconAccessibilityLabel(base: "在忙") == "在忙")

            #expect(ActiveTasks(subagent: 2).summaryText() == "2 个子任务在跑")
            #expect(ActiveTasks(cron: 1).summaryText() == "1 个定时任务在跑")
            #expect(ActiveTasks(background: 1).summaryText() == "1 个后台任务在跑")

            #expect(ActiveTasks(subagent: 2, cron: 1).summaryText() == "2 个子任务、1 个定时任务")
            #expect(ActiveTasks(background: 3, subagent: 2).summaryText() == "2 个子任务、3 个后台任务")
            #expect(ActiveTasks(background: 2, cron: 1).summaryText() == "1 个定时任务、2 个后台任务")

            #expect(ActiveTasks(background: 3, subagent: 2, cron: 1).summaryText() == "子任务 2、定时任务 1、后台任务 3")

            // Single line when within 22 chars; auto-splits on \n when over budget.
            #expect(ActiveTasks(subagent: 2).iconTooltip(base: "在忙") == "在忙 · 2 个子任务在跑")
            #expect(ActiveTasks(background: 3, subagent: 2, cron: 1).iconTooltip(base: "在忙") == "在忙\n子任务 2、定时任务 1、后台任务 3")
            #expect(ActiveTasks(subagent: 2).iconAccessibilityLabel(base: "在忙") == "在忙，2 个子任务在跑")
        }

        // Exact copy verification in English.
        L.$override.withValue(.en) {
            #expect(ActiveTasks.empty.summaryText() == nil)
            #expect(ActiveTasks.empty.iconTooltip(base: "Working") == "Working")
            #expect(ActiveTasks.empty.iconAccessibilityLabel(base: "Working") == "Working")

            #expect(ActiveTasks(subagent: 1).summaryText() == "1 sub-task running")
            #expect(ActiveTasks(subagent: 2).summaryText() == "2 sub-tasks running")
            #expect(ActiveTasks(cron: 1).summaryText() == "1 scheduled task active")
            #expect(ActiveTasks(cron: 2).summaryText() == "2 scheduled tasks active")
            #expect(ActiveTasks(background: 1).summaryText() == "1 background task running")
            #expect(ActiveTasks(background: 3).summaryText() == "3 background tasks running")

            #expect(ActiveTasks(subagent: 2, cron: 1).summaryText() == "2 sub-tasks, 1 scheduled task")
            #expect(ActiveTasks(background: 3, subagent: 2, cron: 1).summaryText() == "2 sub-tasks, 1 scheduled task, 3 background tasks")

            #expect(ActiveTasks(subagent: 2).iconTooltip(base: "Working") == "Working · 2 sub-tasks running")
            #expect(
                ActiveTasks(background: 3, subagent: 2, cron: 1).iconTooltip(base: "Waiting for your reply")
                    == "Waiting for your reply\n2 sub-tasks, 1 scheduled task, 3 background tasks"
            )
            #expect(ActiveTasks(subagent: 2).iconAccessibilityLabel(base: "Working") == "Working, 2 sub-tasks running")
        }

        // Sweep 1/2/3-kind and single/double-digit combinations against every running status label.
        let samples: [ActiveTasks] = [
            ActiveTasks(background: 1),
            ActiveTasks(background: 12),
            ActiveTasks(subagent: 1),
            ActiveTasks(subagent: 15),
            ActiveTasks(cron: 1),
            ActiveTasks(cron: 10),
            ActiveTasks(background: 2, subagent: 1),
            ActiveTasks(background: 12, subagent: 14),
            ActiveTasks(subagent: 2, cron: 1),
            ActiveTasks(subagent: 12, cron: 11),
            ActiveTasks(background: 3, cron: 2),
            ActiveTasks(background: 15, cron: 10),
            ActiveTasks(background: 3, subagent: 2, cron: 1),
            ActiveTasks(background: 34, subagent: 12, cron: 10),
            ActiveTasks(background: 99, subagent: 99, cron: 99),
        ]

        let zhBases = ["在忙", "等你回话", "等你同意", "有个问题", "需要你"]
        let enBases = ["Working", "Waiting for your reply", "Needs your OK", "Has a question", "Needs you"]

        for (lang, bases, limit) in [(Lang.zh, zhBases, 22), (Lang.en, enBases, 60)] {
            L.$override.withValue(lang) {
                for tasks in samples {
                    let summary = tasks.summaryText() ?? ""
                    #expect(!summary.isEmpty)
                    #expect(summary.count <= limit, "Summary too long (\(summary.count)/\(limit)) for \(lang): \(summary)")
                    for term in bannedTerms {
                        #expect(!summary.localizedCaseInsensitiveContains(term), "Banned term '\(term)' in '\(summary)'")
                    }

                    for base in bases {
                        let tip = tasks.iconTooltip(base: base)
                        for line in tip.split(separator: "\n", omittingEmptySubsequences: false) {
                            #expect(line.count <= limit, "Tooltip line too long (\(line.count)/\(limit)) for \(lang): \(line)")
                        }
                        for term in bannedTerms {
                            #expect(!tip.localizedCaseInsensitiveContains(term), "Banned term '\(term)' in '\(tip)'")
                        }

                        let a11y = tasks.iconAccessibilityLabel(base: base)
                        #expect(a11y.contains(base))
                        #expect(a11y.contains(summary))
                        for term in bannedTerms {
                            #expect(!a11y.localizedCaseInsensitiveContains(term), "Banned term '\(term)' in '\(a11y)'")
                        }
                    }
                }
            }
        }
    }
}
