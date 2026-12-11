import SwiftUI

/// Raycast-inspired celebration fireworks & confetti burst overlay rendered on a
/// lightweight 60fps SwiftUI `Canvas`.
///
/// - Fires dual angled starburst fountains + a central shimmer pop when `trigger`
///   increments (> 0), using realistic radial velocity, exponential air drag,
///   gravity, 3D tumble foreshortening, and gentle fade-out.
/// - Stops its `TimelineView` cleanly after `3.2s` so idle CPU drops to 0%.
/// - Always `.allowsHitTesting(false)` and respects `accessibilityReduceMotion`.
struct ConfettiCelebrationView: View {
    /// Increment to fire a fresh celebration burst (0 = dormant).
    let trigger: Int
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var startedAt: Date?
    @State private var particles: [Particle] = []
    @State private var active = false

    private static let duration: Double = 3.1

    private enum ShapeKind: CaseIterable {
        case ribbon
        case dot
        case diamond
    }

    private struct Particle {
        let originX: CGFloat // 0...1 relative to canvas width
        let originY: CGFloat // 0...1 relative to canvas height
        let vx: CGFloat
        let vy: CGFloat
        let gravity: CGFloat
        let drag: CGFloat
        let width: CGFloat
        let height: CGFloat
        let color: Color
        let kind: ShapeKind
        let spinSpeed: Double
        let flipSpeed: Double
        let phase: Double
        let driftAmp: CGFloat
        let driftFreq: Double
        let delay: Double
    }

    private static let palette: [Color] = [
        Theme.brand,                                // #FF5A3C warm coral
        Color(red: 0.98, green: 0.72, blue: 0.22),  // celebration gold
        Color(red: 0.10, green: 0.72, blue: 0.65),  // fresh mint teal
        Color(red: 0.42, green: 0.44, blue: 0.96),  // electric indigo
        Color(red: 0.95, green: 0.36, blue: 0.58),  // vibrant rose
        Color(red: 0.99, green: 0.95, blue: 0.84),  // warm pearl
    ]

    var body: some View {
        Group {
            if active, let startedAt {
                if reduceMotion {
                    reduceMotionHalo
                } else {
                    TimelineView(.animation(minimumInterval: 1.0 / 60.0, paused: !active)) { timeline in
                        let elapsed = timeline.date.timeIntervalSince(startedAt)
                        Canvas { ctx, size in
                            guard elapsed >= 0, elapsed <= Self.duration else { return }
                            drawParticles(in: &ctx, size: size, elapsed: elapsed)
                        }
                    }
                }
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .onChange(of: trigger, initial: true) { _, newValue in
            guard newValue > 0 else { return }
            fire(seed: UInt64(newValue) &* 0x9E37_79B9_7F4A_7C15 ^ 0x517C_C1B7_2722_0A95)
        }
    }

    private var reduceMotionHalo: some View {
        RadialGradient(
            colors: [
                Theme.brand.opacity(0.18),
                Color(red: 0.98, green: 0.72, blue: 0.22).opacity(0.08),
                .clear,
            ],
            center: .center,
            startRadius: 20,
            endRadius: 340
        )
        .transition(.opacity)
    }

    private func fire(seed: UInt64) {
        particles = Self.generateParticles(seed: seed)
        startedAt = Date()
        active = true
        let currentTrigger = trigger
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(Int((Self.duration + 0.15) * 1000)))
            if trigger == currentTrigger {
                active = false
            }
        }
    }

