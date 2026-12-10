import AppKit
import MossKit
import SwiftUI

/// The Continuum mark: a figure eight with a small gap, the project's icon
/// (docs/assets/icon.svg) redrawn as a shape so it can animate later.
struct Continuum: Shape {
    /// The gap, as a fraction of the path, matching the icon's dash pattern.
    var gapStart = 0.695
    var gapEnd = 0.805
    /// How far the gap has travelled along the loop (0...1 wraps around):
    /// animating it makes the mark flow.
    var phase = 0.0

    var animatableData: Double {
        get { phase }
        set { phase = newValue }
    }

    func path(in rect: CGRect) -> Path {
        // The drawn part runs from the gap's end round to its start.
        Self.arc(in: rect, from: gapEnd + phase, to: gapStart + phase)
    }

    /// The whole loop: x = 32 + 27 cos t, y = 32 + 12.9 sin 2t in the icon's 64-unit box.
    static func loop(in rect: CGRect) -> Path {
        Path { p in
            let steps = 160
            for i in 0...steps {
                let t = Double(i) / Double(steps) * 2 * .pi
                let x = (32 + 27 * cos(t)) / 64
                let y = (32 + 12.9 * sin(2 * t)) / 64
                let point = CGPoint(x: rect.minX + x * rect.width, y: rect.minY + y * rect.height)
                i == 0 ? p.move(to: point) : p.addLine(to: point)
            }
        }
    }

    /// The stretch of the loop between two fractions, wrapping past the end.
    static func arc(in rect: CGRect, from: Double, to: Double) -> Path {
        let full = loop(in: rect)
        let a = from - from.rounded(.down)
        let b = to - to.rounded(.down)
        if a < b {
            return full.trimmedPath(from: a, to: b)
        }
        var out = full.trimmedPath(from: a, to: 1)
        out.addPath(full.trimmedPath(from: 0, to: b))
        return out
    }
}

/// The footer mark: flows while the pointer is on it; a click opens
/// cc-moss's own menu (new session, settings, quit), like an app menu.
struct LogoButton: View {
    let version: String
    /// Just the mark, when the action bar is short of room.
    var compact = false
    /// Its menu is open.
    var open = false
    let action: () -> Void
    @State private var hovering = false
    @State private var start = Date()

    var body: some View {
        Button(action: action) {
            HStack(spacing: 7) {
                TimelineView(.animation(paused: !hovering)) { context in
                    let t = context.date.timeIntervalSince(start)
                    Continuum(phase: hovering ? (t / 1.6).truncatingRemainder(dividingBy: 1) : 0)
                        .stroke(style: StrokeStyle(lineWidth: 1.9, lineCap: .round, lineJoin: .round))
                        .foregroundStyle(hovering ? AnyShapeStyle(Theme.brand) : AnyShapeStyle(.secondary))
                        .frame(width: 20, height: 20)
                }
                if !compact {
                    Text("cc-moss \(version)")
                        .font(.system(size: 12))
                        .lineLimit(1)
                        .fixedSize()
                        .foregroundStyle(hovering ? .primary : .secondary)
                }
            }
            .padding(.horizontal, 6)
            .padding(.vertical, 4)
            .background(RoundedRectangle(cornerRadius: 7).fill(hovering || open ? Color.primary.opacity(0.06) : .clear))
            .contentShape(Rectangle())
        }
        .buttonStyle(PressStyle())
        .focusable(false)
        .delayedHover { inside in
            if inside { start = Date() }
            withAnimation(.easeOut(duration: 0.15)) { hovering = inside }
        }
        .tip(L.t("New session, settings, quit", "新会话、设置、退出"))
        .accessibilityLabel(L.t("cc-moss menu", "cc-moss 菜单"))
    }
}

/// A slight press-in, the click feedback every button here shares.
struct PressStyle: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(isEnabled && configuration.isPressed ? 0.96 : 1)
            .opacity(isEnabled && configuration.isPressed ? 0.8 : 1)
            .animation(.easeOut(duration: 0.08), value: configuration.isPressed)
            .handCursor(enabled: isEnabled)
    }
}

private struct NonKeyCursorKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// True only inside floating non-key windows (e.g. Mo's `PetBubble`), where
    /// SwiftUI's native `.pointerStyle` is inactive because the window never becomes key.
    var usesNonKeyCursor: Bool {
        get { self[NonKeyCursorKey.self] }
        set { self[NonKeyCursorKey.self] = newValue }
    }
}

/// Reference-counted hover cursor stack for non-key floating windows
/// (`PetBubble`) and the macOS 14 fallback path where SwiftUI's `.pointerStyle`
/// is inactive or unavailable.
///
/// Tracks hovered regions by token so adjacent zero-gap buttons (where
/// `RowB.onHover(true)` fires before `RowA.onHover(false)`) and child buttons
/// inside a clickable `BubbleHost` never clobber an active cursor.
@MainActor
final class NonKeyCursorStack {
    static let shared = NonKeyCursorStack()

