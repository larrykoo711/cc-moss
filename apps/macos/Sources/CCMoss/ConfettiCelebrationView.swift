import AppKit
import Observation
import SwiftUI

// MARK: - Full-Screen Raycast-Grade Celebration Fireworks Overlay

/// Dedicated full-monitor click-through fireworks & confetti celebration overlay.
///
/// Renders in a borderless transparent `.screenSaver`-level `NSPanel` spanning
/// the entire display so multi-wave corner cannons, starburst blooms, shockwave
/// halos, and fluttering ribbons soar freely above the Welcome window, desktop,
/// and menu bar — never clipped to window bounds.
///
/// Respects macOS Reduce Motion (no-op), supports rapid re-triggering without
/// leaking panels, and tears down cleanly after 4.4s (0% idle CPU).
@MainActor
enum FullScreenCelebrationOverlay {
    private static var panel: NSPanel?
    private static var state: FullScreenFireworksState?
    private static var activeScreenFrame: NSRect?
    private static var teardownTask: Task<Void, Never>?
    private static var sequence: UInt64 = 0

    static let choreographyDuration: TimeInterval = 4.2
    private static let teardownDelay: TimeInterval = 4.4

    static func fire(from anchorWindow: NSWindow? = nil) {
        guard !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else { return }
        guard let screen = anchorWindow?.screen ?? NSScreen.main ?? NSScreen.screens.first else { return }

        teardownTask?.cancel()

        if panel == nil || activeScreenFrame != screen.frame {
            teardownPanelOnly()
            let freshState = FullScreenFireworksState()
            let overlayPanel = NSPanel(
                contentRect: screen.frame,
                styleMask: [.borderless, .nonactivatingPanel],
                backing: .buffered,
                defer: false
            )
            overlayPanel.isOpaque = false
            overlayPanel.backgroundColor = .clear
            overlayPanel.hasShadow = false
            overlayPanel.ignoresMouseEvents = true
            overlayPanel.level = .screenSaver
            overlayPanel.collectionBehavior = [
                .canJoinAllSpaces,
                .fullScreenAuxiliary,
                .transient,
                .ignoresCycle,
            ]
            overlayPanel.isReleasedWhenClosed = false
            overlayPanel.hidesOnDeactivate = false
            overlayPanel.animationBehavior = .none

            let hosting = NSHostingView(rootView: FullScreenFireworksCanvas(state: freshState))
            hosting.wantsLayer = true
            hosting.layer?.backgroundColor = NSColor.clear.cgColor
            hosting.safeAreaRegions = []
            hosting.sizingOptions = []
            overlayPanel.contentView = hosting

            panel = overlayPanel
            state = freshState
            activeScreenFrame = screen.frame
        }

        sequence &+= 1
        let timeBits = UInt64(bitPattern: Int64(Date().timeIntervalSinceReferenceDate * 1000))
        let seed = (sequence &* 0x9E37_79B9_7F4A_7C15) ^ timeBits
        state?.addBurst(seed: seed)

        panel?.setFrame(screen.frame, display: true)
        panel?.orderFrontRegardless()

        teardownTask = Task { @MainActor in
            try? await Task.sleep(for: .seconds(teardownDelay))
            guard !Task.isCancelled else { return }
            teardown()
        }
    }

    private static func teardownPanelOnly() {
        panel?.orderOut(nil)
        panel?.contentView = nil
        panel = nil
        state = nil
        activeScreenFrame = nil
    }

    private static func teardown() {
        teardownTask?.cancel()
        teardownTask = nil
        teardownPanelOnly()
    }
}

@MainActor
@Observable
private final class FullScreenFireworksState {
    enum MotionSpace {
        /// Velocities & gravity expressed as fractions of screen width / height.
        case screenFraction
        /// Velocities & gravity expressed as fractions of `min(width, height)` so starbursts stay circular on ultrawides.
        case radialMinDim
    }

    enum ParticleKind {
        case ribbon
        case diamond
        case star
        case dot
        case spark
    }

    struct Particle {
        let originX: Double
        let originY: Double
        let vx: Double
        let vy: Double
        let gravity: Double
        let drag: Double
        let size: Double
        let aspect: Double
        let rotation: Double
        let angularVelocity: Double
        let flutterFreq: Double
        let flutterPhase: Double
        let swayAmp: Double
        let swayFreq: Double
        let color: Color
        let kind: ParticleKind
        let space: MotionSpace
        let delay: Double
        let lifetime: Double
    }

