import AppKit
import MossKit
import SwiftUI

// MARK: - Bespoke Transparent PNG Artwork Loader

/// Art-directed transparent PNG stickers generated specifically for cc-moss's
/// Welcome & Setup onboarding flow. Loaded from `Contents/Resources/welcome-art/`
/// in the packaged `.app`, with an automatic source-tree fallback for `swift run`
/// and off-screen screenshot rendering.
enum WelcomeArtwork: String, CaseIterable {
    case hero = "welcome-hero"
    case tools = "stage-tools"
    case hostMac = "stage-host-mac"
    case stewardShield = "stage-steward-shield"
    case workspace = "stage-workspace"
    case slackBridge = "stage-slack-bridge"
    case readyFinale = "stage-ready-finale"

    @MainActor
    private static var cache: [WelcomeArtwork: NSImage] = [:]

    @MainActor
    var image: NSImage? {
        if let cached = Self.cache[self] { return cached }
        if let url = Self.resolveURL(for: rawValue), let img = NSImage(contentsOf: url) {
            Self.cache[self] = img
            return img
        }
        return nil
    }

    private static func resolveURL(for name: String) -> URL? {
        // 1. Packaged cc-moss.app/Contents/Resources/welcome-art/<name>.png
        if let url = Bundle.main.url(forResource: name, withExtension: "png", subdirectory: "welcome-art") {
            return url
        }
        if let url = Bundle.main.url(forResource: name, withExtension: "png") {
            return url
        }
        // 2. Source-tree fallback (swift run / Render.swift during development)
        let sourceURL = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent() // CCMoss
            .deletingLastPathComponent() // Sources
            .deletingLastPathComponent() // macos
            .appendingPathComponent("Resources")
            .appendingPathComponent("welcome-art")
            .appendingPathComponent("\(name).png")
        if FileManager.default.fileExists(atPath: sourceURL.path) {
            return sourceURL
        }
        return nil
    }
}

/// Floating transparent PNG artwork paired with a soft tinted studio glow halo
/// and subtle levitation motion. Static under Reduce Motion or screenshot mode.
struct WelcomeArtImage: View {
    let artwork: WelcomeArtwork
    var maxWidth: CGFloat = 340
    var maxHeight: CGFloat = 228
    var glowColor: Color = Theme.brand
    var glowRadius: CGFloat = 46
    var floatAmplitude: CGFloat = 4
    var floatSpeed: Double = 1.25
    var t: Double = 0
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let dark = scheme == .dark
        let dy = CGFloat(sin(t * floatSpeed)) * floatAmplitude
        let bloomW = maxWidth * 1.48
        let bloomH = maxHeight * 1.40
        Group {
            if let nsImage = artwork.image {
                Image(nsImage: nsImage)
                    .resizable()
                    .interpolation(.high)
                    .antialiased(true)
                    .aspectRatio(contentMode: .fit)
                    .frame(maxWidth: maxWidth, maxHeight: maxHeight)
                    .shadow(color: .black.opacity(dark ? 0.40 : 0.16), radius: 20, y: 10)
                    .shadow(color: glowColor.opacity(dark ? 0.18 : 0.10), radius: 14, y: 4)
                    .offset(y: dy)
            } else {
                Color.clear
                    .frame(width: maxWidth * 0.5, height: maxHeight * 0.5)
            }
        }
        // Studio rim bloom lives in `.background` (never a ZStack sibling) so it
        // NEVER inflates layout width or pushes sibling HStack columns off-screen.
        .background {
            Ellipse()
                .fill(
                    RadialGradient(
                        colors: [
                            glowColor.opacity(dark ? 0.28 : 0.18),
                            glowColor.opacity(dark ? 0.11 : 0.065),
                            glowColor.opacity(dark ? 0.025 : 0.012),
                            .clear,
                        ],
                        center: .center,
                        startRadius: 6,
                        endRadius: min(bloomW, bloomH) * 0.48
                    )
                )
                .frame(width: bloomW, height: bloomH)
                .offset(y: 10 + dy * 0.35)
                .allowsHitTesting(false)
        }
    }
}

