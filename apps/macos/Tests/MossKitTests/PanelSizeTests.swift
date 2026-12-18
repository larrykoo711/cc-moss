import Foundation
import Testing
@testable import MossKit

@Suite struct PanelSizeTests {
    @Test func threeSizesByCount() {
        #expect(PanelSize.tier(count: 0, previous: nil) == .compact)
        #expect(PanelSize.tier(count: 4, previous: nil) == .compact)
        #expect(PanelSize.tier(count: 5, previous: nil) == .regular)
        #expect(PanelSize.tier(count: 9, previous: nil) == .regular)
        #expect(PanelSize.tier(count: 10, previous: nil) == .tall)
    }

    @Test func upAtOnce() {
        #expect(PanelSize.tier(count: 5, previous: .compact) == .regular)
        #expect(PanelSize.tier(count: 12, previous: .compact) == .tall)
    }

    @Test func downOnlyTwoBelow() {
        #expect(PanelSize.tier(count: 4, previous: .regular) == .regular, "4 ↔ 5 doesn't flap")
        #expect(PanelSize.tier(count: 3, previous: .regular) == .compact)
        #expect(PanelSize.tier(count: 9, previous: .tall) == .tall)
        #expect(PanelSize.tier(count: 8, previous: .tall) == .regular)
        #expect(PanelSize.tier(count: 2, previous: .tall) == .compact)
    }

    @Test func fixedSizes() {
        #expect(PanelSize.height(.compact, visible: 1000) == 460)
        #expect(PanelSize.height(.regular, visible: 1000) == 580)
    }

    @Test func tallIsSeventyPercentWithinLimits() {
        #expect(PanelSize.height(.tall, visible: 1100) == 770, "70%")
        #expect(PanelSize.height(.tall, visible: 2000) == 900, "at most 900 on a big screen")
        #expect(PanelSize.height(.tall, visible: 900) == 720, "at least 720")
    }

    @Test func aSmallScreenCaps() {
        #expect(PanelSize.height(.tall, visible: 700) == 620, "screen less 80")
        #expect(PanelSize.height(.regular, visible: 600) == 520)
        #expect(PanelSize.height(.compact, visible: 450) == 420, "never below 420")
    }

    @Test func mossPageAdaptsCompactPanelHeightForStewardAndHost() {
        // Compact panel (few sessions) stays compact on Sessions, expands on Moss.
        #expect(PanelSize.height(.compact, visible: 1000, onMossPage: false, isMossHostMode: true) == 460)
        #expect(PanelSize.height(.compact, visible: 1000, onMossPage: true, isMossHostMode: false) == 580)
        #expect(PanelSize.height(.compact, visible: 1000, onMossPage: true, isMossHostMode: true) == 700)

        // Regular panel expands to 700 for Host mode, stays 580 for Steward.
        #expect(PanelSize.height(.regular, visible: 1000, onMossPage: true, isMossHostMode: false) == 580)
        #expect(PanelSize.height(.regular, visible: 1000, onMossPage: true, isMossHostMode: true) == 700)

        // Tall panel already exceeds the Moss floor and never shrinks.
        #expect(PanelSize.height(.tall, visible: 1200, onMossPage: true, isMossHostMode: true) == 840)

        // Small laptop screen caps safely at visible - 80.
        #expect(PanelSize.height(.compact, visible: 720, onMossPage: true, isMossHostMode: true) == 640)
    }
}

@Suite struct PanelHeightSpecTests {
    private let standardVisible = CGRect(x: 0, y: 0, width: 1512, height: 944)
    private let tallExternalVisible = CGRect(x: -2560, y: 0, width: 2560, height: 1415)
    private let smallVisible = CGRect(x: 0, y: 0, width: 1280, height: 460)

