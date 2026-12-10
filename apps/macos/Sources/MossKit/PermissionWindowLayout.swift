import CoreGraphics

/// Pure window placement math for positioning helper windows directly beside
/// macOS System Settings (or a browser), converting Quartz window bounds into
/// AppKit screen coordinates across single and multi-display setups.
public enum PermissionWindowLayout: Sendable {
    /// Which side of the anchor window (e.g. System Settings) our helper window
    /// sits on. Drives the directional drag-guide arrow (`←` vs `→`).
    public enum RelativeSide: Equatable, Sendable {
        /// Our window is to the RIGHT of System Settings → drag arrow points LEFT (`←`).
        case rightOfAnchor
        /// Our window is to the LEFT of System Settings → drag arrow points RIGHT (`→`).
        case leftOfAnchor
    }

    public struct AdjacentPlacement: Equatable, Sendable {
        public var origin: CGPoint
        public var side: RelativeSide

        public init(origin: CGPoint, side: RelativeSide) {
            self.origin = origin
            self.side = side
        }
    }

    /// Converts a CoreGraphics (`CGWindowBounds`, top-left origin on primary display)
    /// rectangle into AppKit (`NSWindow.frame`, bottom-left origin on primary display)
    /// screen coordinates. Works across negative-origin secondary monitors as well.
    public static func appKitRect(fromQuartz quartzRect: CGRect, primaryScreenHeight: CGFloat) -> CGRect {
        CGRect(
            x: quartzRect.origin.x,
            y: primaryScreenHeight - quartzRect.origin.y - quartzRect.size.height,
            width: quartzRect.size.width,
            height: quartzRect.size.height
        )
    }

    /// Places a helper window directly beside `anchorFrame` (default `16 pt` gap),
    /// preferring its right side so the user drags straight left into System Settings,
    /// falling back to the left side if the right edge has no room, and aligning tops
    /// cleanly within `visibleFrame`.
    public static func adjacentToAnchor(
        windowSize: CGSize,
        anchorFrame: CGRect,
        visibleFrame: CGRect,
        gap: CGFloat = 16,
        edgePadding: CGFloat = 14
    ) -> AdjacentPlacement {
        let rightX = anchorFrame.maxX + gap
        let leftX = anchorFrame.minX - gap - windowSize.width

        let rightFits = rightX + windowSize.width <= visibleFrame.maxX - edgePadding
        let leftFits = leftX >= visibleFrame.minX + edgePadding

        let x: CGFloat
        let side: RelativeSide
        if rightFits {
            x = rightX
            side = .rightOfAnchor
        } else if leftFits {
            x = leftX
            side = .leftOfAnchor
        } else {
            // Compact screen where both windows exceed display width: sit flush on
            // the side with more remaining space so overlap is minimized.
            let spaceRight = visibleFrame.maxX - anchorFrame.maxX
            let spaceLeft = anchorFrame.minX - visibleFrame.minX
            if spaceRight >= spaceLeft {
                x = max(visibleFrame.minX + edgePadding, visibleFrame.maxX - windowSize.width - edgePadding)
                side = .rightOfAnchor
            } else {
                x = visibleFrame.minX + edgePadding
                side = .leftOfAnchor
            }
        }

        // Top-align with System Settings so the draggable icon sits right across
        // from the Privacy & Security list rather than floating off vertically.
        let idealY = anchorFrame.maxY - windowSize.height
        let minY = visibleFrame.minY + edgePadding
        let maxY = max(minY, visibleFrame.maxY - windowSize.height - edgePadding)
        let y = min(max(idealY, minY), maxY)

        return AdjacentPlacement(origin: CGPoint(x: x, y: y), side: side)
    }

    /// Resizes a window in place around its current midpoint (used when morphing
    /// a single onboarding window between Welcome, Host Setup, and Slack Setup),
    /// clamping safely inside `visibleFrame` so it never jumps to a screen edge.
    public static func centeredResizeFrame(
        currentFrame: CGRect,
        targetSize: CGSize,
        visibleFrame: CGRect,
        edgePadding: CGFloat = 16
    ) -> CGRect {
        let idealX = currentFrame.midX - targetSize.width / 2
        let idealY = currentFrame.midY - targetSize.height / 2
        let minX = visibleFrame.minX + edgePadding
        let maxX = max(minX, visibleFrame.maxX - targetSize.width - edgePadding)
        let minY = visibleFrame.minY + edgePadding
        let maxY = max(minY, visibleFrame.maxY - targetSize.height - edgePadding)
        let x = min(max(idealX, minX), maxX)
        let y = min(max(idealY, minY), maxY)
        return CGRect(origin: CGPoint(x: x, y: y), size: targetSize)
    }

    /// Fallback placement when no anchor window is available yet (e.g. System Settings
    /// timed out): docks cleanly on the right edge of the active display.
    public static func rightDockedOrigin(
        windowSize: CGSize,
        visibleFrame: CGRect,
        margin: CGFloat = 28
    ) -> CGPoint {
        let minPadding: CGFloat = 16
        let x = max(visibleFrame.minX + minPadding, visibleFrame.maxX - windowSize.width - margin)
        let idealY = visibleFrame.midY - windowSize.height / 2 + 12
        let minY = visibleFrame.minY + minPadding
        let maxY = max(minY, visibleFrame.maxY - windowSize.height - minPadding)
        let y = min(max(idealY, minY), maxY)
        return CGPoint(x: x, y: y)
    }
}