// MARK: - Atmospheric Mood & Lighting System

/// Per-step and per-subflow atmospheric glow palette & focal coordinates,
/// inspired by Raycast Desktop's ambient `step-glow` system.
struct WelcomeMood: Equatable {
    let primary: Color
    let secondary: Color
    let primaryCenter: UnitPoint
    let secondaryCenter: UnitPoint

    static let welcome = WelcomeMood(
        primary: Theme.brand,
        secondary: Color(red: 0.49, green: 0.36, blue: 0.98),
        primaryCenter: UnitPoint(x: 0.50, y: 0.30),
        secondaryCenter: UnitPoint(x: 0.72, y: 0.18)
    )

    static let tools = WelcomeMood(
        primary: Theme.brand,
        secondary: Color(red: 0.14, green: 0.76, blue: 0.50),
        primaryCenter: UnitPoint(x: 0.72, y: 0.46),
        secondaryCenter: UnitPoint(x: 0.85, y: 0.22)
    )

    static let steward = WelcomeMood(
        primary: Color(red: 0.24, green: 0.50, blue: 0.96),
        secondary: Theme.brand,
        primaryCenter: UnitPoint(x: 0.74, y: 0.44),
        secondaryCenter: UnitPoint(x: 0.60, y: 0.70)
    )

    static let host = WelcomeMood(
        primary: Theme.brand,
        secondary: Color(red: 0.42, green: 0.38, blue: 0.96),
        primaryCenter: UnitPoint(x: 0.72, y: 0.42),
        secondaryCenter: UnitPoint(x: 0.84, y: 0.68)
    )

    static let hostSubflow = WelcomeMood(
        primary: Theme.brand,
        secondary: Color(red: 0.44, green: 0.39, blue: 0.96),
        primaryCenter: UnitPoint(x: 0.20, y: 0.38),
        secondaryCenter: UnitPoint(x: 0.14, y: 0.72)
    )

    static let slackSubflow = WelcomeMood(
        primary: Color(red: 0.58, green: 0.28, blue: 0.92),
        secondary: Theme.brand,
        primaryCenter: UnitPoint(x: 0.20, y: 0.36),
        secondaryCenter: UnitPoint(x: 0.28, y: 0.68)
    )

    static let workspace = WelcomeMood(
        primary: Color(red: 0.96, green: 0.60, blue: 0.16),
        secondary: Theme.brand,
        primaryCenter: UnitPoint(x: 0.74, y: 0.45),
        secondaryCenter: UnitPoint(x: 0.62, y: 0.22)
    )

    static let shortcut = WelcomeMood(
        primary: Color(red: 0.54, green: 0.36, blue: 0.98),
        secondary: Theme.brand,
        primaryCenter: UnitPoint(x: 0.74, y: 0.46),
        secondaryCenter: UnitPoint(x: 0.60, y: 0.74)
    )

    static let startup = WelcomeMood(
        primary: Color(red: 0.22, green: 0.68, blue: 0.98),
        secondary: Theme.brand,
        primaryCenter: UnitPoint(x: 0.74, y: 0.36),
        secondaryCenter: UnitPoint(x: 0.84, y: 0.68)
    )

    static let mo = WelcomeMood(
        primary: Color(red: 0.12, green: 0.76, blue: 0.66),
        secondary: Theme.brand,
        primaryCenter: UnitPoint(x: 0.74, y: 0.52),
        secondaryCenter: UnitPoint(x: 0.62, y: 0.24)
    )

    static let done = WelcomeMood(
        primary: Theme.brand,
        secondary: Color(red: 0.98, green: 0.76, blue: 0.24),
        primaryCenter: UnitPoint(x: 0.50, y: 0.30),
        secondaryCenter: UnitPoint(x: 0.62, y: 0.22)
    )