    @Test func collapsedFoldersStayTightInsteadOfStretching() {
        // 12 waiting sessions across 3 folders: all 3 folders collapse by default in All tab.
        let list = sessions((0..<12).map { i in
            let folder = ["alpha", "beta", "gamma"][i % 3]
            return sessionJSON(
                id: "S\(i)",
                name: "task-\(i)",
                busy: false,
                cwd: "/home/u/projects/\(folder)"
            )
        })
        let collapse = FolderCollapse()
        let items = SessionList.items(
            pinned: [],
            projects: Grouping.projects(list, home: "/home/u"),
            older: [],
            olderExpanded: false,
            folderCollapse: collapse,
            filterScope: nil
        )
        // Only the 3 collapsed project headers are visible.
        #expect(items.count == 3)
        let body = PanelHeightSpec.sessionsBodyHeight(items: items)
        let chrome = PanelHeightSpec.sessionsSearchChromeHeight
            + PanelHeightSpec.sessionsFilterBarHeight
            + PanelHeightSpec.sessionsActionBarHeight
        let result = PanelHeightSpec.resolve(
            page: .sessions,
            chromeHeight: chrome,
            bodyHeight: body,
            visibleFrame: standardVisible,
            anchorTopY: standardVisible.maxY
        )
        #expect(result.targetHeight >= 280 && result.targetHeight <= 360,
                "12 collapsed sessions must stay tight (~280–360pt), got \(result.targetHeight)")
        #expect(!result.needsScroll)
    }

    @Test func stackedBannersWithTwoSessionsNeverClipRows() {
        let list = sessions([
            sessionJSON(id: "A", name: "api", busy: true, cwd: "/home/u/projects/acme"),
            sessionJSON(id: "B", name: "web", busy: true, cwd: "/home/u/projects/acme"),
        ])
        let items = SessionList.items(
            pinned: [],
            projects: Grouping.projects(list, home: "/home/u"),
            older: [],
            olderExpanded: false
        )
        let body = PanelHeightSpec.sessionsBodyHeight(items: items)
        // Search (51) + Filter (44) + Action bar (46) + 4 stacked banners (258) = 399pt chrome.
        let stackedChrome: Double = 399
        let result = PanelHeightSpec.resolve(
            page: .sessions,
            chromeHeight: stackedChrome,
            bodyHeight: body,
            visibleFrame: standardVisible,
            anchorTopY: standardVisible.maxY
        )
        #expect(result.targetHeight == round(stackedChrome + body))
        #expect(result.targetHeight - stackedChrome >= body, "rows must never be clipped to 0pt")
        #expect(!result.needsScroll)
    }

    @Test func mossHostWorkspaceAdaptsAcrossVariantsAndTallScreen() {
        // Normal Host workspace (kube present, 4 subsystem tiles): ~695pt, never stretches to 900pt on tall screen.
        let normalMetrics = PanelHeightSpec.estimatedMossHostMetrics(hasKube: true, signalCount: 4)
        let normal = PanelHeightSpec.resolve(
            page: .mossHost,
            chromeHeight: normalMetrics.chrome,
            bodyHeight: normalMetrics.body,
            visibleFrame: tallExternalVisible,
            anchorTopY: tallExternalVisible.maxY
        )
        #expect(normal.targetHeight >= 680 && normal.targetHeight <= 710,
                "normal Host workspace should fit tightly (~695pt), got \(normal.targetHeight)")
        #expect(!normal.needsScroll)

        // Host workspace with pending reply / offline banner: ~800pt.
        let replyMetrics = PanelHeightSpec.estimatedMossHostMetrics(
            hasKube: true,
            signalCount: 4,
            hasReplyCard: true
        )
        let withReply = PanelHeightSpec.resolve(
            page: .mossHost,
            chromeHeight: replyMetrics.chrome,
            bodyHeight: replyMetrics.body,
            visibleFrame: tallExternalVisible,
            anchorTopY: tallExternalVisible.maxY
        )
        #expect(withReply.targetHeight >= 790 && withReply.targetHeight <= 825,
                "Host workspace with reply card should be ~800pt, got \(withReply.targetHeight)")
        #expect(!withReply.needsScroll)

        // Host workspace without kube (no rhythm chart, 2 tiles): ~445pt.
        let noKubeMetrics = PanelHeightSpec.estimatedMossHostMetrics(hasKube: false, signalCount: 2)
        let noKube = PanelHeightSpec.resolve(
            page: .mossHost,
            chromeHeight: noKubeMetrics.chrome,
            bodyHeight: noKubeMetrics.body,
            visibleFrame: tallExternalVisible,
            anchorTopY: tallExternalVisible.maxY
        )
        #expect(noKube.targetHeight >= 435 && noKube.targetHeight <= 460,
                "Host workspace without kube should be ~445pt, got \(noKube.targetHeight)")
        #expect(!noKube.needsScroll)
    }

    @Test func toDoQueueAdaptsBetweenEmptyExpandedAndHuge() {
        // Empty To Do queue: ~310pt.
        let emptyMetrics = PanelHeightSpec.estimatedQueueMetrics(itemCount: 0, expanded: false)
        let empty = PanelHeightSpec.resolve(
            page: .queue,
            chromeHeight: emptyMetrics.chrome,
            bodyHeight: emptyMetrics.body,
            visibleFrame: standardVisible,
            anchorTopY: standardVisible.maxY
        )
        #expect(empty.targetHeight >= 300 && empty.targetHeight <= 320,
                "empty To Do queue should be ~310pt, got \(empty.targetHeight)")
        #expect(!empty.needsScroll)

        // Expanded AskCard: ~550pt.
        let expandedMetrics = PanelHeightSpec.estimatedQueueMetrics(itemCount: 1, expanded: true)
        let expanded = PanelHeightSpec.resolve(
            page: .queue,
            chromeHeight: expandedMetrics.chrome,
            bodyHeight: expandedMetrics.body,
            visibleFrame: standardVisible,
            anchorTopY: standardVisible.maxY
        )
        #expect(expanded.targetHeight >= 530 && expanded.targetHeight <= 570,
                "expanded AskCard queue should be ~550pt, got \(expanded.targetHeight)")
        #expect(!expanded.needsScroll)

        // Huge queue caps at screenCap and enables scrolling in O(1).
        let hugeMetrics = PanelHeightSpec.estimatedQueueMetrics(itemCount: 40, expanded: true)
        let huge = PanelHeightSpec.resolve(
            page: .queue,
            chromeHeight: hugeMetrics.chrome,
            bodyHeight: hugeMetrics.body,
            visibleFrame: standardVisible,
            anchorTopY: standardVisible.maxY
        )
        #expect(huge.targetHeight == huge.screenCap)
        #expect(huge.needsScroll)
    }

    @Test func smallScreenNeverOverflowsVisibleFrame() {
        let dockedSmall = CGRect(x: 0, y: 50, width: 1280, height: 460)
        let anchorTopY = dockedSmall.maxY
        for page in [PanelHeightSpec.PageKind.sessions, .queue, .mossHost, .mossSteward] {
            let tallContent = PanelHeightSpec.resolve(
                page: page,
                chromeHeight: 200,
                bodyHeight: 900,
                overlayFloor: 460,
                visibleFrame: dockedSmall,
                anchorTopY: anchorTopY
            )
            #expect(tallContent.targetHeight <= Double(dockedSmall.height), "never exceeds visibleFrame height")
            #expect(tallContent.targetHeight <= tallContent.screenCap)
            #expect(tallContent.minHeight <= tallContent.screenCap)
            #expect(Double(anchorTopY) - tallContent.targetHeight >= Double(dockedSmall.minY) + PanelHeightSpec.bottomInset)
            #expect(tallContent.needsScroll)
        }

        // Direct 460pt screen with no dock.
        let result = PanelHeightSpec.resolve(
            page: .mossSteward,
            chromeHeight: 0,
            bodyHeight: 460,
            visibleFrame: smallVisible,
            anchorTopY: smallVisible.maxY - PanelPlacement.margin
        )
        #expect(result.screenCap == 440)
        #expect(result.targetHeight == 440)
        #expect(result.targetHeight < Double(smallVisible.height))
    }

    @Test func antiOscillationDeadbandQuantizationAndShrinkLock() {
        // Subpixel jitter and <=2pt deltas are absorbed by ceil + 2pt deadband.
        let jitter = PanelHeightSpec.resolveTransition(currentHeight: 500, desiredHeight: 501.4, shrinkLocked: false)
        #expect(!jitter.didChange)
        #expect(jitter.appliedHeight == 500)

        let boundary = PanelHeightSpec.resolveTransition(currentHeight: 500, desiredHeight: 502, shrinkLocked: false)
        #expect(!boundary.didChange)

        let growPastDeadband = PanelHeightSpec.resolveTransition(currentHeight: 500, desiredHeight: 502.1, shrinkLocked: false)
        #expect(growPastDeadband.didChange)
        #expect(growPastDeadband.appliedHeight == 503)

        // While shrink-locked (dropdown/menu/hover active), growth proceeds immediately but shrink defers.
        let growWhileLocked = PanelHeightSpec.resolveTransition(currentHeight: 320, desiredHeight: 450, shrinkLocked: true)
        #expect(growWhileLocked.didChange)
        #expect(growWhileLocked.appliedHeight == 450)
        #expect(!growWhileLocked.deferredShrink)

        let shrinkWhileLocked = PanelHeightSpec.resolveTransition(currentHeight: 450, desiredHeight: 300, shrinkLocked: true)
        #expect(!shrinkWhileLocked.didChange)
        #expect(shrinkWhileLocked.appliedHeight == 450)
        #expect(shrinkWhileLocked.deferredShrink)

        // Once idle, shrinking completes cleanly.
        let shrinkUnlocked = PanelHeightSpec.resolveTransition(currentHeight: 450, desiredHeight: 300, shrinkLocked: false)
        #expect(shrinkUnlocked.didChange)
        #expect(shrinkUnlocked.appliedHeight == 300)
        #expect(!shrinkUnlocked.deferredShrink)
    }

    @Test func mossStewardStepsSmoothlyAndOverlaysRaiseFloor() {
        #expect(PanelHeightSpec.mossStewardDesiredHeight(messageCount: 0) == 460)
        #expect(PanelHeightSpec.mossStewardDesiredHeight(messageCount: 1) == 540)
        #expect(PanelHeightSpec.mossStewardDesiredHeight(messageCount: 4) == 600)
        #expect(PanelHeightSpec.mossStewardDesiredHeight(messageCount: 20) == 660)

        // Open overlay (e.g. NewSessionForm / CommandPalette) lifts compact panel safely.
        let withOverlay = PanelHeightSpec.resolve(
            page: .sessions,
            chromeHeight: 141,
            bodyHeight: 124,
            overlayFloor: 430,
            visibleFrame: standardVisible,
            anchorTopY: standardVisible.maxY
        )
        #expect(withOverlay.targetHeight == 430)
    }

    @Test func inlineExpansionsAndQueueNudgeIncreaseSessionsBodyHeight() {
        let s = sessions([sessionJSON(id: "A", name: "api", busy: true, cwd: "/home/u/projects/acme")])[0]
        let items: [SessionListItem] = [.row(s, pinned: false)]
        let base = PanelHeightSpec.sessionsBodyHeight(items: items)
        let withReplyAndNudge = PanelHeightSpec.sessionsBodyHeight(
            items: items,
            expansions: .init(replyOpenID: "A"),
            hasQueueNudge: true
        )
        #expect(withReplyAndNudge == base + PanelHeightSpec.inlineReplyHeight + PanelHeightSpec.queueNudgeAllowance)
    }

    @Test func secondaryWindowAndSettingsBoundsClampCleanly() {
        // Welcome / Setup windows keep nominal on tall displays, clamp to visible - 48 on compact ones.
        #expect(PanelHeightSpec.clampedWindowHeight(nominal: 640, visibleHeight: 944) == 640)
        #expect(PanelHeightSpec.clampedWindowHeight(nominal: 656, visibleHeight: 600) == 552)

        // Settings resizable bounds.
        let normal = PanelHeightSpec.settingsHeightBounds(visibleHeight: 944)
        #expect(normal.min == 500)
        #expect(normal.initial == 680)
        #expect(normal.max == 880)

        let compact = PanelHeightSpec.settingsHeightBounds(visibleHeight: 720)
        #expect(compact.min == 500)
        #expect(compact.initial == 624)
        #expect(compact.max == 656)

        let tiny = PanelHeightSpec.settingsHeightBounds(visibleHeight: 520)
        #expect(tiny.max == 456)
        #expect(tiny.min == 456)
        #expect(tiny.initial == 456)
    }
}
