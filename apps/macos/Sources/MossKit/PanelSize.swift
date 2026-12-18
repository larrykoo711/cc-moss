import Foundation

/// How tall the panel is (user 2026-10-19): three sizes by how many
/// sessions you have, decided when the panel opens, never while it's open.
public enum PanelTier: Int, Comparable, Sendable {
    case compact, regular, tall

    public static func < (a: PanelTier, b: PanelTier) -> Bool { a.rawValue < b.rawValue }
}

public enum PanelSize {
    /// Session counts from which the panel grows.
    static func threshold(_ tier: PanelTier) -> Int {
        switch tier {
        case .compact: 0
        case .regular: 5
        case .tall: 10
        }
    }

    /// The size for `count` of your sessions (not Moss, not closed). Up as
    /// soon as the count reaches a bigger size; down only once it's 2 below
    /// the current size's threshold, so 4 ↔ 5 doesn't resize every time.
    public static func tier(count: Int, previous: PanelTier?) -> PanelTier {
        let raw: PanelTier = count >= threshold(.tall) ? .tall : count >= threshold(.regular) ? .regular : .compact
        guard let previous, raw < previous else { return raw }
        return count <= threshold(previous) - 2 ? raw : previous
    }

    public static let compact: Double = 460
    public static let regular: Double = 580
    public static let lowest: Double = 420
    /// Minimum comfortable heights when viewing the Moss workspace so Host mode's
    /// Hero KPIs, 24h activity rhythm chart, 2×2 subsystem grid, and terminal bar
    /// never feel cramped on Macs with few active sessions.
    public static let mossStewardMin: Double = regular
    public static let mossHostMin: Double = 700

    /// The height in points on a screen with `visible` points of height to
    /// spare: the tall size is 70% of it, between 720 and 900; no size is
    /// taller than the screen less 80, or shorter than 420.
    public static func height(_ tier: PanelTier, visible: Double) -> Double {
        let wanted: Double = switch tier {
        case .compact: compact
        case .regular: regular
        case .tall: min(900, max(720, visible * 0.7))
        }
        return max(lowest, min(wanted, visible - 80))
    }

    /// Effective panel height accounting for the active page. Sessions/To-Do use
    /// the session-count tier; switching to the Moss page expands compact panels
    /// to a comfortable workspace height (clamped to `visible - 80` and `>= lowest`).
    public static func height(
        _ tier: PanelTier,
        visible: Double,
        onMossPage: Bool,
        isMossHostMode: Bool
    ) -> Double {
        let base = height(tier, visible: visible)
        guard onMossPage else { return base }
        let floor = isMossHostMode ? mossHostMin : mossStewardMin
        let wanted = max(base, floor)
        return max(lowest, min(wanted, visible - 80))
    }
}

/// Pure, content-driven panel height engine shared by the live menubar panel
/// and deterministic unit tests.
///
/// Computes `targetHeight = round(clamp(chromeHeight + bodyHeight, minHeight, screenCap))`
/// from non-scrolling chrome plus intrinsic page body height, capped safely from
/// `anchorTopY` down to `visibleFrame.minY + 12`, with anti-oscillation locks
/// (`ceil` quantization, 2pt deadband, and shrink-lock).
public struct PanelHeightSpec: Equatable, Sendable {
    public enum PageKind: Equatable, Sendable {
        case sessions
        case queue
        case mossHost
        case mossSteward

        /// Comfortable minimum height per page before small-screen clamping.
        public var minHeight: Double {
            switch self {
            case .sessions: 280
            case .queue: 280
            case .mossHost: 360
            case .mossSteward: 420
            }
        }
    }

    public struct Result: Equatable, Sendable {
        public var targetHeight: Double
        public var screenCap: Double
        public var minHeight: Double
        public var naturalHeight: Double
        public var needsScroll: Bool