    static func forStep(_ step: WelcomeFlow.Step, mode: MossMode) -> WelcomeMood {
        switch step {
        case .welcome: .welcome
        case .tools: .tools
        case .assistant: mode == .host ? .host : .steward
        case .workspace: .workspace
        case .shortcut: .shortcut
        case .startup: .startup
        case .mo: .mo
        case .done: .done
        }
    }
}

/// Full-canvas studio lighting backdrop: adaptive dark obsidian / light pearl base,
/// two animated oversized radial light blooms that glide smoothly across steps,
/// and a zero-cost cached micro film-grain overlay to prevent gradient banding.
struct WelcomeAtmosphericBackdrop: View {
    let mood: WelcomeMood
    var live: Bool = true
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let dark = scheme == .dark
        ZStack {
            // Adaptive architectural base surface
            LinearGradient(
                colors: dark
                    ? [Color(red: 0.068, green: 0.072, blue: 0.092), Color(red: 0.045, green: 0.047, blue: 0.060)]
                    : [Color(red: 0.975, green: 0.976, blue: 0.984), Color(red: 0.945, green: 0.948, blue: 0.960)],
                startPoint: .topLeading,
                endPoint: .bottomTrailing
            )

            // Primary oversized ambient spotlight
            RadialGradient(
                colors: [
                    mood.primary.opacity(dark ? 0.22 : 0.14),
                    mood.primary.opacity(dark ? 0.08 : 0.05),
                    .clear,
                ],
                center: mood.primaryCenter,
                startRadius: 24,
                endRadius: 460
            )

            // Secondary harmonic ambient bloom
            RadialGradient(
                colors: [
                    mood.secondary.opacity(dark ? 0.18 : 0.11),
                    mood.secondary.opacity(dark ? 0.06 : 0.03),
                    .clear,
                ],
                center: mood.secondaryCenter,
                startRadius: 20,
                endRadius: 390
            )

            // Subtle top specular atmospheric edge sheen
            LinearGradient(
                colors: [
                    Color.white.opacity(dark ? 0.045 : 0.55),
                    .clear,
                ],
                startPoint: .top,
                endPoint: UnitPoint(x: 0.5, y: 0.22)
            )

            // Cached micro film grain (0% idle CPU, eliminates banding)
            WelcomeGrainOverlay(opacity: dark ? 0.032 : 0.018)
        }
        .drawingGroup()
        .animation(live && !reduceMotion ? .easeInOut(duration: 0.32) : nil, value: mood)
        .ignoresSafeArea()
        .allowsHitTesting(false)
    }
}

/// Zero-overhead cached procedural grain texture tiled smoothly across the canvas.
struct WelcomeGrainOverlay: View {
    var opacity: Double = 0.03

    private static let tileImage: CGImage? = {
        let size = 128
        var bytes = [UInt8](repeating: 0, count: size * size * 4)
        var state: UInt64 = 0x5EED_CAFE_1234_5678
        for i in 0..<(size * size) {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            let v = UInt8((state >> 33) & 0xFF)
            let idx = i * 4
            bytes[idx] = v
            bytes[idx + 1] = v
            bytes[idx + 2] = v
            bytes[idx + 3] = 255
        }
        guard let provider = CGDataProvider(data: Data(bytes) as CFData) else { return nil }
        return CGImage(
            width: size,
            height: size,
            bitsPerComponent: 8,
            bitsPerPixel: 32,
            bytesPerRow: size * 4,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
            provider: provider,
            decode: nil,
            shouldInterpolate: false,
            intent: .defaultIntent
        )
    }()

    var body: some View {
        if let tile = Self.tileImage {
            Image(decorative: tile, scale: 1.0)
                .resizable(resizingMode: .tile)
                .opacity(opacity)
                .blendMode(.overlay)
                .allowsHitTesting(false)
        }
    }
}

// MARK: - Glass Showcase Card & AI Twinkle Sparkles