    private func drawParticles(in ctx: inout GraphicsContext, size: CGSize, elapsed: Double) {
        for p in particles {
            let t = elapsed - p.delay
            guard t > 0 else { continue }
            let life = Self.duration - p.delay
            guard t < life else { continue }

            // Air-dragged displacement: x(t) = x0 + vx * (1 - e^(-k*t)) / k
            let k = Double(p.drag)
            let dragFactor = CGFloat((1.0 - exp(-k * t)) / k)
            let x = p.originX * size.width
                + p.vx * dragFactor
                + sin(t * p.driftFreq + p.phase) * p.driftAmp * CGFloat(min(1.0, t * 1.4))
            let y = p.originY * size.height
                + p.vy * dragFactor
                + 0.5 * p.gravity * CGFloat(t * t)

            guard x > -30, x < size.width + 30, y > -40, y < size.height + 40 else { continue }

            let progress = t / life
            let fadeIn = min(1.0, t / 0.08)
            let fadeOut = progress > 0.58 ? max(0.0, 1.0 - (progress - 0.58) / 0.42) : 1.0
            let alpha = fadeIn * fadeOut * fadeOut

            let angle = Angle.radians(p.phase + t * p.spinSpeed)
            let tumble = max(0.22, abs(cos(p.phase + t * p.flipSpeed)))

            ctx.drawLayer { layer in
                layer.opacity = alpha
                layer.translateBy(x: x, y: y)
                layer.rotate(by: angle)
                layer.scaleBy(x: 1.0, y: tumble)

                switch p.kind {
                case .ribbon:
                    let rect = CGRect(x: -p.width / 2, y: -p.height / 2, width: p.width, height: p.height)
                    layer.fill(Path(roundedRect: rect, cornerRadius: 1.5), with: .color(p.color))
                case .dot:
                    let r = p.width * 0.52
                    let rect = CGRect(x: -r, y: -r, width: r * 2, height: r * 2)
                    layer.fill(Path(ellipseIn: rect), with: .color(p.color))
                case .diamond:
                    let w = p.width * 0.65
                    let h = p.height * 0.65
                    var path = Path()
                    path.move(to: CGPoint(x: 0, y: -h))
                    path.addLine(to: CGPoint(x: w, y: 0))
                    path.addLine(to: CGPoint(x: 0, y: h))
                    path.addLine(to: CGPoint(x: -w, y: 0))
                    path.closeSubpath()
                    layer.fill(path, with: .color(p.color))
                }
            }
        }
    }

    private static func generateParticles(seed: UInt64) -> [Particle] {
        var rng = SplitMix64(state: seed == 0 ? 0x1234_5678_9ABC_DEF0 : seed)
        var out: [Particle] = []
        out.reserveCapacity(92)

        // 3 coordinated starburst origins: left cannon, right cannon, and a delayed center crown pop.
        let emitters: [(ox: CGFloat, oy: CGFloat, count: Int, minDeg: Double, maxDeg: Double, delay: Double)] = [
            (0.28, 0.56, 34, -135, -35, 0.00),
            (0.72, 0.56, 34, -145, -45, 0.06),
            (0.50, 0.34, 24, -180, 180, 0.22),
        ]

        for emitter in emitters {
            for _ in 0..<emitter.count {
                let deg = rng.range(emitter.minDeg, emitter.maxDeg)
                let rad = deg * .pi / 180.0
                let speed = CGFloat(rng.range(240, 620))
                let kindIndex = Int(rng.next() % 10)
                let kind: ShapeKind = kindIndex < 6 ? .ribbon : (kindIndex < 8 ? .diamond : .dot)
                let color = palette[Int(rng.next() % UInt64(palette.count))]
                let w = CGFloat(rng.range(5.5, 10.5))
                let h = kind == .ribbon ? CGFloat(rng.range(3.2, 5.4)) : w

                out.append(Particle(
                    originX: emitter.ox + CGFloat(rng.range(-0.03, 0.03)),
                    originY: emitter.oy + CGFloat(rng.range(-0.03, 0.03)),
                    vx: cos(rad) * speed,
                    vy: sin(rad) * speed,
                    gravity: CGFloat(rng.range(260, 420)),
                    drag: CGFloat(rng.range(1.6, 2.5)),
                    width: w,
                    height: h,
                    color: color,
                    kind: kind,
                    spinSpeed: rng.range(-8.5, 8.5),
                    flipSpeed: rng.range(4.0, 11.0),
                    phase: rng.range(0, .pi * 2),
                    driftAmp: CGFloat(rng.range(8, 26)),
                    driftFreq: rng.range(2.2, 5.0),
                    delay: emitter.delay + rng.range(0.0, 0.14)
                ))
            }
        }
        return out
    }

    private struct SplitMix64 {
        var state: UInt64
        mutating func next() -> UInt64 {
            state &+= 0x9E37_79B9_7F4A_7C15
            var z = state
            z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
            z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
            return z ^ (z >> 31)
        }
        mutating func unit() -> Double {
            Double(next() >> 11) / Double(1 << 53)
        }
        mutating func range(_ lo: Double, _ hi: Double) -> Double {
            lo + (hi - lo) * unit()
        }
    }
}