        public init(
            targetHeight: Double,
            screenCap: Double,
            minHeight: Double,
            naturalHeight: Double,
            needsScroll: Bool
        ) {
            self.targetHeight = targetHeight
            self.screenCap = screenCap
            self.minHeight = minHeight
            self.naturalHeight = naturalHeight
            self.needsScroll = needsScroll
        }
    }

    public struct Transition: Equatable, Sendable {
        public var appliedHeight: Double
        public var didChange: Bool
        public var deferredShrink: Bool

        public init(appliedHeight: Double, didChange: Bool, deferredShrink: Bool) {
            self.appliedHeight = appliedHeight
            self.didChange = didChange
            self.deferredShrink = deferredShrink
        }
    }

    /// Expanded inline subviews attached to individual rows on the Sessions page.
    public struct SessionRowExpansion: Equatable, Sendable {
        public var replyOpenID: String?
        public var adoptAskID: String?
        public var providerPlanID: String?
        public var restoreSourceExpandedIDs: Set<String>
        public var rowNoteID: String?

        public init(
            replyOpenID: String? = nil,
            adoptAskID: String? = nil,
            providerPlanID: String? = nil,
            restoreSourceExpandedIDs: Set<String> = [],
            rowNoteID: String? = nil
        ) {
            self.replyOpenID = replyOpenID
            self.adoptAskID = adoptAskID
            self.providerPlanID = providerPlanID
            self.restoreSourceExpandedIDs = restoreSourceExpandedIDs
            self.rowNoteID = rowNoteID
        }
    }

    public static let bottomInset: Double = 12
    public static let minScreenCap: Double = 280
    public static let maxScreenCap: Double = 860
    public static let deadband: Double = 2
    public static let coalesceMilliseconds: Int = 24

    // Deterministic Sessions list geometry constants matching Components.swift & PanelView.swift.
    public static let sessionRowHeight: Double = 50         // 48pt SessionRow + 2pt vertical padding
    public static let folderHeaderHeight: Double = 38       // 30pt minHeight + 6pt top + 2pt bottom
    public static let sectionHeaderHeight: Double = 32      // Pinned / NeedsYou / Closed / ArchivedResults / Said
    public static let askMossCardHeight: Double = 72
    public static let askMossLineHeight: Double = 36
    public static let listBottomPadding: Double = 10
    public static let queueNudgeAllowance: Double = 56
    public static let inlineReplyHeight: Double = 54
    public static let inlineAdoptHeight: Double = 78
    public static let inlineProviderPlanHeight: Double = 124
    public static let inlineRestoreSourceHeight: Double = 140
    public static let inlineRowNoteHeight: Double = 24

    // Fallback chrome estimates used before SwiftUI's first layout pass reports live geometry.
    public static let sessionsSearchChromeHeight: Double = 51 // 50pt searchBar + 1pt hairline
    public static let sessionsFilterBarHeight: Double = 44    // 32pt bar + 10pt top + 2pt bottom
    public static let sessionsActionBarHeight: Double = 46
    public static let queueHeaderChromeHeight: Double = 51    // 50pt header + 1pt hairline
    public static let queueEmptyBodyHeight: Double = 259      // ~310pt total with 51pt header

    /// Safe height ceiling from actual `anchorTopY` down to `visibleFrame.minY + 12`,
    /// clamped to `[280, 860]`.
    public static func screenCap(visibleFrame: CGRect, anchorTopY: CGFloat? = nil) -> Double {
        let topY = anchorTopY.map(Double.init) ?? (Double(visibleFrame.maxY) - Double(PanelPlacement.margin))
        let available = floor(topY - (Double(visibleFrame.minY) + bottomInset))
        return max(minScreenCap, min(maxScreenCap, available))
    }