    private struct Entry {
        let token: UUID
        let cursor: NSCursor
    }

    private var entries: [Entry] = []
    /// Base cursor owned by an enclosing non-key host (e.g. `BubbleHost` while
    /// the pointer is inside a clickable message box); `.arrow` otherwise.
    private var hostCursor: NSCursor = .arrow

    func enter(token: UUID, cursor: NSCursor) {
        entries.removeAll { $0.token == token }
        entries.append(Entry(token: token, cursor: cursor))
        apply()
    }

    func leave(token: UUID) {
        let before = entries.count
        entries.removeAll { $0.token == token }
        guard entries.count != before else { return }
        apply()
    }

    func setHostCursor(_ cursor: NSCursor) {
        hostCursor = cursor
        apply()
    }

    func apply() {
        (entries.last?.cursor ?? hostCursor).set()
    }
}

private struct FallbackCursorModifier: ViewModifier {
    let cursor: NSCursor
    let active: Bool
    @State private var token = UUID()
    @State private var hovered = false

    func body(content: Content) -> some View {
        content
            .onHover { inside in
                hovered = inside
                if inside && active {
                    NonKeyCursorStack.shared.enter(token: token, cursor: cursor)
                } else {
                    NonKeyCursorStack.shared.leave(token: token)
                }
            }
            .onChange(of: active) { _, nowActive in
                if hovered && nowActive {
                    NonKeyCursorStack.shared.enter(token: token, cursor: cursor)
                } else {
                    NonKeyCursorStack.shared.leave(token: token)
                }
            }
            .onDisappear {
                hovered = false
                NonKeyCursorStack.shared.leave(token: token)
            }
    }
}

private struct HandCursorModifier: ViewModifier {
    let enabled: Bool
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.usesNonKeyCursor) private var usesNonKeyCursor

    private var active: Bool { enabled && isEnabled }

    @ViewBuilder func body(content: Content) -> some View {
        if #available(macOS 15.0, *), !usesNonKeyCursor {
            // Pure native pointerStyle in key windows (Panel, Settings, Sheets).
            // Combining `.pointerStyle` with imperative `NSCursor.set()` inside
            // `.onContinuousHover` causes AppKit cursor-rect reconciliation to
            // fight SwiftUI and visibly flicker the pointer on macOS 15+.
            content.pointerStyle(active ? .link : .default)
        } else {
            content.modifier(FallbackCursorModifier(cursor: .pointingHand, active: active))
        }
    }
}

private struct ExplicitCursorModifier: ViewModifier {
    let cursor: NSCursor
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.usesNonKeyCursor) private var usesNonKeyCursor

    @ViewBuilder func body(content: Content) -> some View {
        if #available(macOS 15.0, *), !usesNonKeyCursor {
            content.pointerStyle(isEnabled ? Self.pointerStyle(for: cursor) : .default)
        } else {
            content.modifier(FallbackCursorModifier(cursor: cursor, active: isEnabled))
        }
    }

    @available(macOS 15.0, *)
    private static func pointerStyle(for cursor: NSCursor) -> PointerStyle {
        if cursor == .pointingHand { return .link }
        if cursor == .iBeam { return .horizontalText }
        if cursor == .openHand { return .grabIdle }
        if cursor == .closedHand { return .grabActive }
        return .default
    }
}

extension View {
    /// A specific pointer while hovering, using native `.pointerStyle` on macOS 15+
    /// in key windows so AppKit cursor rects never flicker.
    func cursor(_ cursor: NSCursor) -> some View {
        modifier(ExplicitCursorModifier(cursor: cursor))
    }

    /// The pointing hand while the pointer is over something you can click.
    func handCursor(enabled: Bool = true) -> some View {
        modifier(HandCursorModifier(enabled: enabled))
    }
}

/// A button inside the floating action pill: highlight on hover, press-in
/// on click, and its key caps light up when the shortcut fires.
struct PillButton<Label: View>: View {
    let action: () -> Void
    @ViewBuilder let label: () -> Label
    @State private var hovering = false
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        Button(action: action) {
            // A capsule inside the capsule, the same inset all round, so the
            // hover shape follows the pill's curve instead of cutting into it.
            label()
                .padding(.horizontal, 9)
                .frame(height: 26)
                .background(
                    Capsule().fill(hovering ? Theme.selection(scheme) : .clear)
                )
                .contentShape(Rectangle())
        }
        .buttonStyle(PressStyle())
        .focusable(false)
        .delayedHover { inside in withAnimation(.easeOut(duration: 0.12)) { hovering = inside } }
    }
}
