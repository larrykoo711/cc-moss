import Foundation
import Testing
@testable import MossKit

@Suite struct MossHostCardTests {
    @Test func decodesKubeSnapshotFromHostStatusJSON() throws {
        let json = """
        {
          "schema": 1,
          "enabled": true,
          "running": true,
          "since": "2026-10-16T08:00:00Z",
          "restarts": 0,
          "daemon_running": true,
          "activity": "idle",
          "queued": 0,
          "backend": "agy",
          "mode": "host",
          "web_enabled": true,
          "kube": {
            "bot_name": "Atlas",
            "slack_enabled": true,
            "slack_connected": true,
            "slack_workspace": "Acme",
            "slack_file_scopes_ready": true,
            "slack_keychain_locked": false,
            "todos_doing": 3,
            "todos_open": 7,
            "pending_approvals": 1,
            "warm_workers": 2,
            "warm_worker_max_mins": 18,
            "patrol_last_at": "2026-10-16T09:55:00Z",
            "patrol_quiet_hours": false,
            "patrol_quiet_window": "23:00-08:00",
            "patrol_quota_state": "ok",
            "tracked_sessions": 13,
            "nudged_count": 148,
            "archived_count": 32,
            "hourly_activity": [4,6,2,1,0,0,2,5,9,14,20,16,12,18,11,8,13,9,6,10,12,8,5,3],
            "has_memory_file": false,
            "memory_pct": 0,
            "indexed_docs": 14,
            "journal_entries": 9
          }
        }
        """
        let status = try MossStatus.decode(Data(json.utf8))
        #expect(status.mode == .host)
        let kube = try #require(status.kube)
        #expect(kube.botName == "Atlas")
        #expect(kube.slackConnected)
        #expect(kube.slackWorkspace == "Acme")
        #expect(kube.slackFileScopesReady)
        #expect(kube.todosDoing == 3)
        #expect(kube.todosOpen == 7)
        #expect(kube.pendingApprovals == 1)
        #expect(kube.warmWorkers == 2)
        #expect(kube.warmWorkerMaxMins == 18)
        #expect(kube.trackedSessions == 13)
        #expect(kube.nudgedCount == 148)
        #expect(kube.archivedCount == 32)
        #expect(kube.hourlyActivity.count == 24)
        #expect(!kube.hasMemoryFile)
        #expect(kube.indexedDocs == 14)
        #expect(kube.journalEntries == 9)
        #expect(kube.needsAttention)

        // When MEMORY.md doesn't exist, Knowledge tile avoids misleading "0%" progress bar.
        let card = MossHostCard.make(status: status, liveSessions: 13, busySessions: 2, waitingSessions: 1, lang: .zh)
        let memTile = try #require(card.signals.first { $0.id == "memory" })
        #expect(memTile.progress == nil)
        #expect(!memTile.summary.contains("0%"))
        #expect(memTile.summary.contains("9"))
        #expect(card.rhythm?.hours.count == 24)
        #expect(card.rhythm?.peakEvents == 20)
        #expect(card.sessionGauge == MossHostCard.SessionGauge(working: 1, waiting: 1, standby: 11))
    }

    @Test func healthyHostCardSurfacesMetricsSignalsAndTerminalGuide() {
        let now = parseTimestamp("2026-10-16T10:00:00Z")!
        let since = parseTimestamp("2026-10-16T08:00:00Z")!
        let kube = MossKubeStatus(
            botName: "Moss",
            slackEnabled: true,
            slackConnected: true,
            slackWorkspace: "Acme",
            slackFileScopesReady: true,
            todosDoing: 2,
            todosOpen: 5,
            pendingApprovals: 0,
            warmWorkers: 0,
            patrolLastAt: parseTimestamp("2026-10-16T09:56:00Z"),
            patrolQuietWindow: "23:00-08:00",
            patrolQuotaState: "ok",
            memoryPct: 34,
            indexedDocs: 12
        )
        let status = MossStatus(enabled: true, running: true, since: since, activity: .idle,
                                backend: .agy, mode: .host, kube: kube)
        let card = MossHostCard.make(status: status, liveSessions: 6, busySessions: 1, now: now, lang: .zh)

        #expect(card.title == "主人模式")
        let cardEN = MossHostCard.make(status: status, liveSessions: 6, busySessions: 1, now: now, lang: .en)
        #expect(cardEN.title == "Host Mode")
        #expect(card.tone == .ok)
        #expect(!card.breathing)
        #expect(card.headline == "运行平稳")
        #expect(card.detail.contains("Acme"))
        #expect(card.metrics.map(\.value) == ["2", "1/6", "0"])
        #expect(card.signals.count == 4)
        #expect(card.signals.first?.tone == .ok)
        #expect(card.guide.action == .openTerminal)
        #expect(card.guide.cta == "打开")
    }