    /// Computes `targetHeight = round(clamp(chromeHeight + bodyHeight, minHeight, screenCap))`
    /// and `needsScroll = (chromeHeight + bodyHeight) > screenCap + 1`.
    /// When `visibleFrame.height < 500`, `minHeight = min(screenCap, desiredMin)` so
    /// the panel never exceeds `visibleFrame`.
    public static func resolve(
        page: PageKind,
        chromeHeight: Double,
        bodyHeight: Double,
        overlayFloor: Double = 0,
        visibleFrame: CGRect,
        anchorTopY: CGFloat? = nil
    ) -> Result {
        let cap = screenCap(visibleFrame: visibleFrame, anchorTopY: anchorTopY)
        let desiredMin = max(page.minHeight, overlayFloor)
        let effectiveMin = min(cap, desiredMin)
        let natural = max(0, chromeHeight) + max(0, bodyHeight)
        let clamped = min(cap, max(effectiveMin, natural))
        let target = round(clamped)
        let needsScroll = natural > cap + 1
        return Result(
            targetHeight: target,
            screenCap: cap,
            minHeight: effectiveMin,
            naturalHeight: natural,
            needsScroll: needsScroll
        )
    }

    /// Applies `ceil` quantization, 2pt deadband, and shrink-lock.
    /// When `shrinkLocked` is true (dropdown, menu, popover, or row hover active),
    /// growth is permitted immediately while shrinking is deferred until idle.
    public static func resolveTransition(
        currentHeight: Double,
        desiredHeight: Double,
        shrinkLocked: Bool,
        deadband: Double = PanelHeightSpec.deadband
    ) -> Transition {
        let current = ceil(currentHeight)
        let desired = ceil(desiredHeight)
        let delta = desired - current
        if abs(delta) <= deadband {
            return Transition(appliedHeight: current, didChange: false, deferredShrink: false)
        }
        if delta < 0 && shrinkLocked {
            return Transition(appliedHeight: current, didChange: false, deferredShrink: true)
        }
        return Transition(appliedHeight: desired, didChange: true, deferredShrink: false)
    }

    /// Deterministic body height for the Sessions list from `SessionListItem`s,
    /// respecting collapsed folders, filters, search results, expanded inline
    /// row panels, and the floating `QueueNudge`.
    public static func sessionsBodyHeight(
        items: [SessionListItem],
        expansions: SessionRowExpansion = SessionRowExpansion(),
        hasQueueNudge: Bool = false
    ) -> Double {
        var total: Double = listBottomPadding
        for item in items {
            switch item {
            case .pinnedHeader, .needsYouHeader, .closedHeader, .archivedResultsHeader, .saidHeader:
                total += sectionHeaderHeight
            case .projectHeader, .olderHeader, .archivedHeader:
                total += folderHeaderHeight
            case let .row(session, _):
                total += sessionRowHeight + inlineExpansionHeight(for: session.id, closed: false, expansions: expansions)
            case let .hit(hit, closed):
                total += sessionRowHeight + inlineExpansionHeight(for: hit.session.id, closed: closed, expansions: expansions)
            case let .said(hit):
                let closed = hit.session.state == .closed && !hit.session.isArchived
                total += sessionRowHeight + inlineExpansionHeight(for: hit.session.id, closed: closed, expansions: expansions)
            case .noMatch:
                total += askMossCardHeight
            case .askMoss:
                total += askMossLineHeight
            }
        }
        if hasQueueNudge {
            total += queueNudgeAllowance
        }
        return total
    }

    private static func inlineExpansionHeight(
        for sessionID: String,
        closed: Bool,
        expansions: SessionRowExpansion
    ) -> Double {
        var extra: Double = 0
        if expansions.replyOpenID == sessionID { extra += inlineReplyHeight }
        if !closed && expansions.adoptAskID == sessionID { extra += inlineAdoptHeight }
        if !closed && expansions.providerPlanID == sessionID { extra += inlineProviderPlanHeight }
        if expansions.restoreSourceExpandedIDs.contains(sessionID) { extra += inlineRestoreSourceHeight }
        if expansions.rowNoteID == sessionID { extra += inlineRowNoteHeight }
        return extra
    }

