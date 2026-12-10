import CoreGraphics

/// Pure window placement math for positioning helper windows along the right
/// edge of the active display so macOS System Settings or a browser opening
/// on the left/center sits cleanly side by side without overlapping.
public enum PermissionWindowLayout: Sendable {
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
