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

/// Tactile drag-to-System-Settings stage showing the coral `cc-moss` app icon
/// on an elevated pedestal with a subtle leftward drag cue, exporting a
/// standard `public.file-url` via `.onDrag`.
struct DraggablePermissionTargetView: View {
    enum Style {
        /// Hero Drag Stage for Settings › Permissions and Host Mode setup.
        case card
        /// Sleek compact stage for Welcome Step 5 and Step 6 (760×560 frame).
        case compact
    }

    let target: PermissionDragTarget
    var style: Style = .card
    /// Optional action rendered directly inside Step 1 of the `.card` guide.
    var onOpenSettings: (() -> Void)? = nil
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
            switch style {
            case .card:
                heroCardStage(for: url)
            case .compact:
                compactStage(for: url)
            }
        }
    }

    // MARK: - Hero Drag Stage (.card)

    private func heroCardStage(for url: URL) -> some View {
        let stageShape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        let stageFill = scheme == .dark ? Color.white.opacity(0.045) : Color.black.opacity(0.028)

        return HStack(alignment: .center, spacing: 14) {
            // Left focal pedestal: draggable coral app icon + leftward drag cue.
            HStack(spacing: 6) {
                DragCueHint(hovering: hovering, compact: false)

                VStack(spacing: 5) {
                    ZStack {
                        RoundedRectangle(cornerRadius: 14, style: .continuous)
                            .fill(Theme.raised(scheme))
                            .shadow(
                                color: .black.opacity(scheme == .dark ? (hovering ? 0.48 : 0.30) : (hovering ? 0.14 : 0.08)),
                                radius: hovering ? 10 : 5,
                                y: hovering ? 4 : 2
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: 14, style: .continuous)
                                    .strokeBorder(
                                        hovering ? Theme.brand.opacity(0.62) : Theme.hairline(scheme),
                                        lineWidth: hovering ? 1.5 : 0.75
                                    )
                            )

                        targetIcon(for: url, size: 48)
                            .accessibilityHidden(true)
                    }
                    .frame(width: 62, height: 62)
                    .scaleEffect(hovering && !reduceMotion ? 1.04 : 1.0)
                    .animation(reduceMotion ? nil : .spring(response: 0.26, dampingFraction: 0.76), value: hovering)

                    Text(target.displayName())
                        .font(.system(size: 10.5, weight: .semibold))
                        .foregroundStyle(hovering ? AnyShapeStyle(Theme.brand) : AnyShapeStyle(.secondary))
                        .lineLimit(1)
                }
            }
            .padding(.leading, 2)
            .contentShape(Rectangle())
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

            // Right side: clean numbered 2-step guide.
            VStack(alignment: .leading, spacing: 9) {
                HStack(alignment: .top, spacing: 8) {
                    stepBadge(1, highlighted: false)
                        .padding(.top, 0.5)
                    VStack(alignment: .leading, spacing: 6) {
                        Text(L.t(
                            "Open System Settings (windows arrange side by side)",
                            "打开系统设置（窗口会自动并排）"
                        ))
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(.primary)
                        .fixedSize(horizontal: false, vertical: true)

                        if let onOpenSettings {
                            SoftButton(
                                title: L.t("Open System Settings", "打开系统设置"),
                                icon: Icons.open,
                                prominent: true,
                                action: onOpenSettings
                            )
                        }
                    }
                }

                HStack(alignment: .top, spacing: 8) {
                    stepBadge(2, highlighted: hovering)
                        .padding(.top, 0.5)
                    Text(L.t(
                        "Drag the icon into the list and turn the switch on",
                        "按住左侧图标，拖进列表并打开开关"
                    ))
                    .font(.system(size: 12))
                    .foregroundStyle(hovering ? AnyShapeStyle(.primary) : AnyShapeStyle(.secondary))
                    .fixedSize(horizontal: false, vertical: true)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 13)
        .padding(.vertical, 12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(stageShape.fill(stageFill))
        .overlay(
            stageShape.strokeBorder(
                hovering ? Theme.brand.opacity(0.38) : Theme.hairline(scheme),
                lineWidth: hovering ? 1 : 0.75
            )
        )
    }

    private func stepBadge(_ number: Int, highlighted: Bool) -> some View {
        ZStack {
            Circle()
                .fill(highlighted
                      ? Theme.brand.opacity(scheme == .dark ? 0.26 : 0.16)
                      : Color.primary.opacity(scheme == .dark ? 0.09 : 0.065))
            Text("\(number)")
                .font(.system(size: 10.5, weight: .semibold, design: .rounded))
                .monospacedDigit()
                .foregroundStyle(highlighted ? AnyShapeStyle(Theme.brand) : AnyShapeStyle(.secondary))
        }
        .frame(width: 19, height: 19)
        .accessibilityHidden(true)
    }

    // MARK: - Sleek Compact Stage (.compact — Welcome Steps 5 & 6)

    private func compactStage(for url: URL) -> some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        let restingFill = scheme == .dark ? Color.white.opacity(0.05) : Color.black.opacity(0.032)

        return HStack(alignment: .center, spacing: 9) {
            HStack(spacing: 4) {
                DragCueHint(hovering: hovering, compact: true)

                ZStack {
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill(Theme.raised(scheme))
                        .shadow(
                            color: .black.opacity(scheme == .dark ? (hovering ? 0.42 : 0.25) : (hovering ? 0.13 : 0.07)),
                            radius: hovering ? 6 : 3,
                            y: hovering ? 2.5 : 1
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 10, style: .continuous)
                                .strokeBorder(
                                    hovering ? Theme.brand.opacity(0.58) : Theme.hairline(scheme),
                                    lineWidth: hovering ? 1.25 : 0.5
                                )
                        )
                    targetIcon(for: url, size: 36)
                        .accessibilityHidden(true)
                }
                .frame(width: 42, height: 42)
                .scaleEffect(hovering && !reduceMotion ? 1.04 : 1.0)
                .animation(reduceMotion ? nil : .spring(response: 0.24, dampingFraction: 0.78), value: hovering)
            }

            VStack(alignment: .leading, spacing: 2) {
                Text(target.displayName())
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(.primary)
                    .lineLimit(1)
                Text(L.t(
                    "Drag icon into System Settings and turn it on",
                    "按住图标拖进左侧系统设置并打开开关"
                ))
                .font(.system(size: 10.5))
                .foregroundStyle(hovering ? AnyShapeStyle(.secondary) : AnyShapeStyle(Theme.caption))
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 6)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(shape.fill(hovering ? Theme.selection(scheme) : restingFill))
        .overlay(
            shape.strokeBorder(
                hovering ? Theme.brand.opacity(0.48) : Theme.hairline(scheme),
                lineWidth: hovering ? 1 : 0.75
            )
        )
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

    // MARK: - Drag Preview & Fallback

    private func dragPreview(for url: URL) -> some View {
        VStack(spacing: 6) {
            targetIcon(for: url, size: 52)
            Text(target.displayName())
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(.primary)
                .lineLimit(1)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .background(
            RoundedRectangle(cornerRadius: 13, style: .continuous)
                .fill(Theme.raised(scheme))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 13, style: .continuous)
                .strokeBorder(Theme.brand.opacity(0.50), lineWidth: 1)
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

/// Subtle leftward chevron motion cue pointing toward macOS System Settings on
/// the left. Uses pure SwiftUI `.animation` (zero background `Timer`s), pauses
/// cleanly on hover, and stays static when Reduce Motion is enabled.
private struct DragCueHint: View {
    let hovering: Bool
    let compact: Bool
    @State private var gliding = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var shouldAnimate: Bool {
        !reduceMotion && !hovering
    }

    var body: some View {
        HStack(spacing: compact ? -2.5 : -2) {
            Image(systemName: "chevron.left")
                .font(.system(size: compact ? 8.5 : 9.5, weight: .bold))
                .opacity(hovering ? 0.95 : (gliding ? 0.92 : 0.34))
            Image(systemName: "chevron.left")
                .font(.system(size: compact ? 8.5 : 9.5, weight: .bold))
                .opacity(hovering ? 0.55 : (gliding ? 0.40 : 0.78))
        }
        .foregroundStyle(Theme.brand.opacity(hovering ? 1.0 : 0.85))
        .offset(x: shouldAnimate && gliding ? (compact ? -3.5 : -4.5) : 0)
        .frame(width: compact ? 13 : 16)
        .onAppear { syncAnimation() }
        .onDisappear { gliding = false }
        .onChange(of: shouldAnimate) { _, _ in syncAnimation() }
        .accessibilityHidden(true)
    }

    private func syncAnimation() {
        if shouldAnimate {
            withAnimation(.easeInOut(duration: 2.2).repeatForever(autoreverses: true)) {
                gliding = true
            }
        } else {
            withAnimation(.easeOut(duration: 0.16)) {
                gliding = false
            }
        }
    }
}

/// Coral `#FF5A36 → #DF4222` rounded-square app icon with crisp white `∞`
/// Continuum glyph matching the real `cc-moss.app` icon for demo/fallback views.
private struct StaticAppIconBadge: View {
    let size: CGFloat

    private static let coralTop = Color(red: 0xFF / 255.0, green: 0x5A / 255.0, blue: 0x36 / 255.0)
    private static let coralBottom = Color(red: 0xDF / 255.0, green: 0x42 / 255.0, blue: 0x22 / 255.0)

    var body: some View {
        let radius = size * 0.225
        ZStack {
            RoundedRectangle(cornerRadius: radius, style: .continuous)
                .fill(LinearGradient(
                    colors: [Self.coralTop, Self.coralBottom],
                    startPoint: .top,
                    endPoint: .bottom
                ))
                .overlay(
                    RoundedRectangle(cornerRadius: radius, style: .continuous)
                        .strokeBorder(
                            LinearGradient(
                                colors: [Color.white.opacity(0.28), Color.white.opacity(0.06)],
                                startPoint: .top,
                                endPoint: .bottom
                            ),
                            lineWidth: 0.75
                        )
                )

            Continuum(phase: 0.25)
                .stroke(style: StrokeStyle(lineWidth: max(2.0, size * 0.095), lineCap: .round, lineJoin: .round))
                .foregroundStyle(.white)
                .shadow(color: .black.opacity(0.14), radius: 1, y: 0.5)
                .frame(width: size * 0.70, height: size * 0.70)
        }
        .frame(width: size, height: size)
    }
}