    @Test func pendingApprovalsAndThinkingUpdateVerdictAndTone() {
        let kube = MossKubeStatus(
            slackEnabled: true,
            slackConnected: true,
            slackWorkspace: "Acme",
            pendingApprovals: 2
        )
        let pendingStatus = MossStatus(enabled: true, running: true, activity: .idle,
                                       backend: .claude, mode: .host, kube: kube)
        let warnCard = MossHostCard.make(status: pendingStatus, liveSessions: 2, busySessions: 0, lang: .en)
        #expect(warnCard.tone == .warn)
        #expect(warnCard.headline.contains("2"))
        #expect(warnCard.metrics.last?.tone == .warn)

        let thinkingStatus = MossStatus(enabled: true, running: true, activity: .thinking,
                                        queued: 1, backend: .agy, mode: .host, kube: kube)
        let busyCard = MossHostCard.make(status: thinkingStatus, liveSessions: 2, busySessions: 1, lang: .zh)
        #expect(busyCard.tone == .busy)
        #expect(busyCard.breathing)
        #expect(busyCard.detail.contains("1"))
    }

    @Test func offlineHostRoutesGuideToSettingsAndHandlesLegacyMissingKube() {
        let offline = MossStatus(enabled: true, running: false, daemonRunning: false,
                                 activity: .offline, backend: .agy, mode: .host, kube: nil)
        let card = MossHostCard.make(status: offline, liveSessions: 0, busySessions: 0, lang: .zh)
        #expect(card.tone == .error)
        #expect(card.guide.action == .openSettings)
        #expect(card.signals.count == 2)
    }

    @Test func waitingOnlyAndMixedSessionsSurfaceWarnToneAndCopy() throws {
        let status = MossStatus(enabled: true, running: true, activity: .idle,
                                backend: .claude, mode: .host, kube: MossKubeStatus())

        // Waiting-only via inclusive busySessions (as MossHostWorkspace passes).
        let waitEN = MossHostCard.make(status: status, liveSessions: 4, busySessions: 2, waitingSessions: 2, lang: .en)
        let waitENMetric = try #require(waitEN.metrics.first { $0.id == "sessions" })
        #expect(waitENMetric.value == "2/4")
        #expect(waitENMetric.tone == .warn)
        #expect(waitENMetric.detail == "2 waiting")
        #expect(waitEN.sessionGauge == MossHostCard.SessionGauge(working: 0, waiting: 2, standby: 2))

        let waitZH = MossHostCard.make(status: status, liveSessions: 4, busySessions: 2, waitingSessions: 2, lang: .zh)
        let waitZHMetric = try #require(waitZH.metrics.first { $0.id == "sessions" })
        #expect(waitZHMetric.tone == .warn)
        #expect(waitZHMetric.detail == "2 个待确认")

        // Waiting-only via disjoint busySessions == 0.
        let disjoint = MossHostCard.make(status: status, liveSessions: 3, busySessions: 0, waitingSessions: 1, lang: .en)
        let disjointMetric = try #require(disjoint.metrics.first { $0.id == "sessions" })
        #expect(disjointMetric.value == "1/3")
        #expect(disjointMetric.tone == .warn)
        #expect(disjointMetric.detail == "1 waiting")

        // Mixed working + waiting highlights waiting attention without hiding busy count.
        let mixedEN = MossHostCard.make(status: status, liveSessions: 5, busySessions: 3, waitingSessions: 1, lang: .en)
        let mixedENMetric = try #require(mixedEN.metrics.first { $0.id == "sessions" })
        #expect(mixedENMetric.value == "3/5")
        #expect(mixedENMetric.tone == .warn)
        #expect(mixedENMetric.detail == "2 busy · 1 waiting")
        #expect(mixedEN.sessionGauge == MossHostCard.SessionGauge(working: 2, waiting: 1, standby: 2))

        let mixedZH = MossHostCard.make(status: status, liveSessions: 5, busySessions: 3, waitingSessions: 1, lang: .zh)
        let mixedZHMetric = try #require(mixedZH.metrics.first { $0.id == "sessions" })
        #expect(mixedZHMetric.tone == .warn)
        #expect(mixedZHMetric.detail == "2 忙碌 · 1 待确认")

        // Working-only stays .busy.
        let busyOnly = MossHostCard.make(status: status, liveSessions: 5, busySessions: 2, waitingSessions: 0, lang: .en)
        let busyOnlyMetric = try #require(busyOnly.metrics.first { $0.id == "sessions" })
        #expect(busyOnlyMetric.tone == .busy)
        #expect(busyOnlyMetric.detail == "2 busy now")
    }

