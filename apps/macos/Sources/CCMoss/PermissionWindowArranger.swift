import AppKit
import CoreGraphics
import MossKit
import Observation

/// Live docking telemetry shared between `PermissionWindowArranger` and permission
/// drag views so the animated drag-guide arrow dynamically points toward System
/// Settings (`←` when Settings is on the left, `→` when on the right) and reflects
/// whether System Settings is currently snapped side by side.
@MainActor @Observable
final class PermissionDockState {
    static let shared = PermissionDockState()

    var side: PermissionWindowLayout.RelativeSide = .rightOfAnchor
    var settingsAdjacent = false
}

/// Locates macOS System Settings on screen via `CGWindowListCopyWindowInfo` (no
/// Accessibility or Screen Recording permission required) and smoothly snaps our
/// helper window directly beside it (`16 pt` gap) so drag-and-drop permission
/// grants require a short, unmistakable drag across a narrow seam.
@MainActor
enum PermissionWindowArranger {
    private static let systemSettingsBundleID = "com.apple.systempreferences"
    private static var snapTask: Task<Void, Never>?

    static func tileToRight(_ window: NSWindow?) {
        guard let target = resolveMovableWindow(window) else { return }
        guard let screen = target.screen ?? NSScreen.main ?? NSScreen.screens.first else { return }
        let origin = PermissionWindowLayout.rightDockedOrigin(
            windowSize: target.frame.size,
            visibleFrame: screen.visibleFrame
        )
        move(target, to: origin)
    }

    /// Opens a macOS System Settings deep link and watches for the System Settings
    /// window to appear on screen, then snaps our helper window `16 pt` right beside
    /// it (and updates `PermissionDockState` so the drag arrow points straight at it).
    static func openSettingsBesideCurrentWindow(url: URL, preferredWindow: NSWindow? = nil) {
        let target = resolveMovableWindow(preferredWindow ?? NSApp.keyWindow ?? NSApp.mainWindow)
        NSWorkspace.shared.open(url)

        guard let target else { return }
        snapTask?.cancel()
        snapTask = Task { @MainActor in
            // If System Settings is already on screen, snap immediately; otherwise poll
            // briefly while macOS brings up the requested Privacy & Security pane.
            var snapped = false
            for attempt in 0..<24 {
                guard !Task.isCancelled else { return }
                if let settingsRect = findSystemSettingsFrame() {
                    snap(target, beside: settingsRect)
                    snapped = true
                    // One follow-up pass after System Settings finishes resizing its pane.
                    if attempt < 18 {
                        try? await Task.sleep(for: .milliseconds(350))
                        if !Task.isCancelled, let settledRect = findSystemSettingsFrame() {
                            snap(target, beside: settledRect)
                        }
                    }
                    return
                }
                if attempt == 2 && !snapped {
                    // Immediate sensible position while waiting on a cold System Settings launch.
                    tileToRight(target)
                }
                try? await Task.sleep(for: .milliseconds(120))
            }
            if !snapped {
                PermissionDockState.shared.settingsAdjacent = false
                tileToRight(target)
            }
        }
    }

    /// Opens an external setup URL (e.g. Slack Apps in the user's browser)
    /// without yanking or teleporting the current onboarding window away from
    /// where the user placed it.
    static func openURLWithoutMovingWindow(_ url: URL) {
        NSWorkspace.shared.open(url)
    }

    /// Resizes a window smoothly around its current center point (clamped inside
    /// the active display's visible frame) for single-window wizard transitions.
    static func resizeCentered(_ window: NSWindow?, to targetSize: CGSize, animated: Bool = true) {
        guard let target = resolveMovableWindow(window) else { return }
        guard let screen = target.screen ?? NSScreen.main ?? NSScreen.screens.first else { return }
        let frame = PermissionWindowLayout.centeredResizeFrame(
            currentFrame: target.frame,
            targetSize: targetSize,
            visibleFrame: screen.visibleFrame
        )
        // Ensure NSHostingView's min/max content size constraints never clamp programmatic
        // single-window transitions (e.g., 500×630 Host Setup → 560×656 Slack Setup).
        target.contentMinSize = NSSize(width: min(frame.width, 320), height: min(frame.height, 320))
        target.contentMaxSize = NSSize(width: max(frame.width, 2000), height: max(frame.height, 2000))
        guard abs(target.frame.width - frame.width) > 0.5
            || abs(target.frame.height - frame.height) > 0.5
            || abs(target.frame.origin.x - frame.origin.x) > 1
            || abs(target.frame.origin.y - frame.origin.y) > 1 else { return }
        target.setFrame(frame, display: true, animate: animated)
    }