    /// Pre-layout estimate for the Moss Host workspace so Frame 0 opens at the
    /// right height before live `.onGeometryChange` measurements refine it.
    public static func estimatedMossHostMetrics(
        hasKube: Bool,
        signalCount: Int,
        hasReplyCard: Bool = false,
        replyBusy: Bool = false,
        hasNetworkBanner: Bool = false,
        hasBlockedBanner: Bool = false,
        hasNotice: Bool = false
    ) -> (chrome: Double, body: Double) {
        let topChrome: Double = 51 + (hasBlockedBanner ? 92 : 0)
        let bottomChrome: Double = 85 + (hasNotice ? 30 : 0)
        var body: Double = 28 // top 14 + bottom 14 scroll content padding
        if hasReplyCard {
            body += 104 + 12
        } else if replyBusy {
            body += 40 + 12
        }
        body += 175 + (hasNetworkBanner ? 34 : 0) // MossKubeHeroCard
        if hasKube {
            body += 12 + 132 // MossRhythmChartCard
        }
        let rows = max(1, (max(0, signalCount) + 1) / 2)
        if signalCount > 0 {
            body += 12 + Double(rows) * 94 + Double(max(0, rows - 1)) * 10
        }
        return (chrome: topChrome + bottomChrome, body: body)
    }

    /// Pre-layout estimate for the To Do queue page (empty ~310pt; expanded item ~550pt).
    public static func estimatedQueueMetrics(
        itemCount: Int,
        expanded: Bool
    ) -> (chrome: Double, body: Double) {
        guard itemCount > 0 else {
            return (chrome: queueHeaderChromeHeight, body: queueEmptyBodyHeight)
        }
        if itemCount > 12 {
            return (chrome: queueHeaderChromeHeight, body: maxScreenCap)
        }
        let collapsedHeight = Double(itemCount) * 52 + Double(max(0, itemCount - 1)) * 8 + 20
        let body = expanded ? (collapsedHeight + 427) : collapsedHeight
        return (chrome: queueHeaderChromeHeight, body: body)
    }

    /// Calm, bounded height for Moss Steward mode: empty state ~460pt; chat view
    /// steps smoothly by message count so streaming tokens never jitter the frame.
    public static func mossStewardDesiredHeight(
        messageCount: Int,
        hasNetworkBanner: Bool = false,
        hasBlockedBanner: Bool = false,
        hasWaitingCard: Bool = false
    ) -> Double {
        let base: Double = switch messageCount {
        case 0: 460
        case 1...2: 540
        case 3...4: 600
        default: 660
        }
        var extra: Double = 0
        if hasNetworkBanner { extra += 44 }
        if hasBlockedBanner { extra += 92 }
        if hasWaitingCard { extra += 68 }
        return base + extra
    }

    /// Clamps a secondary window's nominal height against `visibleHeight - margin`.
    public static func clampedWindowHeight(
        nominal: Double,
        visibleHeight: Double,
        margin: Double = 48,
        floor minHeight: Double = 360
    ) -> Double {
        let available = floor(visibleHeight - margin)
        guard available > 0 else { return min(nominal, max(0, visibleHeight)) }
        let safeMin = min(minHeight, available)
        return max(safeMin, min(nominal, available))
    }

    /// Adaptive vertical bounds for the resizable Settings window:
    /// `minHeight: 500`, initial `min(680, visibleHeight - 96)`, `maxHeight: visibleHeight - 64`.
    public static func settingsHeightBounds(visibleHeight: Double) -> (min: Double, initial: Double, max: Double) {
        let maxH = max(360, floor(visibleHeight - 64))
        let minH = min(500, maxH)
        let initial = min(maxH, max(minH, min(680, floor(visibleHeight - 96))))
        return (min: minH, initial: initial, max: maxH)
    }
}