    @Test func quotaWarningElevatesHeroToneToWarn() throws {
        for quotaState in ["warning", "degraded"] {
            let kube = MossKubeStatus(
                slackEnabled: true,
                slackConnected: true,
                slackWorkspace: "Acme",
                patrolQuotaState: quotaState
            )
            let status = MossStatus(enabled: true, running: true, activity: .idle,
                                    backend: .claude, mode: .host, kube: kube)
            let cardEN = MossHostCard.make(status: status, liveSessions: 2, busySessions: 0, lang: .en)
            #expect(kube.needsAttention)
            #expect(cardEN.tone == .warn)
            #expect(cardEN.headline == "Quota warning")
            let patrol = try #require(cardEN.signals.first { $0.id == "patrol" })
            #expect(patrol.tone == .warn)
        }
    }

    @Test func offlineHostWithCachedKubeShowsPausedPatrolCopy() throws {
        let kube = MossKubeStatus(
            patrolLastAt: parseTimestamp("2026-10-16T09:55:00Z"),
            patrolQuotaState: "ok"
        )
        let offline = MossStatus(enabled: true, running: false, daemonRunning: true,
                                 activity: .offline, backend: .claude, mode: .host, kube: kube)

        let cardEN = MossHostCard.make(status: offline, liveSessions: 0, busySessions: 0, lang: .en)
        let patrolEN = try #require(cardEN.signals.first { $0.id == "patrol" })
        #expect(patrolEN.tone == .off)
        #expect(patrolEN.trailing == "Stopped")
        #expect(patrolEN.summary == "Patrol paused (Moss offline)")

        let cardZH = MossHostCard.make(status: offline, liveSessions: 0, busySessions: 0, lang: .zh)
        let patrolZH = try #require(cardZH.signals.first { $0.id == "patrol" })
        #expect(patrolZH.tone == .off)
        #expect(patrolZH.trailing == "未运行")
        #expect(patrolZH.summary == "巡检已暂停（Moss 离线）")
    }

