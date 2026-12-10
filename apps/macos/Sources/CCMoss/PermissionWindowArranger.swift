import AppKit
import MossKit

/// Arranges our current window cleanly on the right edge of the active display
/// before opening macOS System Settings or a browser URL on the left/center,
/// so drag-and-drop permission grants and Slack setup happen side by side.
@MainActor
enum PermissionWindowArranger {
    static func tileToRight(_ window: NSWindow?) {
        guard let target = window?.sheetParent ?? window else { return }
        guard target.styleMask.contains(.titled) else { return }
        guard let screen = target.screen ?? NSScreen.main ?? NSScreen.screens.first else { return }
        let origin = PermissionWindowLayout.rightDockedOrigin(
            windowSize: target.frame.size,
            visibleFrame: screen.visibleFrame
        )
        let frame = NSRect(origin: origin, size: target.frame.size)
        guard abs(target.frame.origin.x - frame.origin.x) > 1
            || abs(target.frame.origin.y - frame.origin.y) > 1 else { return }
        target.setFrame(frame, display: true, animate: true)
    }

    static func openSettingsBesideCurrentWindow(url: URL, preferredWindow: NSWindow? = nil) {
        let candidate = preferredWindow ?? NSApp.keyWindow ?? NSApp.mainWindow
        tileToRight(candidate)
        NSWorkspace.shared.open(url)
    }

    static func openURLBesideWindow(_ url: URL, window: NSWindow?) {
        tileToRight(window ?? NSApp.keyWindow ?? NSApp.mainWindow)
        NSWorkspace.shared.open(url)
    }
}