/// Elevated glass bento container used for right-hand interactive stages and
/// left-hand embedded subflow visual rails. Features specular top inner edge,
/// soft tinted radial depth, and adaptive Dark/Light contrast.
struct WelcomeGlassStageCard<Content: View>: View {
    let accent: Color
    var cornerRadius: CGFloat = 20
    @ViewBuilder let content: () -> Content
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let dark = scheme == .dark
        ZStack {
            RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                .fill(
                    LinearGradient(
                        colors: dark
                            ? [Color.white.opacity(0.055), Color.white.opacity(0.025)]
                            : [Color.white.opacity(0.84), Color.white.opacity(0.66)],
                        startPoint: .topLeading,
                        endPoint: .bottomTrailing
                    )
                )

            RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                .fill(
                    RadialGradient(
                        colors: [
                            accent.opacity(dark ? 0.16 : 0.11),
                            accent.opacity(dark ? 0.04 : 0.025),
                            .clear,
                        ],
                        center: UnitPoint(x: 0.5, y: 0.36),
                        startRadius: 16,
                        endRadius: 310
                    )
                )

            content()
                .frame(minWidth: 0, maxWidth: .infinity, minHeight: 0, maxHeight: .infinity)
        }
        .clipShape(RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                .strokeBorder(
                    LinearGradient(
                        colors: dark
                            ? [Color.white.opacity(0.16), Color.white.opacity(0.05), Color.white.opacity(0.08)]
                            : [Color.white.opacity(0.95), Color.black.opacity(0.07), Color.black.opacity(0.05)],
                        startPoint: .topLeading,
                        endPoint: .bottomTrailing
                    ),
                    lineWidth: 1
                )
        )
        .shadow(color: .black.opacity(dark ? 0.28 : 0.06), radius: 20, y: 8)
    }
}

/// Delicate 4-point twinkling star sparkles around hero/celebration objects,
/// inspired by Raycast's subtle AI sparkle particles.
struct WelcomeTwinkleSparkles: View {
    var tint: Color = Theme.brand
    var secondaryTint: Color = Color(red: 1.0, green: 0.82, blue: 0.38)
    var t: Double = 0

    private static let specs: [(x: CGFloat, y: CGFloat, size: CGFloat, phase: Double, speed: Double, gold: Bool)] = [
        (-178, -92, 11, 0.0, 1.8, false),
        (184, -76, 10, 1.3, 2.1, true),
        (-168, 78, 8, 2.2, 1.6, true),
        (174, 72, 10, 0.7, 1.9, false),
        (36, -118, 9, 3.1, 2.3, true),
        (-84, -110, 7, 1.8, 2.0, false),
    ]

    var body: some View {
        ZStack {
            ForEach(Array(Self.specs.enumerated()), id: \.offset) { _, s in
                let wave = 0.5 + 0.5 * sin(t * s.speed + s.phase)
                let scale = 0.62 + 0.48 * wave
                let alpha = 0.22 + 0.72 * wave
                FourPointStar()
                    .fill(s.gold ? secondaryTint : tint)
                    .frame(width: s.size, height: s.size)
                    .shadow(color: (s.gold ? secondaryTint : tint).opacity(0.7), radius: 4)
                    .scaleEffect(scale)
                    .rotationEffect(.degrees((wave - 0.5) * 16))
                    .opacity(alpha)
                    .offset(x: s.x, y: s.y)
            }
        }
        .allowsHitTesting(false)
    }
}