    struct Shockwave {
        let originX: Double
        let originY: Double
        let delay: Double
        let duration: Double
        let maxRadiusFraction: Double
        let lineWidth: Double
        let peakOpacity: Double
        let color: Color
    }

    struct Burst: Identifiable {
        let id = UUID()
        let startedAt: Date
        let particles: [Particle]
        let shockwaves: [Shockwave]
    }

    var bursts: [Burst] = []

    private static let palette: [Color] = [
        Theme.brand,                                      // brand coral (#FF5A3C)
        Color(red: 1.00, green: 0.78, blue: 0.28),        // champagne gold
        Color(red: 0.24, green: 0.86, blue: 0.64),        // vibrant mint
        Color(red: 0.44, green: 0.60, blue: 1.00),        // electric indigo
        Color(red: 0.98, green: 0.44, blue: 0.68),        // neon rose
        Color(red: 0.68, green: 0.46, blue: 1.00),        // luminous violet
        Color(red: 1.00, green: 0.96, blue: 0.88),        // warm pearl
    ]

    private static let warmFinalePalette: [Color] = [
        Color(red: 1.00, green: 0.80, blue: 0.30),        // champagne gold
        Theme.brand,                                      // brand coral
        Color(red: 1.00, green: 0.96, blue: 0.88),        // warm pearl
        Color(red: 0.98, green: 0.56, blue: 0.72),        // soft rose
        Color(red: 0.72, green: 0.54, blue: 1.00),        // luminous lavender
    ]

    func addBurst(seed: UInt64) {
        let now = Date()
        bursts.removeAll { now.timeIntervalSince($0.startedAt) > FullScreenCelebrationOverlay.choreographyDuration + 0.1 }
        if bursts.count >= 4 {
            bursts.removeFirst(bursts.count - 3)
        }
        bursts.append(Self.makeBurst(startedAt: now, seed: seed))
    }

