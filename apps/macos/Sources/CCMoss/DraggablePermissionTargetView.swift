import AppKit
import MossKit
import SwiftUI
import UniformTypeIdentifiers

private struct DemoPermissionDragTargetsKey: EnvironmentKey {
    static let defaultValue: [PermissionDragTarget.Kind: PermissionDragTarget] = [:]
}

extension EnvironmentValues {
    /// Synthetic draggable targets injected exclusively by off-screen screenshot
    /// renderers (`Render.swift` / `WelcomeSheets.swift`) where the binary is not
    /// launched from a packaged `.app` bundle. Empty in normal app execution.
    var demoPermissionDragTargets: [PermissionDragTarget.Kind: PermissionDragTarget] {
        get { self[DemoPermissionDragTargetsKey.self] }
        set { self[DemoPermissionDragTargetsKey.self] = newValue }
    }
}

/// Lightweight main-actor cache for resolved drag targets and file icons so
/// hover animations and 2 s permission polls never repeat filesystem `stat`
/// or `NSWorkspace.icon(forFile:)` on every SwiftUI body evaluation.
@MainActor
enum PermissionDragCache {
    private struct ResolveKey: Hashable {
        let kind: PermissionDragTarget.Kind
        let bundlePath: String?
        let cliPath: String?
    }

    private struct IconEntry {
        let image: NSImage?
    }

    private static var targets: [ResolveKey: PermissionDragTarget] = [:]
    private static var icons: [String: IconEntry] = [:]

    static func resolve(
        for kind: PermissionDragTarget.Kind,
        bundleURL: URL?,
        cliPath: String?
    ) -> PermissionDragTarget {
        let key = ResolveKey(kind: kind, bundlePath: bundleURL?.path, cliPath: cliPath)
        if let cached = targets[key] { return cached }
        let resolved = PermissionDragTarget.resolve(for: kind, bundleURL: bundleURL, cliPath: cliPath)
        if resolved.availability != .unavailable {
            targets[key] = resolved
        }
        return resolved
    }

    static func icon(for url: URL, isAppBundleTarget: Bool) -> NSImage? {
        let key = "\(isAppBundleTarget ? "app" : "cli"):\(url.path)"
        if let cached = icons[key] { return cached.image }
        let image: NSImage?
        if FileManager.default.fileExists(atPath: url.path) {
            image = NSWorkspace.shared.icon(forFile: url.path)
        } else if isAppBundleTarget {
            image = nil
        } else {
            image = NSWorkspace.shared.icon(for: .unixExecutable)
        }
        icons[key] = IconEntry(image: image)
        return image
    }
}

/// Reusable drag-to-System-Settings tray showing a high-resolution icon for
/// `cc-moss.app` (Accessibility) or the canonical daemon executable (Full Disk
/// Access), exporting a standard `public.file-url` via `.onDrag`.
struct DraggablePermissionTargetView: View {
    enum Style {
        /// Standard tray embedded beneath a `PermissionRow` in Settings.
        case card
        /// Tight single-strip tray (≤ 40 pt tall) for Welcome & Host setup sheet.
        case compact
    }

    let target: PermissionDragTarget
    var style: Style = .card
    var fallbackTitle: String? = nil
    var fallbackAction: (() -> Void)? = nil

