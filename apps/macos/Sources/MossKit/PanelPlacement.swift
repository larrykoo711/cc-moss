import Foundation

/// Where the sessions panel goes (screen coordinates, y up): under the menu
/// bar icon, left edges lined up, inside the screen's visible area. Right
/// after a cold launch the icon may not be laid out yet (an empty frame, or
/// one at the bottom left, not in a menu bar): then the top right of the
/// screen under the pointer.
public enum PanelPlacement {
    public struct Screen: Equatable, Sendable {
        public var frame: CGRect
        public var visible: CGRect

        public init(frame: CGRect, visible: CGRect) {
            self.frame = frame
            self.visible = visible
        }
    }

    /// Resolved target screen, validated menu-bar icon rectangle (if any),
    /// and panel top Y coordinate shared by height calculation and placement.
    public struct Target: Equatable, Sendable {
        public var screen: Screen
        public var usableAnchor: CGRect?
        public var anchorTopY: CGFloat

        public init(screen: Screen, usableAnchor: CGRect?, anchorTopY: CGFloat) {
            self.screen = screen
            self.usableAnchor = usableAnchor
            self.anchorTopY = anchorTopY
        }
    }

    public static let margin: CGFloat = 8
    /// Between the icon and the panel's top.
    public static let gap: CGFloat = 5

    /// A laid-out icon sits in a screen's menu bar, at its top (the bar may
    /// hide itself, so not "above the visible area"); a not-yet-placed one
    /// reads as an empty or bottom-left rectangle.
    public static func usableAnchor(_ anchor: CGRect?, on screens: [Screen]) -> CGRect? {
        anchor.flatMap { a in
            a.width > 0 && a.height > 0 && screens.contains { $0.frame.intersects(a) && a.midY > $0.frame.maxY - 50 } ? a : nil
        }
    }

    /// Unified screen picker used by both height calculation and frame placement:
    /// prefers the screen intersecting a valid menu-bar icon, then the screen
    /// containing `mouse`, then `screens.first` (the main screen).
    public static func targetScreen(anchor: CGRect?, screens: [Screen], mouse: CGPoint) -> Screen? {
        let usable = usableAnchor(anchor, on: screens)
        return usable.flatMap { a in screens.first { $0.frame.intersects(a) } }
            ?? screens.first { $0.frame.contains(mouse) }
            ?? screens.first
    }

    /// Resolves the target screen together with the validated anchor and panel top Y.
    public static func target(anchor: CGRect?, screens: [Screen], mouse: CGPoint) -> Target? {
        let usable = usableAnchor(anchor, on: screens)
        guard let screen = usable.flatMap({ a in screens.first { $0.frame.intersects(a) } })
            ?? screens.first(where: { $0.frame.contains(mouse) })
            ?? screens.first else {
            return nil
        }
        let anchorTopY = usable.map { min($0.minY - gap, screen.visible.maxY) } ?? (screen.visible.maxY - margin)
        return Target(screen: screen, usableAnchor: usable, anchorTopY: anchorTopY)
    }

    /// - screens: the main screen first.
    public static func frame(anchor: CGRect?, screens: [Screen], mouse: CGPoint, size: CGSize) -> CGRect {
        guard let resolved = target(anchor: anchor, screens: screens, mouse: mouse) else {
            return CGRect(origin: .zero, size: size)
        }
        let visible = resolved.screen.visible
        let top = resolved.usableAnchor.map { $0.minY - gap } ?? (visible.maxY - margin)
        var x = resolved.usableAnchor?.minX ?? (visible.maxX - size.width - margin)
        // Always inside the visible area.
        x = min(max(x, visible.minX + margin), visible.maxX - size.width - margin)
        var y = top - size.height
        y = min(max(y, visible.minY + margin), visible.maxY - size.height)
        return CGRect(x: x, y: y, width: size.width, height: size.height)
    }
}