    private static func makeBurst(startedAt: Date, seed: UInt64) -> Burst {
        var rng = FireworksRNG(state: seed == 0 ? 0xCAFE_BABE_1337 : seed)
        var particles: [Particle] = []
        particles.reserveCapacity(356)

        // Wave 1 (0.00s): Dual high-velocity corner cannons sweeping across the ENTIRE monitor
        let cannons: [(ox: Double, oy: Double, minDeg: Double, maxDeg: Double)] = [
            (0.05, 0.96, -78, -32),
            (0.95, 0.96, -148, -102),
        ]
        for cannon in cannons {
            for _ in 0..<68 {
                let deg = rng.nextDouble(cannon.minDeg, cannon.maxDeg)
                let rad = deg * .pi / 180.0
                let speedX = rng.nextDouble(0.55, 1.32)
                let speedY = rng.nextDouble(1.38, 2.25)
                particles.append(Particle(
                    originX: cannon.ox,
                    originY: cannon.oy,
                    vx: cos(rad) * speedX,
                    vy: sin(rad) * speedY,
                    gravity: rng.nextDouble(0.42, 0.66),
                    drag: rng.nextDouble(1.12, 1.65),
                    size: rng.nextDouble(9.0, 16.5),
                    aspect: rng.nextDouble(0.36, 0.76),
                    rotation: rng.nextDouble(0, .pi * 2),
                    angularVelocity: rng.nextDouble(-11, 11),
                    flutterFreq: rng.nextDouble(6.5, 14.5),
                    flutterPhase: rng.nextDouble(0, .pi * 2),
                    swayAmp: rng.nextDouble(0.004, 0.014),
                    swayFreq: rng.nextDouble(2.0, 4.2),
                    color: palette[Int(rng.next() % UInt64(palette.count))],
                    kind: pickCannonKind(rng: &rng),
                    space: .screenFraction,
                    delay: rng.nextDouble(0.0, 0.14),
                    lifetime: rng.nextDouble(3.05, 4.05)
                ))
            }
        }

        // Wave 2 (0.16s): Center-upper starburst firework bloom (0.50, 0.28)
        for i in 0..<72 {
            let angle = (Double(i) / 72.0) * 2.0 * .pi + rng.nextDouble(-0.08, 0.08)
            let speed = rng.nextDouble(0.24, 0.62)
            let isSpark = i % 3 == 0
            particles.append(Particle(
                originX: 0.50,
                originY: 0.28,
                vx: cos(angle) * speed,
                vy: sin(angle) * speed - rng.nextDouble(0.04, 0.12),
                gravity: rng.nextDouble(0.22, 0.36),
                drag: rng.nextDouble(1.45, 2.20),
                size: isSpark ? rng.nextDouble(6.0, 10.5) : rng.nextDouble(8.0, 14.5),
                aspect: isSpark ? 1.0 : rng.nextDouble(0.42, 0.92),
                rotation: rng.nextDouble(0, .pi * 2),
                angularVelocity: rng.nextDouble(-9, 9),
                flutterFreq: rng.nextDouble(7.5, 15.0),
                flutterPhase: rng.nextDouble(0, .pi * 2),
                swayAmp: rng.nextDouble(0.003, 0.010),
                swayFreq: rng.nextDouble(1.8, 3.6),
                color: palette[Int(rng.next() % UInt64(palette.count))],
                kind: isSpark ? .spark : pickStarburstKind(rng: &rng),
                space: .radialMinDim,
                delay: 0.16 + rng.nextDouble(0.0, 0.07),
                lifetime: rng.nextDouble(2.55, 3.55)
            ))
        }

        // Wave 3 (0.42s): Twin mid-altitude celebratory firework bursts (0.24, 0.32) & (0.76, 0.30)
        let twinBursts: [(ox: Double, oy: Double, delay: Double)] = [
            (0.24, 0.32, 0.42),
            (0.76, 0.30, 0.47),
        ]
        for burst in twinBursts {
            for i in 0..<48 {
                let angle = (Double(i) / 48.0) * 2.0 * .pi + rng.nextDouble(-0.12, 0.12)
                let speed = rng.nextDouble(0.18, 0.48)
                particles.append(Particle(
                    originX: burst.ox,
                    originY: burst.oy,
                    vx: cos(angle) * speed,
                    vy: sin(angle) * speed - rng.nextDouble(0.03, 0.10),
                    gravity: rng.nextDouble(0.16, 0.28),
                    drag: rng.nextDouble(1.55, 2.35),
                    size: rng.nextDouble(7.5, 13.5),
                    aspect: rng.nextDouble(0.40, 0.95),
                    rotation: rng.nextDouble(0, .pi * 2),
                    angularVelocity: rng.nextDouble(-8, 8),
                    flutterFreq: rng.nextDouble(6.5, 13.5),
                    flutterPhase: rng.nextDouble(0, .pi * 2),
                    swayAmp: rng.nextDouble(0.005, 0.014),
                    swayFreq: rng.nextDouble(1.8, 3.8),
                    color: palette[Int(rng.next() % UInt64(palette.count))],
                    kind: pickStarburstKind(rng: &rng),
                    space: .radialMinDim,
                    delay: burst.delay + rng.nextDouble(0.0, 0.08),
                    lifetime: rng.nextDouble(2.70, 3.62)
                ))
            }
        }

        // Wave 4 (0.72s): High-altitude finale sparkle pop (0.50, 0.20)
        for i in 0..<52 {
            let angle = (Double(i) / 52.0) * 2.0 * .pi + rng.nextDouble(-0.16, 0.16)
            let speed = rng.nextDouble(0.14, 0.42)
            particles.append(Particle(
                originX: 0.50 + rng.nextDouble(-0.04, 0.04),
                originY: 0.20 + rng.nextDouble(-0.02, 0.02),
                vx: cos(angle) * speed,
                vy: sin(angle) * speed - rng.nextDouble(0.02, 0.08),
                gravity: rng.nextDouble(0.12, 0.21),
                drag: rng.nextDouble(1.65, 2.45),
                size: rng.nextDouble(6.5, 12.0),
                aspect: 1.0,
                rotation: rng.nextDouble(0, .pi * 2),
                angularVelocity: rng.nextDouble(-6.5, 6.5),
                flutterFreq: rng.nextDouble(8.0, 16.0),
                flutterPhase: rng.nextDouble(0, .pi * 2),
                swayAmp: rng.nextDouble(0.004, 0.012),
                swayFreq: rng.nextDouble(1.6, 3.4),
                color: warmFinalePalette[Int(rng.next() % UInt64(warmFinalePalette.count))],
                kind: (i % 3 == 0) ? .spark : ((i % 2 == 0) ? .star : .diamond),
                space: .radialMinDim,
                delay: 0.72 + rng.nextDouble(0.0, 0.14),
                lifetime: rng.nextDouble(2.45, 3.35)
            ))
        }

        let shockwaves: [Shockwave] = [
            // Wave 1 subtle corner launch pops
            Shockwave(originX: 0.05, originY: 0.96, delay: 0.00, duration: 0.65, maxRadiusFraction: 0.14, lineWidth: 3.0, peakOpacity: 0.28, color: Theme.brand),
            Shockwave(originX: 0.95, originY: 0.96, delay: 0.00, duration: 0.65, maxRadiusFraction: 0.14, lineWidth: 3.0, peakOpacity: 0.28, color: Color(red: 1.00, green: 0.78, blue: 0.28)),
            // Wave 2 central luminous double shockwave ring
            Shockwave(originX: 0.50, originY: 0.28, delay: 0.16, duration: 0.95, maxRadiusFraction: 0.30, lineWidth: 3.8, peakOpacity: 0.38, color: Theme.brand),
            Shockwave(originX: 0.50, originY: 0.28, delay: 0.20, duration: 0.80, maxRadiusFraction: 0.20, lineWidth: 2.2, peakOpacity: 0.30, color: Color(red: 1.00, green: 0.95, blue: 0.85)),
            // Wave 3 twin mid-altitude champagne-gold & coral rings
            Shockwave(originX: 0.24, originY: 0.32, delay: 0.42, duration: 0.88, maxRadiusFraction: 0.24, lineWidth: 3.2, peakOpacity: 0.34, color: Color(red: 1.00, green: 0.78, blue: 0.28)),
            Shockwave(originX: 0.76, originY: 0.30, delay: 0.47, duration: 0.88, maxRadiusFraction: 0.24, lineWidth: 3.2, peakOpacity: 0.34, color: Theme.brand),
            // Wave 4 high-altitude finale bloom ring
            Shockwave(originX: 0.50, originY: 0.20, delay: 0.72, duration: 0.92, maxRadiusFraction: 0.22, lineWidth: 2.8, peakOpacity: 0.32, color: Color(red: 1.00, green: 0.82, blue: 0.34)),
        ]

        return Burst(startedAt: startedAt, particles: particles, shockwaves: shockwaves)
    }