    @Test func englishSingularAndPluralCounts() throws {
        var singleHours = Array(repeating: 0, count: 24)
        singleHours[9] = 1
        let singleKube = MossKubeStatus(
            pendingApprovals: 1,
            patrolQuotaState: "ok",
            nudgedCount: 1,
            archivedCount: 0,
            hourlyActivity: singleHours,
            hasMemoryFile: true,
            memoryPct: 40,
            indexedDocs: 1,
            journalEntries: 1
        )
        let singleStatus = MossStatus(enabled: true, running: true, activity: .idle,
                                      backend: .claude, mode: .host, kube: singleKube)
        let singleCard = MossHostCard.make(status: singleStatus, liveSessions: 1, busySessions: 0, lang: .en)
        #expect(singleCard.headline == "1 pending approval")
        #expect(singleCard.rhythm?.summary == "1 event today")
        let singlePatrol = try #require(singleCard.signals.first { $0.id == "patrol" })
        #expect(singlePatrol.summary == "1 check · 0 archived")
        let singleMem = try #require(singleCard.signals.first { $0.id == "memory" })
        #expect(singleMem.primary == "1 doc")
        #expect(singleMem.summary == "Memory 40% · 1 journal")

        var pluralHours = Array(repeating: 0, count: 24)
        pluralHours[9] = 2
        let pluralKube = MossKubeStatus(
            pendingApprovals: 2,
            patrolQuotaState: "ok",
            nudgedCount: 2,
            archivedCount: 1,
            hourlyActivity: pluralHours,
            hasMemoryFile: false,
            indexedDocs: 2,
            journalEntries: 2
        )
        let pluralStatus = MossStatus(enabled: true, running: true, activity: .idle,
                                      backend: .claude, mode: .host, kube: pluralKube)
        let pluralCard = MossHostCard.make(status: pluralStatus, liveSessions: 2, busySessions: 0, lang: .en)
        #expect(pluralCard.headline == "2 pending approvals")
        #expect(pluralCard.rhythm?.summary == "2 events · 1 archived")
        let pluralPatrol = try #require(pluralCard.signals.first { $0.id == "patrol" })
        #expect(pluralPatrol.summary == "2 checks · 1 archived")
        let pluralMem = try #require(pluralCard.signals.first { $0.id == "memory" })
        #expect(pluralMem.primary == "2 docs")
        #expect(pluralMem.summary == "2 journals · index ready")
    }

    @Test func decodesBotAvatarPathFromKubeJSON() throws {
        let json = """
        {
          "schema": 1,
          "enabled": true,
          "running": true,
          "mode": "host",
          "kube": {
            "bot_name": "Atlas",
            "bot_avatar_path": "/tmp/cc-moss-test/daemon/bot-avatar.png"
          }
        }
        """
        let status = try MossStatus.decode(Data(json.utf8))
        #expect(status.kube?.botAvatarPath == "/tmp/cc-moss-test/daemon/bot-avatar.png")
        let card = MossHostCard.make(status: status, liveSessions: 0, busySessions: 0, lang: .en)
        #expect(card.botAvatarPath == "/tmp/cc-moss-test/daemon/bot-avatar.png")

        let blankJSON = """
        {
          "schema": 1,
          "enabled": true,
          "running": true,
          "mode": "host",
          "kube": {
            "bot_avatar_path": "   "
          }
        }
        """
        let blankStatus = try MossStatus.decode(Data(blankJSON.utf8))
        #expect(blankStatus.kube?.botAvatarPath == nil)
    }

    @Test func sessionCountsKeepsNeedsYouInLiveAndWaiting() throws {
        let list = sessions([
            sessionJSON(id: "NY", status: "running", busy: true, attention: "permission"),
            sessionJSON(id: "WK", status: "running", busy: true),
            sessionJSON(id: "WT", status: "running", busy: false),
            sessionJSON(id: "IN", status: "interrupted"),
            sessionJSON(id: "CL", status: "closed"),
        ])
        let counts = MossHostCard.sessionCounts(from: list)
        #expect(counts == MossHostCard.SessionCounts(live: 3, working: 1, waiting: 1))

        let status = MossStatus(enabled: true, running: true, activity: .idle,
                                backend: .claude, mode: .host, kube: MossKubeStatus())
        let card = MossHostCard.make(
            status: status,
            liveSessions: counts.live,
            busySessions: counts.working + counts.waiting,
            waitingSessions: counts.waiting,
            lang: .en
        )
        #expect(card.sessionGauge == MossHostCard.SessionGauge(working: 1, waiting: 1, standby: 1))
        let sessionsMetric = try #require(card.metrics.first { $0.id == "sessions" })
        #expect(sessionsMetric.value == "2/3")
        #expect(sessionsMetric.tone == .warn)
        #expect(sessionsMetric.detail == "1 busy · 1 waiting")
    }
}