private struct FourPointStar: Shape {
    func path(in rect: CGRect) -> Path {
        let cx = rect.midX
        let cy = rect.midY
        let rx = rect.width / 2
        let ry = rect.height / 2
        let inner = 0.26
        var p = Path()
        p.move(to: CGPoint(x: cx, y: cy - ry))
        p.addQuadCurve(to: CGPoint(x: cx + rx, y: cy), control: CGPoint(x: cx + rx * inner, y: cy - ry * inner))
        p.addQuadCurve(to: CGPoint(x: cx, y: cy + ry), control: CGPoint(x: cx + rx * inner, y: cy + ry * inner))
        p.addQuadCurve(to: CGPoint(x: cx - rx, y: cy), control: CGPoint(x: cx - rx * inner, y: cy + ry * inner))
        p.addQuadCurve(to: CGPoint(x: cx, y: cy - ry), control: CGPoint(x: cx - rx * inner, y: cy - ry * inner))
        p.closeSubpath()
        return p
    }
}

// MARK: - Raycast-Style Floating Bottom Navigation Dock

/// Floating frosted bottom navigation dock (`welcome-window-navigation` craft):
/// glowing segmented step rail on the left, contextual status in the middle,
/// and Back / Secondary / Standout Primary CTA on the right.
struct WelcomeFloatingDock<TrailingContent: View>: View {
    let flow: WelcomeFlow
    var stepSubtitle: String? = nil
    var onJumpToStep: ((WelcomeFlow.Step) -> Void)? = nil
    @ViewBuilder let trailing: () -> TrailingContent
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let dark = scheme == .dark
        HStack(spacing: 14) {
            // Left: Raycast-style glowing segmented progress rail
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 5) {
                    ForEach(WelcomeFlow.Step.allCases, id: \.self) { step in
                        let isActive = step == flow.step
                        let isPassed = step.rawValue < flow.step.rawValue
                        let canTap = onJumpToStep != nil && isPassed && !isActive

                        Capsule()
                            .fill(segmentFill(active: isActive, completed: isPassed, dark: dark))
                            .frame(width: isActive ? 32 : 16, height: 4)
                            .shadow(
                                color: isActive ? Theme.brand.opacity(dark ? 0.85 : 0.55) : .clear,
                                radius: isActive ? 8 : 0
                            )
                            .contentShape(Rectangle().inset(by: -6))
                            .onTapGesture {
                                if canTap { onJumpToStep?(step) }
                            }
                            .cursor(canTap ? .pointingHand : .arrow)
                    }
                }
                .animation(reduceMotion ? nil : .spring(response: 0.34, dampingFraction: 0.82), value: flow.step)

                if let stepSubtitle {
                    Text(stepSubtitle)
                        .font(.system(size: Theme.FontSize.caption, weight: .medium))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }

            Spacer(minLength: 12)

            // Right: Actions (Back, Later/Secondary, Standout Primary CTA)
            trailing()
        }
        .padding(.horizontal, 16)
        .frame(height: 56)
        .background(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .fill(.ultraThinMaterial)
                .overlay(
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .fill(dark ? Color.white.opacity(0.03) : Color.white.opacity(0.45))
                )
        )
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(
                    LinearGradient(
                        colors: dark
                            ? [Color.white.opacity(0.16), Color.white.opacity(0.06)]
                            : [Color.white.opacity(0.95), Color.black.opacity(0.08)],
                        startPoint: .top,
                        endPoint: .bottom
                    ),
                    lineWidth: 1
                )
        )
        .shadow(color: .black.opacity(dark ? 0.32 : 0.08), radius: 14, y: 4)
    }

    private func segmentFill(active: Bool, completed: Bool, dark: Bool) -> AnyShapeStyle {
        if active {
            return AnyShapeStyle(
                LinearGradient(
                    colors: [Theme.brand, Color(red: 1.0, green: 0.52, blue: 0.34)],
                    startPoint: .leading,
                    endPoint: .trailing
                )
            )
        }
        if completed {
            return AnyShapeStyle(Theme.brand.opacity(dark ? 0.45 : 0.38))
        }
        return AnyShapeStyle(Color.primary.opacity(dark ? 0.14 : 0.11))
    }
}