    private static func pickCannonKind(rng: inout FireworksRNG) -> ParticleKind {
        switch rng.next() % 10 {
        case 0...5: .ribbon
        case 6...7: .star
        case 8: .diamond
        default: .dot
        }
    }

    private static func pickStarburstKind(rng: inout FireworksRNG) -> ParticleKind {
        switch rng.next() % 10 {
        case 0...3: .ribbon
        case 4...6: .star
        case 7...8: .diamond
        default: .dot
        }
    }
}

private struct FullScreenFireworksCanvas: View {
    let state: FullScreenFireworksState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let bursts = state.bursts
        if !reduceMotion {
            TimelineView(.animation(paused: bursts.isEmpty)) { timeline in
                let now = timeline.date
                Canvas { ctx, size in
                    let minDim = min(size.width, size.height)
                    let sizeScale = min(1.25, max(0.88, size.width / 1512.0))
                    for burst in bursts {
                        let elapsed = max(0, now.timeIntervalSince(burst.startedAt))
                        guard elapsed <= FullScreenCelebrationOverlay.choreographyDuration + 0.08 else { continue }
                        drawShockwaves(ctx: &ctx, size: size, minDim: minDim, shockwaves: burst.shockwaves, elapsed: elapsed)
                        drawParticles(ctx: &ctx, size: size, minDim: minDim, sizeScale: sizeScale, particles: burst.particles, elapsed: elapsed)
                    }
                }
                .allowsHitTesting(false)
            }
            .background(Color.clear)
            .ignoresSafeArea()
            .allowsHitTesting(false)
        }
    }

    private func drawShockwaves(
        ctx: inout GraphicsContext,
        size: CGSize,
        minDim: Double,
        shockwaves: [FullScreenFireworksState.Shockwave],
        elapsed: Double
    ) {
        for ring in shockwaves {
            let local = elapsed - ring.delay
            guard local >= 0, local < ring.duration else { continue }
            let p = local / ring.duration
            let eased = 1.0 - pow(1.0 - p, 3.0)
            let radius = 16.0 + minDim * ring.maxRadiusFraction * eased
            let alpha = (1.0 - p) * (1.0 - p) * ring.peakOpacity
            guard alpha > 0.005 else { continue }

            let center = CGPoint(x: size.width * ring.originX, y: size.height * ring.originY)
            let rect = CGRect(x: center.x - radius, y: center.y - radius, width: radius * 2, height: radius * 2)

            ctx.stroke(
                Path(ellipseIn: rect),
                with: .color(ring.color.opacity(alpha)),
                lineWidth: max(1.0, ring.lineWidth * (1.0 - p * 0.72))
            )

            // Soft warm core flash right at ignition
            if p < 0.35 {
                let flashP = p / 0.35
                let flashR = 14.0 + minDim * 0.08 * flashP
                let flashAlpha = (1.0 - flashP) * 0.24
                let flashRect = CGRect(x: center.x - flashR, y: center.y - flashR, width: flashR * 2, height: flashR * 2)
                ctx.fill(
                    Path(ellipseIn: flashRect),
                    with: .radialGradient(
                        Gradient(colors: [
                            Color.white.opacity(flashAlpha),
                            ring.color.opacity(0.6 * flashAlpha),
                            .clear,
                        ]),
                        center: center,
                        startRadius: 1,
                        endRadius: flashR
                    )
                )
            }
        }
    }

    private func drawParticles(
        ctx: inout GraphicsContext,
        size: CGSize,
        minDim: Double,
        sizeScale: Double,
        particles: [FullScreenFireworksState.Particle],
        elapsed: Double
    ) {
        for p in particles {
            let local = elapsed - p.delay
            guard local >= 0, local < p.lifetime else { continue }

            let progress = local / p.lifetime
            let k = p.drag
            let dragFactor = (1.0 - exp(-k * local)) / k
            let sway = sin(local * p.swayFreq + p.flutterPhase) * p.swayAmp * min(1.0, local / 0.5)

            let x: Double
            let y: Double
            switch p.space {
            case .screenFraction:
                x = (p.originX + p.vx * dragFactor + sway) * size.width
                y = (p.originY + p.vy * dragFactor + 0.5 * p.gravity * local * local) * size.height
            case .radialMinDim:
                x = p.originX * size.width + (p.vx * dragFactor + sway) * minDim
                y = p.originY * size.height + (p.vy * dragFactor + 0.5 * p.gravity * local * local) * minDim
            }

            guard y < size.height + 60, x > -60, x < size.width + 60 else { continue }

            let fadeIn = min(1.0, local / 0.06)
            let fadeOut = progress > 0.65 ? max(0.0, 1.0 - (progress - 0.65) / 0.35) : 1.0
            let alpha = fadeIn * fadeOut * 0.96
            guard alpha > 0.01 else { continue }

            let angle = p.rotation + p.angularVelocity * local
            let tumble = cos(local * p.flutterFreq + p.flutterPhase)
            let scaleY = max(0.22, abs(tumble))
            let shimmer = tumble > 0.82

            let w = p.size * sizeScale
            let h = w * p.aspect

            if p.kind == .spark, local < 0.65 {
                // Luminous firework streak trail during high-velocity expansion
                let prevLocal = max(0, local - 0.045)
                let prevDrag = (1.0 - exp(-k * prevLocal)) / k
                let px: Double
                let py: Double
                switch p.space {
                case .screenFraction:
                    px = (p.originX + p.vx * prevDrag) * size.width
                    py = (p.originY + p.vy * prevDrag + 0.5 * p.gravity * prevLocal * prevLocal) * size.height
                case .radialMinDim:
                    px = p.originX * size.width + p.vx * prevDrag * minDim
                    py = p.originY * size.height + (p.vy * prevDrag + 0.5 * p.gravity * prevLocal * prevLocal) * minDim
                }
                var trail = Path()
                trail.move(to: CGPoint(x: px, y: py))
                trail.addLine(to: CGPoint(x: x, y: y))
                let trailAlpha = alpha * (1.0 - local / 0.65) * 0.72
                ctx.stroke(
                    trail,
                    with: .color(p.color.opacity(trailAlpha)),
                    style: StrokeStyle(lineWidth: max(1.6, w * 0.28), lineCap: .round)
                )
            }

            if p.kind == .spark {
                // Draw colored glow halo underneath, then luminous white core on top.
                let halo = w * 1.15
                ctx.fill(
                    Path(ellipseIn: CGRect(x: x - halo / 2, y: y - halo / 2, width: halo, height: halo)),
                    with: .color(p.color.opacity(alpha * 0.45))
                )
                let d = w * 0.56
                ctx.fill(
                    Path(ellipseIn: CGRect(x: x - d / 2, y: y - d / 2, width: d, height: d)),
                    with: .color(Color.white.opacity(alpha * 0.95))
                )
                continue
            }

            // Mutate a lightweight value copy of `GraphicsContext` instead of
            // `ctx.drawLayer` so 120Hz frames never allocate offscreen surfaces.
            var particleCtx = ctx
            particleCtx.translateBy(x: x, y: y)
            particleCtx.rotate(by: .radians(angle))
            particleCtx.scaleBy(x: 1.0, y: scaleY)

            let rect = CGRect(x: -w / 2, y: -h / 2, width: w, height: h)
            let fillColor = shimmer ? Color.white.opacity(0.95 * alpha) : p.color.opacity(alpha)

            switch p.kind {
            case .ribbon:
                let path = Path(roundedRect: rect, cornerRadius: min(w, h) * 0.34)
                particleCtx.fill(path, with: .color(fillColor))
            case .diamond:
                var path = Path()
                path.move(to: CGPoint(x: 0, y: -h * 0.68))
                path.addLine(to: CGPoint(x: w * 0.56, y: 0))
                path.addLine(to: CGPoint(x: 0, y: h * 0.68))
                path.addLine(to: CGPoint(x: -w * 0.56, y: 0))
                path.closeSubpath()
                particleCtx.fill(path, with: .color(fillColor))
            case .star:
                particleCtx.fill(celebrationStarPath(radius: w * 0.62), with: .color(fillColor))
            case .dot:
                let d = min(w, h) * 0.90
                particleCtx.fill(Path(ellipseIn: CGRect(x: -d / 2, y: -d / 2, width: d, height: d)), with: .color(fillColor))
            case .spark:
                break
            }
        }
    }
}

