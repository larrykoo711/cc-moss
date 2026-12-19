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

/// Stable-canvas panel height engine shared by the live menubar panel,
/// bottom-edge drag resizing, secondary windows, and deterministic unit tests.
///
/// Design contract (macOS HIG / Raycast / Fantastical model):
/// - Opening the panel resolves a single stable height shared across all tabs
///   (Sessions, To Do, Moss): either the user's persisted custom drag height
///   (clamped safely to the active display) or a screen-proportional smart
///   default (`clamp(round(available * 0.66), 520, 660)`).
/// - While the panel is open, content changes (typing, filtering, tab switches,
///   banners, hover, background refreshes) never resize the outer window frame.
/// - Only explicit user vertical drags on the bottom edge, double-click reset,
///   or screen parameter changes that would overflow the new display adjust it.
public struct PanelHeightSpec: Equatable, Sendable {
    public struct StableResult: Equatable, Sendable {
        public var targetHeight: Double
        public var defaultHeight: Double
        public var minHeight: Double
        public var screenCap: Double
        public var isCustom: Bool

        public init(
            targetHeight: Double,
            defaultHeight: Double,
            minHeight: Double,
            screenCap: Double,
            isCustom: Bool
        ) {
            self.targetHeight = targetHeight
            self.defaultHeight = defaultHeight
            self.minHeight = minHeight
            self.screenCap = screenCap
            self.isCustom = isCustom
        }
    }

    public static let bottomInset: Double = 12
    public static let minScreenCap: Double = 280
    public static let maxScreenCap: Double = 900
    public static let defaultRatio: Double = 0.66
    public static let defaultMinHeight: Double = 520
    public static let defaultMaxHeight: Double = 660
    public static let userMinHeight: Double = 460
    public static let preferredHeightDefaultsKey = "ccMoss.panelPreferredHeight"

    /// Available vertical clearance from actual `anchorTopY` down to
    /// `visibleFrame.minY + bottomInset`, floored to integer points.
    public static func availableHeight(visibleFrame: CGRect, anchorTopY: CGFloat? = nil) -> Double {
        let topY = anchorTopY.map(Double.init) ?? (Double(visibleFrame.maxY) - Double(PanelPlacement.margin))
        return max(0, floor(topY - (Double(visibleFrame.minY) + bottomInset)))
    }

    /// Safe maximum panel height for the active display, clamped to `[280, 900]`.
    public static func screenCap(visibleFrame: CGRect, anchorTopY: CGFloat? = nil) -> Double {
        let available = availableHeight(visibleFrame: visibleFrame, anchorTopY: anchorTopY)
        return max(minScreenCap, min(maxScreenCap, available))
    }

    /// Screen-proportional smart default height:
    /// `round(available * 0.66)` bounded inside `[min(cap, 520), min(cap, 660)]`.
    public static func defaultHeight(visibleFrame: CGRect, anchorTopY: CGFloat? = nil) -> Double {
        let available = availableHeight(visibleFrame: visibleFrame, anchorTopY: anchorTopY)
        let cap = screenCap(visibleFrame: visibleFrame, anchorTopY: anchorTopY)
        let low = min(cap, defaultMinHeight)
        let high = min(cap, defaultMaxHeight)
        let proportional = round(available * defaultRatio)
        return min(high, max(low, proportional))
    }

    /// Resolves the stable height when opening or re-anchoring the panel.
    /// Uses `preferredHeight` when present (clamped to `[min(cap, 460), cap]`),
    /// otherwise falls back to the screen-proportional `defaultHeight`.
    public static func resolveStable(
        preferredHeight: Double?,
        visibleFrame: CGRect,
        anchorTopY: CGFloat? = nil
    ) -> StableResult {
        let cap = screenCap(visibleFrame: visibleFrame, anchorTopY: anchorTopY)
        let minAllowed = min(cap, userMinHeight)
        let smartDefault = defaultHeight(visibleFrame: visibleFrame, anchorTopY: anchorTopY)
        if let preferred = preferredHeight, preferred.isFinite, preferred > 0 {
            let clamped = min(cap, max(minAllowed, round(preferred)))
            return StableResult(
                targetHeight: clamped,
                defaultHeight: smartDefault,
                minHeight: minAllowed,
                screenCap: cap,
                isCustom: true
            )
        }
        return StableResult(
            targetHeight: smartDefault,
            defaultHeight: smartDefault,
            minHeight: minAllowed,
            screenCap: cap,
            isCustom: false
        )
    }

    /// Clamps a live vertical bottom-edge drag height to integer points inside
    /// `[min(cap, 460), cap]` so the panel never crushes forms or covers the Dock.
    public static func clampedDragHeight(
        _ proposed: Double,
        visibleFrame: CGRect,
        anchorTopY: CGFloat? = nil
    ) -> Double {
        let cap = screenCap(visibleFrame: visibleFrame, anchorTopY: anchorTopY)
        let minAllowed = min(cap, userMinHeight)
        guard proposed.isFinite else { return defaultHeight(visibleFrame: visibleFrame, anchorTopY: anchorTopY) }
        return min(cap, max(minAllowed, round(proposed)))
    }

    /// Resolves height when screen parameters change while the panel is open:
    /// preserves the current height whenever it still fits on the active screen,
    /// clamping downward only if it would overflow `screenCap`.
    public static func clampedForScreenChange(
        currentHeight: Double,
        visibleFrame: CGRect,
        anchorTopY: CGFloat? = nil
    ) -> Double {
        let cap = screenCap(visibleFrame: visibleFrame, anchorTopY: anchorTopY)
        guard currentHeight.isFinite, currentHeight > 0 else {
            return defaultHeight(visibleFrame: visibleFrame, anchorTopY: anchorTopY)
        }
        let rounded = round(currentHeight)
        return rounded > cap ? cap : rounded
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

/// Persists the user's manually dragged menubar panel height (`nil` = smart default).
public enum PanelHeightStore {
    public static func load(from defaults: UserDefaults = .standard) -> Double? {
        guard defaults.object(forKey: PanelHeightSpec.preferredHeightDefaultsKey) != nil else { return nil }
        let value = defaults.double(forKey: PanelHeightSpec.preferredHeightDefaultsKey)
        guard value.isFinite, value > 0 else { return nil }
        return round(value)
    }

    public static func save(_ height: Double?, to defaults: UserDefaults = .standard) {
        if let height, height.isFinite, height > 0 {
            defaults.set(round(height), forKey: PanelHeightSpec.preferredHeightDefaultsKey)
        } else {
            defaults.removeObject(forKey: PanelHeightSpec.preferredHeightDefaultsKey)
        }
    }
}
