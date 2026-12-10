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

/// Tactile drag-to-System-Settings stage with a clear animated directional arrow
/// pointing toward the adjacent System Settings list, exporting a standard
/// `public.file-url` via `.onDrag`.
struct DraggablePermissionTargetView: View {
    enum Style {
        /// Spacious centered drag theatre for the standalone Host Mode setup window.
        case hero
        /// Horizontal guided card for Settings › Permissions.
        case card
        /// Sleek compact stage for Welcome Step 5 and Step 6 (760×560 frame).
        case compact
    }

    let target: PermissionDragTarget
    var style: Style = .card
    /// Relative side of our window vs System Settings (`rightOfAnchor` => arrow points LEFT).
    var dockSide: PermissionWindowLayout.RelativeSide = .rightOfAnchor
    /// True once System Settings is confirmed open & snapped right beside this window.
    var settingsAdjacent: Bool = false
    /// Optional action rendered inside `.card` when the parent delegates Settings launch.
    var onOpenSettings: (() -> Void)? = nil
    var fallbackTitle: String? = nil
    var fallbackAction: (() -> Void)? = nil

    @State private var hovering = false
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var pointsLeft: Bool {
        dockSide == .rightOfAnchor
    }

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
            case .hero:
                heroTheatreStage(for: url)
            case .card:
                cardStage(for: url)
            case .compact:
                compactStage(for: url)
            }
        }
    }

    // MARK: - 1. Hero Drag Theatre (.hero — Focused Host Mode Setup Window)

    private func heroTheatreStage(for url: URL) -> some View {
        let stageShape = RoundedRectangle(cornerRadius: 14, style: .continuous)
        let stageFill = scheme == .dark ? Color.white.opacity(0.04) : Color.black.opacity(0.025)

        return VStack(spacing: 14) {
            // Spatial mini-diagram: System Settings list ◀━━━ animated arrow ━━━ [cc-moss icon]
            HStack(alignment: .center, spacing: 14) {
                if pointsLeft {
                    miniSettingsDropZone(highlighted: hovering || settingsAdjacent)
                    AnimatedDragArrowTrack(
                        pointsLeft: true,
                        hovering: hovering,
                        emphasized: settingsAdjacent,
                        width: 78
                    )
                    draggableHeroIcon(for: url)
                } else {
                    draggableHeroIcon(for: url)
                    AnimatedDragArrowTrack(
                        pointsLeft: false,
                        hovering: hovering,
                        emphasized: settingsAdjacent,
                        width: 78
                    )
                    miniSettingsDropZone(highlighted: hovering || settingsAdjacent)
                }
            }
            .frame(maxWidth: .infinity)
            .padding(.top, 4)

            // Crisp single-line directional instruction.
            HStack(spacing: 6) {
                Image(systemName: pointsLeft ? "hand.draw.fill" : "hand.draw.fill")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(Theme.brand)
                    .accessibilityHidden(true)
                Text(
                    pointsLeft
                        ? L.t("Drag cc-moss into System Settings on the left, then turn it on.",
                              "按住 cc-moss 图标拖进左侧系统设置列表，并打开开关。")
                        : L.t("Drag cc-moss into System Settings on the right, then turn it on.",
                              "按住 cc-moss 图标拖进右侧系统设置列表，并打开开关。")
                )
                .font(.system(size: 12))
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 16)
        .frame(maxWidth: .infinity)
        .background(stageShape.fill(stageFill))
        .overlay(
            stageShape.strokeBorder(
                hovering ? Theme.brand.opacity(0.45) : Theme.hairline(scheme),
                lineWidth: hovering ? 1.25 : 0.75
            )
        )
    }

    private func draggableHeroIcon(for url: URL) -> some View {
        VStack(spacing: 6) {
            targetIcon(for: url, size: 60)
                .padding(4)
                .background(
                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                        .fill(hovering ? Theme.brand.opacity(scheme == .dark ? 0.16 : 0.09) : .clear)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                        .strokeBorder(
                            hovering ? Theme.brand.opacity(0.75) : Theme.brand.opacity(0.28),
                            style: StrokeStyle(lineWidth: hovering ? 1.75 : 1, dash: hovering ? [] : [4, 3])
                        )
                )
                .shadow(
                    color: .black.opacity(scheme == .dark ? (hovering ? 0.48 : 0.28) : (hovering ? 0.22 : 0.11)),
                    radius: hovering ? 10 : 4,
                    y: hovering ? 4 : 2
                )
                .scaleEffect(hovering && !reduceMotion ? 1.07 : 1.0)
                .animation(reduceMotion ? nil : .spring(response: 0.24, dampingFraction: 0.72), value: hovering)

            Text(target.displayName())
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundStyle(hovering ? AnyShapeStyle(Theme.brand) : AnyShapeStyle(.primary))
                .lineLimit(1)
        }
        .frame(width: 96)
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
    }

    /// Miniature visual cue representing the macOS System Settings Privacy list
    /// with a toggle switch so users immediately recognize where to drop the icon.
    private func miniSettingsDropZone(highlighted: Bool) -> some View {
        let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        return VStack(spacing: 6) {
            VStack(spacing: 6) {
                HStack(spacing: 5) {
                    RoundedRectangle(cornerRadius: 3.5, style: .continuous)
                        .fill(Theme.brand.opacity(highlighted ? 0.85 : 0.55))
                        .frame(width: 14, height: 14)
                        .overlay(
                            Continuum(phase: 0.25)
                                .stroke(style: StrokeStyle(lineWidth: 1.3, lineCap: .round, lineJoin: .round))
                                .foregroundStyle(.white)
                                .frame(width: 10, height: 10)
                        )
                    RoundedRectangle(cornerRadius: 2)
                        .fill(Color.primary.opacity(scheme == .dark ? 0.28 : 0.22))
                        .frame(width: 30, height: 5)
                    Spacer(minLength: 2)
                    // Mini macOS blue "on" toggle
                    Capsule()
                        .fill(Color.accentColor.opacity(highlighted ? 0.95 : 0.72))
                        .frame(width: 20, height: 11)
                        .overlay(alignment: .trailing) {
                            Circle()
                                .fill(.white)
                                .frame(width: 8.5, height: 8.5)
                                .padding(.trailing, 1.25)
                        }
                }
                .padding(.horizontal, 7)
                .padding(.vertical, 6)
                .background(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .fill(Theme.brand.opacity(scheme == .dark ? 0.12 : 0.08))
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .strokeBorder(
                            Theme.brand.opacity(highlighted ? 0.55 : 0.28),
                            style: StrokeStyle(lineWidth: 1, dash: [3, 2.5])
                        )
                )

                // Quiet placeholder second row
                HStack(spacing: 5) {
                    RoundedRectangle(cornerRadius: 3, style: .continuous)
                        .fill(Color.primary.opacity(0.10))
                        .frame(width: 12, height: 12)
                    RoundedRectangle(cornerRadius: 2)
                        .fill(Color.primary.opacity(0.10))
                        .frame(width: 26, height: 4)
                    Spacer(minLength: 2)
                    Capsule()
                        .fill(Color.primary.opacity(0.12))
                        .frame(width: 18, height: 9)
                }
                .padding(.horizontal, 7)
                .padding(.vertical, 3)
            }
            .padding(7)
            .frame(width: 112, height: 68)
            .background(shape.fill(Theme.raised(scheme).opacity(scheme == .dark ? 0.7 : 0.95)))
            .overlay(
                shape.strokeBorder(
                    highlighted ? Theme.brand.opacity(0.42) : Theme.hairline(scheme),
                    lineWidth: 1
                )
            )

            Text(L.t("System Settings", "系统设置列表"))
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(.secondary)
                .lineLimit(1)
        }
        .accessibilityHidden(true)
    }

    // MARK: - 2. Guided Card Stage (.card — Settings › Permissions)

    private func cardStage(for url: URL) -> some View {
        let stageShape = RoundedRectangle(cornerRadius: 11, style: .continuous)
        let stageFill = scheme == .dark ? Color.white.opacity(0.045) : Color.black.opacity(0.028)

        return HStack(alignment: .center, spacing: 12) {
            HStack(spacing: 8) {
                AnimatedDragArrowTrack(
                    pointsLeft: pointsLeft,
                    hovering: hovering,
                    emphasized: settingsAdjacent,
                    width: 44
                )

                targetIcon(for: url, size: 44)
                    .shadow(
                        color: .black.opacity(scheme == .dark ? (hovering ? 0.45 : 0.24) : (hovering ? 0.18 : 0.09)),
                        radius: hovering ? 7 : 3,
                        y: hovering ? 3 : 1
                    )
                    .scaleEffect(hovering && !reduceMotion ? 1.06 : 1.0)
                    .animation(reduceMotion ? nil : .spring(response: 0.24, dampingFraction: 0.76), value: hovering)
                    .accessibilityHidden(true)
            }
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

            VStack(alignment: .leading, spacing: 3) {
                Text(target.displayName())
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundStyle(hovering ? AnyShapeStyle(Theme.brand) : AnyShapeStyle(.primary))
                    .lineLimit(1)
                Text(L.t(
                    "Drag this icon into System Settings and turn it on.",
                    "按住图标拖进系统设置列表，并打开开关。"
                ))
                .font(.system(size: 11.5))
                .foregroundStyle(Theme.caption)
                .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            if let onOpenSettings {
                SoftButton(
                    title: L.t("Open Settings", "打开设置"),
                    icon: Icons.open,
                    prominent: true,
                    action: onOpenSettings
                )
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(stageShape.fill(stageFill))
        .overlay(
            stageShape.strokeBorder(
                hovering ? Theme.brand.opacity(0.42) : Theme.hairline(scheme),
                lineWidth: hovering ? 1 : 0.75
            )
        )
    }

    // MARK: - 3. Sleek Compact Stage (.compact — Welcome Steps 5 & 6)

    private func compactStage(for url: URL) -> some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        let restingFill = scheme == .dark ? Color.white.opacity(0.05) : Color.black.opacity(0.032)

        return HStack(alignment: .center, spacing: 9) {
            HStack(spacing: 5) {
                AnimatedDragArrowTrack(
                    pointsLeft: pointsLeft,
                    hovering: hovering,
                    emphasized: settingsAdjacent,
                    width: 30,
                    compact: true
                )

                targetIcon(for: url, size: 38)
                    .shadow(
                        color: .black.opacity(scheme == .dark ? (hovering ? 0.42 : 0.22) : (hovering ? 0.18 : 0.09)),
                        radius: hovering ? 5 : 2,
                        y: hovering ? 2 : 1
                    )
                    .scaleEffect(hovering && !reduceMotion ? 1.05 : 1.0)
                    .animation(reduceMotion ? nil : .spring(response: 0.24, dampingFraction: 0.78), value: hovering)
                    .accessibilityHidden(true)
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

/// Rex-inspired animated directional drag arrow: a crisp dashed trajectory rail
/// with a bold gliding arrow & trailing pulse sliding cleanly toward the adjacent
/// System Settings window. Driven by `TimelineView` only while mounted and active
/// (zero background `Timer`s), pauses cleanly on hover, and falls back to a crisp
/// static arrow when Reduce Motion is enabled.
private struct AnimatedDragArrowTrack: View {
    let pointsLeft: Bool
    let hovering: Bool
    let emphasized: Bool
    let width: CGFloat
    var compact: Bool = false

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var paused: Bool {
        reduceMotion || hovering
    }

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 30.0, paused: paused)) { context in
            let progress = phase(at: context.date)
            trackCanvas(progress: progress)
        }
        .frame(width: width, height: compact ? 22 : 34)
        .accessibilityHidden(true)
    }

    private func phase(at date: Date) -> Double {
        if paused { return 0.55 }
        let cycle = 1.9
        let raw = date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: cycle) / cycle
        // Smooth ease-in-out glide for the first 78% of the cycle, then gentle breath.
        let t = min(1.0, raw / 0.78)
        return t * t * (3.0 - 2.0 * t)
    }

    private func trackCanvas(progress: Double) -> some View {
        let travel = max(12, width - (compact ? 14 : 22))
        // Move from right (+travel/2) to left (-travel/2) when pointing left.
        let dir: CGFloat = pointsLeft ? -1 : 1
        let startX = -dir * (travel * 0.48)
        let currentX = startX + dir * CGFloat(progress) * travel
        let fadeIn = min(1.0, progress / 0.18)
        let fadeOut = progress > 0.82 ? max(0.0, (1.0 - progress) / 0.18) : 1.0
        let pulseAlpha = paused ? 1.0 : (0.28 + 0.72 * fadeIn * fadeOut)
        let tintOpacity = (hovering || emphasized) ? 1.0 : 0.88

        return ZStack {
            // Crisp dashed trajectory guide rail
            Path { path in
                let y: CGFloat = compact ? 11 : 17
                path.move(to: CGPoint(x: 6, y: y))
                path.addLine(to: CGPoint(x: width - 6, y: y))
            }
            .stroke(
                Theme.brand.opacity(emphasized ? 0.52 : 0.38),
                style: StrokeStyle(lineWidth: compact ? 1.5 : 2, lineCap: .round, dash: [4, 4])
            )

            // Static directional anchor head at the target end
            Image(systemName: pointsLeft ? "chevron.left" : "chevron.right")
                .font(.system(size: compact ? 10 : 12, weight: .bold))
                .foregroundStyle(Theme.brand.opacity(0.75))
                .offset(x: dir * (travel * 0.46))

            // Gliding prominent arrow + soft glow halo traveling along the rail
            ZStack {
                if !compact {
                    Circle()
                        .fill(Theme.brand.opacity(0.24 * pulseAlpha))
                        .frame(width: 26, height: 26)
                }
                Image(systemName: pointsLeft ? "arrow.left.circle.fill" : "arrow.right.circle.fill")
                    .font(.system(size: compact ? 13 : 18, weight: .semibold))
                    .foregroundStyle(Theme.brand.opacity(tintOpacity * pulseAlpha))
                    .shadow(color: Theme.brand.opacity(0.35 * pulseAlpha), radius: 5, y: 1)
            }
            .offset(x: currentX)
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