private func celebrationStarPath(radius r: Double) -> Path {
    let inner = r * 0.28
    var p = Path()
    p.move(to: CGPoint(x: 0, y: -r))
    p.addQuadCurve(to: CGPoint(x: r, y: 0), control: CGPoint(x: inner, y: -inner))
    p.addQuadCurve(to: CGPoint(x: 0, y: r), control: CGPoint(x: inner, y: inner))
    p.addQuadCurve(to: CGPoint(x: -r, y: 0), control: CGPoint(x: -inner, y: inner))
    p.addQuadCurve(to: CGPoint(x: 0, y: -r), control: CGPoint(x: -inner, y: -inner))
    p.closeSubpath()
    return p
}

private struct FireworksRNG {
    var state: UInt64
    mutating func next() -> UInt64 {
        state &+= 0x9E37_79B9_7F4A_7C15
        var z = state
        z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
        z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
        return z ^ (z >> 31)
    }
    mutating func nextDouble(_ low: Double, _ high: Double) -> Double {
        let unit = Double(next() & 0x001F_FFFF_FFFF_FFFF) / Double(0x0020_0000_0000_0000)
        return low + (high - low) * unit
    }
}

// MARK: - In-Window Confetti View (Retained for Previews / Embedded Demos)

/// Raycast-inspired multi-wave Celebration Fireworks & Confetti overlay scoped
/// to its hosting view bounds. Live onboarding celebrations use
/// `FullScreenCelebrationOverlay.fire(from:)` so fireworks span the full monitor.
struct ConfettiCelebrationView: View {
    /// Incrementing this counter fires a fresh 3-wave celebration burst.
    let trigger: Int
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var burstStart: Date?
    @State private var particles: [Particle] = []
    @State private var active = false
    @State private var stopTask: Task<Void, Never>?

