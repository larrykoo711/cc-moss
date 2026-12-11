import SwiftUI

/// Raycast-inspired multi-wave Celebration Fireworks & Confetti Finale overlay.
///
/// Orchestrates 3 choreographed waves over 3.8 seconds:
/// 1. `0.00s` — Expanding luminous halo ring + central firework starburst
/// 2. `0.20s` — Twin left/right celebration cannons sweeping glossy 3D-tumbling ribbons inward
/// 3. `0.48s` — High-altitude prismatic sparkle bloom with fluttering gold & coral stars
///
/// Automatically stops its `TimelineView` once complete (0% idle CPU), never intercepts
/// pointer events, and degrades gracefully under macOS Reduce Motion.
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
        // Subtle luminous Raycast-style radial shockwave rings on Wave 1 & Wave 3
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
            ctx.drawLayer { layer in
                layer.opacity = alpha
                layer.stroke(
                    Path(ellipseIn: rect),
                    with: .color(ring.color),
                    lineWidth: max(1.0, 3.2 * (1.0 - p))
                )
            }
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
            // Subtle specular metallic shimmer peak when flat to viewer
            let shimmer = tumble > 0.82 ? 1.0 : 0.0

            ctx.drawLayer { layer in
                layer.opacity = alpha
                layer.translateBy(x: x, y: y)
                layer.rotate(by: .radians(angle))
                layer.scaleBy(x: 1.0, y: scaleY)

                let w = p.size
                let h = p.size * p.aspect
                let rect = CGRect(x: -w / 2, y: -h / 2, width: w, height: h)
                let fillColor = shimmer > 0.5 ? Color.white.opacity(0.92) : p.color

                switch p.kind {
                case .ribbon:
                    let path = Path(roundedRect: rect, cornerRadius: min(w, h) * 0.35)
                    layer.fill(path, with: .color(fillColor))
                case .diamond:
                    var path = Path()
                    path.move(to: CGPoint(x: 0, y: -h * 0.68))
                    path.addLine(to: CGPoint(x: w * 0.56, y: 0))
                    path.addLine(to: CGPoint(x: 0, y: h * 0.68))
                    path.addLine(to: CGPoint(x: -w * 0.56, y: 0))
                    path.closeSubpath()
                    layer.fill(path, with: .color(fillColor))
                case .star:
                    let path = starPath(radius: w * 0.62)
                    layer.fill(path, with: .color(fillColor))
                case .dot:
                    let d = min(w, h) * 0.92
                    let circle = CGRect(x: -d / 2, y: -d / 2, width: d, height: d)
                    layer.fill(Path(ellipseIn: circle), with: .color(fillColor))
                }
            }
        }
    }

    private func starPath(radius r: Double) -> Path {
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

    private func fire(seed: UInt64) {
        stopTask?.cancel()
        var rng = SeededRNG(state: seed == 0 ? 0xCAFE_BABE : seed)
        var created: [Particle] = []
        created.reserveCapacity(148)

        // Wave 1 (0.00s): Central radial firework starburst behind hero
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

        // Wave 2 (0.20s): Twin left & right celebration cannons sweeping inward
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

        // Wave 3 (0.48s): Upper prismatic gold & coral sparkle shower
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

    private static func pickKind(rng: inout SeededRNG) -> Kind {
        switch rng.next() % 10 {
        case 0...4: .ribbon
        case 5...6: .star
        case 7...8: .diamond
        default: .dot
        }
    }

    private struct SeededRNG {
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
}