    @State private var hovering = false
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        switch target.availability {
        case .unsupported:
            EmptyView()
        case .unavailable:
            if let fallbackAction {
                unavailableFallback(action: fallbackAction)
            } else {
                EmptyView()
            }
        case let .draggable(url):
            draggableTray(for: url)
        }
    }

    private func draggableTray(for url: URL) -> some View {
        let shape = RoundedRectangle(cornerRadius: 9, style: .continuous)
        let restingFill = scheme == .dark ? Color.white.opacity(0.055) : Color.black.opacity(0.035)
        let compact = style == .compact
        let iconSize: CGFloat = compact ? 22 : 28

        return HStack(spacing: compact ? 8 : 10) {
            GripDots(compact: compact, hovering: hovering)
                .accessibilityHidden(true)

            targetIcon(for: url, size: iconSize)
                .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: compact ? 1 : 1.5) {
                Text(target.displayName())
                    .font(.system(size: compact ? 11.5 : 12.5, weight: .semibold))
                    .foregroundStyle(.primary)
                    .lineLimit(1)
                Text(target.dragInstruction(compact: compact))
                    .font(.system(size: compact ? 10.5 : 11.5))
                    .foregroundStyle(Theme.caption)
                    .lineLimit(1)
            }

            Spacer(minLength: compact ? 6 : 8)

            Image(systemName: Icons.open)
                .font(.system(size: compact ? 10.5 : 11.5, weight: .medium))
                .foregroundStyle(hovering ? AnyShapeStyle(Theme.brand) : AnyShapeStyle(.tertiary))
                .accessibilityHidden(true)
        }
        .padding(.horizontal, compact ? 9 : 10)
        .padding(.vertical, compact ? 5 : 8)
        .frame(
            maxWidth: .infinity,
            minHeight: compact ? 34 : 44,
            maxHeight: compact ? 38 : nil,
            alignment: .leading
        )
        .background(shape.fill(hovering ? Theme.selection(scheme) : restingFill))
        .overlay {
            if hovering {
                shape.strokeBorder(Theme.brand.opacity(0.45), lineWidth: 1)
            } else {
                shape.strokeBorder(Theme.hairline(scheme), style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
            }
        }
        .contentShape(shape)
        .cursor(.openHand)
        .delayedHover(HoverTiming.control, animation: reduceMotion ? nil : .easeOut(duration: 0.14)) { inside in
            hovering = inside
        }
        .onDrag {
            target.makeItemProvider() ?? NSItemProvider()
        } preview: {
            dragPreview(for: url)
        }
        .tip(Grouping.tilde(url.path, home: NSHomeDirectory()))
        .accessibilityElement(children: .combine)
        .accessibilityLabel(target.displayName())
        .accessibilityHint(target.accessibilityHint())
    }

    private func dragPreview(for url: URL) -> some View {
        HStack(spacing: 8) {
            targetIcon(for: url, size: 26)
            Text(target.displayName())
                .font(.system(size: 12.5, weight: .semibold))
                .foregroundStyle(.primary)
                .lineLimit(1)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .background(
            RoundedRectangle(cornerRadius: 9, style: .continuous)
                .fill(Theme.raised(scheme))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 9, style: .continuous)
                .strokeBorder(Theme.brand.opacity(0.45), lineWidth: 1)
        )
    }

    private func unavailableFallback(action: @escaping () -> Void) -> some View {
        let compact = style == .compact
        return HStack(spacing: 10) {
            Text(target.fallbackInstruction())
                .font(.system(size: compact ? 11 : 11.5))
                .foregroundStyle(Theme.caption)
                .lineLimit(1)
            Spacer(minLength: 6)
            SoftButton(
                title: fallbackTitle ?? L.t("Open Settings", "打开系统设置"),
                icon: Icons.settings,
                action: action
            )
        }
        .padding(.horizontal, compact ? 9 : 10)
        .padding(.vertical, compact ? 6 : 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 9, style: .continuous)
                .fill(scheme == .dark ? Color.white.opacity(0.04) : Color.black.opacity(0.025))
        )
    }

    @ViewBuilder
    private func targetIcon(for url: URL, size: CGFloat) -> some View {
        if let image = PermissionDragCache.icon(for: url, isAppBundleTarget: target.isAppBundleTarget) {
            Image(nsImage: image)
                .resizable()
                .interpolation(.high)
                .aspectRatio(contentMode: .fit)
                .frame(width: size, height: size)
        } else {
            StaticAppIconBadge(size: size)
        }
    }
}

/// 2×3 drag grip dots matching macOS drag handle affordances.
private struct GripDots: View {
    let compact: Bool
    let hovering: Bool

    var body: some View {
        let dot: CGFloat = compact ? 1.8 : 2.1
        let gap: CGFloat = compact ? 2.0 : 2.3
        let color = Color.secondary.opacity(hovering ? 0.78 : 0.42)
        VStack(spacing: gap) {
            ForEach(0..<3, id: \.self) { _ in
                HStack(spacing: gap) {
                    Circle().fill(color).frame(width: dot, height: dot)
                    Circle().fill(color).frame(width: dot, height: dot)
                }
            }
        }
        .frame(width: dot * 2 + gap, height: dot * 3 + gap * 2)
    }
}

/// Static Continuum app-icon tile used only for synthetic demo overrides when
/// `/Applications/cc-moss.app` is not present on disk during off-screen renders.
private struct StaticAppIconBadge: View {
    let size: CGFloat

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: size * 0.225, style: .continuous)
                .fill(LinearGradient(
                    colors: [Color(red: 0.16, green: 0.17, blue: 0.19), Color(red: 0.07, green: 0.07, blue: 0.09)],
                    startPoint: .top,
                    endPoint: .bottom
                ))
                .overlay(
                    RoundedRectangle(cornerRadius: size * 0.225, style: .continuous)
                        .strokeBorder(Color.white.opacity(0.10), lineWidth: 0.5)
                )
            Continuum(phase: 0.25)
                .stroke(style: StrokeStyle(lineWidth: max(1.6, size * 0.085), lineCap: .round, lineJoin: .round))
                .foregroundStyle(Theme.brand)
                .frame(width: size * 0.72, height: size * 0.72)
        }
        .frame(width: size, height: size)
    }
}