    private static let duration: TimeInterval = 3.85

    private enum Kind: CaseIterable {
        case ribbon
        case diamond
        case star
        case dot
    }

    private struct Particle {
        let originX: Double
        let originY: Double
        let vx: Double
        let vy: Double
        let gravity: Double
        let drag: Double
        let size: Double
        let aspect: Double
        let rotation: Double
        let angularVelocity: Double
        let flutterFreq: Double
        let flutterPhase: Double
        let color: Color
        let kind: Kind
        let delay: Double
        let lifetime: Double
    }

    private static let palette: [Color] = [
        Theme.brand,                                      // brand coral (#FF5A3C)
        Color(red: 1.00, green: 0.78, blue: 0.28),        // champagne gold
        Color(red: 0.24, green: 0.86, blue: 0.64),        // vibrant mint
        Color(red: 0.44, green: 0.60, blue: 1.00),        // electric indigo
        Color(red: 0.98, green: 0.44, blue: 0.68),        // neon rose
        Color(red: 0.68, green: 0.46, blue: 1.00),        // luminous violet
        Color(red: 1.00, green: 0.96, blue: 0.88),        // warm pearl
    ]

    var body: some View {
        Group {
            if active, let start = burstStart {
                TimelineView(.animation(paused: reduceMotion)) { timeline in
                    let elapsed = max(0, timeline.date.timeIntervalSince(start))
                    Canvas { ctx, size in
                        drawShockwaves(ctx: &ctx, size: size, elapsed: elapsed)
                        drawParticles(ctx: &ctx, size: size, elapsed: elapsed)
                    }
                    .allowsHitTesting(false)
                }
            }
        }
        .allowsHitTesting(false)
        .onChange(of: trigger) { _, newValue in
            guard newValue > 0, !reduceMotion else { return }
            fire(seed: UInt64(newValue) &* 0x9E37_79B9_7F4A_7C15)
        }
        .onDisappear {
            stopTask?.cancel()
            active = false
        }
    }