    static func resetDockState() {
        snapTask?.cancel()
        snapTask = nil
        PermissionDockState.shared.settingsAdjacent = false
        PermissionDockState.shared.side = .rightOfAnchor
    }

    // MARK: - Private Helpers

    private static func resolveMovableWindow(_ window: NSWindow?) -> NSWindow? {
        guard let target = window?.sheetParent ?? window else { return nil }
        guard target.styleMask.contains(.titled) else { return nil }
        return target
    }

    private static func snap(_ target: NSWindow, beside anchorFrame: CGRect) {
        let screen = NSScreen.screens.first { $0.frame.intersects(anchorFrame) }
            ?? target.screen
            ?? NSScreen.main
            ?? NSScreen.screens.first
        guard let screen else { return }

        let placement = PermissionWindowLayout.adjacentToAnchor(
            windowSize: target.frame.size,
            anchorFrame: anchorFrame,
            visibleFrame: screen.visibleFrame,
            gap: 16
        )
        PermissionDockState.shared.side = placement.side
        PermissionDockState.shared.settingsAdjacent = true
        move(target, to: placement.origin)
        // Keep our compact drag window visible above Welcome/other apps without
        // stealing key focus away from System Settings.
        target.orderFrontRegardless()
    }

    private static func move(_ target: NSWindow, to origin: CGPoint) {
        let frame = NSRect(origin: origin, size: target.frame.size)
        guard abs(target.frame.origin.x - frame.origin.x) > 1
            || abs(target.frame.origin.y - frame.origin.y) > 1 else { return }
        target.setFrame(frame, display: true, animate: true)
    }

    /// Reads the frontmost normal-layer (`layer == 0`) System Settings window bounds
    /// in AppKit screen coordinates. Uses only `kCGWindowOwnerPID` and `kCGWindowBounds`,
    /// both of which macOS WindowServer provides without any TCC permission.
    private static func findSystemSettingsFrame() -> CGRect? {
        let pids = Set(
            NSRunningApplication
                .runningApplications(withBundleIdentifier: systemSettingsBundleID)
                .map(\.processIdentifier)
        )
        guard !pids.isEmpty else { return nil }
        guard let primaryHeight = primaryScreenHeight() else { return nil }
        guard let list = CGWindowListCopyWindowInfo(
            [.optionOnScreenOnly, .excludeDesktopElements],
            kCGNullWindowID
        ) as? [[String: Any]] else {
            return nil
        }

        for entry in list {
            guard let pid = entry[kCGWindowOwnerPID as String] as? Int32, pids.contains(pid) else {
                continue
            }
            let layer = entry[kCGWindowLayer as String] as? Int ?? -1
            guard layer == 0 else { continue }
            guard let boundsDict = entry[kCGWindowBounds as String] as? NSDictionary else { continue }
            var cgRect = CGRect.zero
            guard CGRectMakeWithDictionaryRepresentation(boundsDict, &cgRect) else { continue }
            // Ignore tiny transient popovers/tooltips; match the main Settings window.
            guard cgRect.width >= 360, cgRect.height >= 320 else { continue }
            return PermissionWindowLayout.appKitRect(
                fromQuartz: cgRect,
                primaryScreenHeight: primaryHeight
            )
        }
        return nil
    }

    private static func primaryScreenHeight() -> CGFloat? {
        if let primary = NSScreen.screens.first(where: { abs($0.frame.origin.x) < 1 && abs($0.frame.origin.y) < 1 }) {
            return primary.frame.height
        }
        return NSScreen.screens.first?.frame.height ?? NSScreen.main?.frame.height
    }
}