/// Raycast Standout primary CTA button: rich coral gradient with subtle specular
/// inner top rim and warm ambient aura glow on hover.
struct WelcomeStandoutButton: View {
    let title: String
    let icon: String
    var busy = false
    let action: () -> Void
    @State private var hovering = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Button(action: action) {
            HStack(spacing: 7) {
                if busy {
                    ProgressView().controlSize(.small)
                }
                Text(title)
                    .font(.system(size: 13.5, weight: .semibold))
                    .lineLimit(1)
                    .fixedSize()
                if !busy {
                    Image(systemName: icon)
                        .font(.system(size: 11.5, weight: .bold))
                }
            }
            .foregroundStyle(.white)
            .padding(.horizontal, 18)
            .frame(height: 36)
            .background(
                Capsule()
                    .fill(
                        LinearGradient(
                            colors: [
                                Color(red: 1.0, green: 0.42, blue: 0.28).opacity(hovering ? 1.0 : 0.96),
                                Theme.brand,
                            ],
                            startPoint: .top,
                            endPoint: .bottom
                        )
                    )
            )
            .overlay(
                Capsule()
                    .strokeBorder(
                        LinearGradient(
                            colors: [Color.white.opacity(0.36), Color.white.opacity(0.04)],
                            startPoint: .top,
                            endPoint: .bottom
                        ),
                        lineWidth: 1
                    )
            )
            .shadow(color: Theme.brand.opacity(hovering ? 0.50 : 0.32), radius: hovering ? 14 : 8, y: 3)
            .contentShape(Capsule())
        }
        .buttonStyle(PressStyle())
        .focusable(false)
        .handCursor()
        .delayedHover { inside in
            if reduceMotion { hovering = inside } else { withAnimation(.easeOut(duration: 0.16)) { hovering = inside } }
        }
    }
}

/// Reusable Raycast-grade glowing embedded subflow left showcase rail used when
/// Host Mode Setup or Slack Setup is embedded inside the 960×640 Welcome canvas.
struct WelcomeEmbeddedShowcaseRail<BodyContent: View>: View {
    let artwork: WelcomeArtwork
    let glowColor: Color
    let badge: String
    let title: String
    let subtitle: String
    @ViewBuilder let bodyContent: () -> BodyContent
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var start = Date()

    var body: some View {
        WelcomeGlassStageCard(accent: glowColor, cornerRadius: 20) {
            VStack(alignment: .leading, spacing: 0) {
                // Visual hero zone with subtle live floating motion
                TimelineView(.animation(minimumInterval: 1.0 / 30.0, paused: reduceMotion)) { ctx in
                    let t = reduceMotion ? 0 : ctx.date.timeIntervalSince(start)
                    ZStack {
                        WelcomeTwinkleSparkles(tint: glowColor, t: t)
                            .scaleEffect(0.72)
                        WelcomeArtImage(
                            artwork: artwork,
                            maxWidth: 276,
                            maxHeight: 184,
                            glowColor: glowColor,
                            glowRadius: 42,
                            floatAmplitude: 3.8,
                            t: t
                        )
                    }
                    .frame(maxWidth: .infinity)
                    .frame(height: 194)
                }

                VStack(alignment: .leading, spacing: 6) {
                    Text(badge)
                        .font(.system(size: Theme.FontSize.caption, weight: .semibold))
                        .foregroundStyle(glowColor)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 3.5)
                        .background(Capsule().fill(glowColor.opacity(scheme == .dark ? 0.18 : 0.12)))
                        .overlay(Capsule().strokeBorder(glowColor.opacity(0.28), lineWidth: 0.5))

                    Text(title)
                        .font(.system(size: 20, weight: .bold))
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.top, 2)

                    Text(subtitle)
                        .font(.system(size: 12.5))
                        .foregroundStyle(.secondary)
                        .lineSpacing(3)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(.horizontal, 20)

                Spacer(minLength: 14)

                bodyContent()
                    .padding(.horizontal, 20)
                    .padding(.bottom, 20)
            }
            .padding(.top, 12)
        }
    }
}