    private func drawShockwaves(ctx: inout GraphicsContext, size: CGSize, elapsed: Double) {
        let rings: [(delay: Double, cx: Double, cy: Double, maxR: Double, color: Color)] = [
            (0.00, 0.50, 0.34, min(size.width, size.height) * 0.48, Theme.brand),
            (0.46, 0.50, 0.28, min(size.width, size.height) * 0.36, Color(red: 1.0, green: 0.80, blue: 0.34)),
        ]
        for ring in rings {
            let local = elapsed - ring.delay
            guard local >= 0, local < 0.85 else { continue }
            let p = local / 0.85
            let eased = 1.0 - pow(1.0 - p, 3.0)
            let radius = 18.0 + ring.maxR * eased
            let alpha = (1.0 - p) * (1.0 - p) * 0.32
            let center = CGPoint(x: size.width * ring.cx, y: size.height * ring.cy)
            let rect = CGRect(x: center.x - radius, y: center.y - radius, width: radius * 2, height: radius * 2)
            ctx.stroke(
                Path(ellipseIn: rect),
                with: .color(ring.color.opacity(alpha)),
                lineWidth: max(1.0, 3.2 * (1.0 - p))
            )
        }
    }

    private func drawParticles(ctx: inout GraphicsContext, size: CGSize, elapsed: Double) {
        for p in particles {
            let local = elapsed - p.delay
            guard local >= 0, local < p.lifetime else { continue }
            let progress = local / p.lifetime
            let k = p.drag
            let dragFactor = (1.0 - exp(-k * local)) / k
            let x = p.originX * size.width + p.vx * dragFactor
            let y = p.originY * size.height + p.vy * dragFactor + 0.5 * p.gravity * local * local
            guard y < size.height + 40, x > -40, x < size.width + 40 else { continue }

            let fadeIn = min(1.0, local / 0.07)
            let fadeOut = progress > 0.66 ? max(0.0, 1.0 - (progress - 0.66) / 0.34) : 1.0
            let alpha = fadeIn * fadeOut * 0.96
            guard alpha > 0.01 else { continue }

            let angle = p.rotation + p.angularVelocity * local
            let tumble = cos(local * p.flutterFreq + p.flutterPhase)
            let scaleY = max(0.20, abs(tumble))
            let shimmer = tumble > 0.82 ? 1.0 : 0.0

            var particleCtx = ctx
            particleCtx.translateBy(x: x, y: y)
            particleCtx.rotate(by: .radians(angle))
            particleCtx.scaleBy(x: 1.0, y: scaleY)

            let w = p.size
            let h = p.size * p.aspect
            let rect = CGRect(x: -w / 2, y: -h / 2, width: w, height: h)
            let fillColor = shimmer > 0.5 ? Color.white.opacity(0.92 * alpha) : p.color.opacity(alpha)

            switch p.kind {
            case .ribbon:
                let path = Path(roundedRect: rect, cornerRadius: min(w, h) * 0.35)
                particleCtx.fill(path, with: .color(fillColor))
            case .diamond:
                var path = Path()
                path.move(to: CGPoint(x: 0, y: -h * 0.68))
                path.addLine(to: CGPoint(x: w * 0.56, y: 0))
                path.addLine(to: CGPoint(x: 0, y: h * 0.68))
                path.addLine(to: CGPoint(x: -w * 0.56, y: 0))
                path.closeSubpath()
                particleCtx.fill(path, with: .color(fillColor))
            case .star:
                particleCtx.fill(celebrationStarPath(radius: w * 0.62), with: .color(fillColor))
            case .dot:
                let d = min(w, h) * 0.92
                let circle = CGRect(x: -d / 2, y: -d / 2, width: d, height: d)
                particleCtx.fill(Path(ellipseIn: circle), with: .color(fillColor))
            }
        }
    }

    private func fire(seed: UInt64) {
        stopTask?.cancel()
        var rng = FireworksRNG(state: seed == 0 ? 0xCAFE_BABE : seed)
        var created: [Particle] = []
        created.reserveCapacity(148)

        for i in 0..<48 {
            let angle = (Double(i) / 48.0) * 2.0 * .pi + rng.nextDouble(-0.14, 0.14)
            let speed = rng.nextDouble(220, 560)
            created.append(Particle(
                originX: 0.50,
                originY: 0.34,
                vx: cos(angle) * speed,
                vy: sin(angle) * speed - rng.nextDouble(60, 140),
                gravity: rng.nextDouble(240, 380),
                drag: rng.nextDouble(1.3, 2.0),
                size: rng.nextDouble(5.5, 11.0),
                aspect: rng.nextDouble(0.45, 0.95),
                rotation: rng.nextDouble(0, .pi * 2),
                angularVelocity: rng.nextDouble(-9, 9),
                flutterFreq: rng.nextDouble(7, 14),
                flutterPhase: rng.nextDouble(0, .pi * 2),
                color: Self.palette[Int(rng.next() % UInt64(Self.palette.count))],
                kind: Self.pickKind(rng: &rng),
                delay: rng.nextDouble(0, 0.08),
                lifetime: rng.nextDouble(2.3, 3.2)
            ))
        }

        let cannons: [(ox: Double, oy: Double, minDeg: Double, maxDeg: Double)] = [
            (0.08, 0.72, -74, -28),
            (0.92, 0.72, -152, -106),
        ]
        for c in cannons {
            for _ in 0..<32 {
                let deg = rng.nextDouble(c.minDeg, c.maxDeg)
                let rad = deg * .pi / 180.0
                let speed = rng.nextDouble(420, 760)
                created.append(Particle(
                    originX: c.ox,
                    originY: c.oy,
                    vx: cos(rad) * speed,
                    vy: sin(rad) * speed,
                    gravity: rng.nextDouble(290, 440),
                    drag: rng.nextDouble(1.15, 1.85),
                    size: rng.nextDouble(6.5, 12.5),
                    aspect: rng.nextDouble(0.38, 0.78),
                    rotation: rng.nextDouble(0, .pi * 2),
                    angularVelocity: rng.nextDouble(-10, 10),
                    flutterFreq: rng.nextDouble(6, 15),
                    flutterPhase: rng.nextDouble(0, .pi * 2),
                    color: Self.palette[Int(rng.next() % UInt64(Self.palette.count))],
                    kind: (rng.next() % 3 == 0) ? .star : .ribbon,
                    delay: 0.20 + rng.nextDouble(0, 0.14),
                    lifetime: rng.nextDouble(2.4, 3.35)
                ))
            }
        }

        for _ in 0..<36 {
            let angle = rng.nextDouble(0, .pi * 2)
            let speed = rng.nextDouble(140, 380)
            created.append(Particle(
                originX: rng.nextDouble(0.28, 0.72),
                originY: rng.nextDouble(0.18, 0.34),
                vx: cos(angle) * speed,
                vy: sin(angle) * speed - 80,
                gravity: rng.nextDouble(170, 270),
                drag: rng.nextDouble(1.5, 2.3),
                size: rng.nextDouble(5.0, 9.5),
                aspect: 1.0,
                rotation: rng.nextDouble(0, .pi * 2),
                angularVelocity: rng.nextDouble(-6, 6),
                flutterFreq: rng.nextDouble(8, 16),
                flutterPhase: rng.nextDouble(0, .pi * 2),
                color: Self.palette[Int(rng.next() % UInt64(Self.palette.count))],
                kind: (rng.next() % 2 == 0) ? .star : .diamond,
                delay: 0.46 + rng.nextDouble(0, 0.18),
                lifetime: rng.nextDouble(2.1, 3.1)
            ))
        }

        particles = created
        burstStart = Date()
        active = true

        stopTask = Task {
            try? await Task.sleep(for: .seconds(Self.duration + 0.1))
            guard !Task.isCancelled else { return }
            active = false
        }
    }

    private static func pickKind(rng: inout FireworksRNG) -> Kind {
        switch rng.next() % 10 {
        case 0...4: .ribbon
        case 5...6: .star
        case 7...8: .diamond
        default: .dot
        }
    }
}
