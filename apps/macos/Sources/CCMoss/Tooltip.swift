import AppKit
import MossKit
import SwiftUI

/// Shared hover dwell timing across the whole macOS app so sweeping the pointer
/// across rows, buttons, badges, or tooltips never triggers jittery re-renders.
enum HoverTiming {
    /// Buttons, chips, pills, cards, sidebar tabs, and menu items.
    static let control: Duration = .milliseconds(90)
    /// Session rows revealing inline action buttons and the pin icon.
    static let row: Duration = .milliseconds(120)
    /// Mention preview card dwell on first open.
    static let mentionInitial: Duration = .milliseconds(380)
    /// Mention preview card dwell when switching from another open card.
    static let mentionSwitch: Duration = .milliseconds(260)
    /// Mention preview card hide grace while moving pointer onto the card.
    static let mentionHideGrace: Duration = .milliseconds(250)
    /// Tooltip initial dwell (or system `NSInitialToolTipDelay`, floored at 0.35s).
    static let tooltipDefault: TimeInterval = TooltipCenter.defaultDelay
    static let tooltipMin: TimeInterval = TooltipCenter.minDelay
    /// Tooltip dwell when another tooltip was recently shown (never 0ms instant).
    static let tooltipWarm: TimeInterval = TooltipCenter.warmDelay
}

extension View {
    /// Debounced hover: delays entering by `enterDelay` so sweeping the pointer
    /// across controls never flickers hover states; leaving fires immediately.
    func delayedHover(
        _ enterDelay: Duration = HoverTiming.control,
        animation: Animation? = nil,
        perform action: @escaping (Bool) -> Void
    ) -> some View {
        modifier(DelayedHover(enterDelay: enterDelay, animation: animation, action: action))
    }

    /// Our tooltip instead of the system's yellow box: a small rounded card
    /// in the panel's colours, drawn in the window's own top layer (see
    /// `tooltipLayer()`), so no scroll area clips it and no extra window
    /// shows its frame. VoiceOver reads the same words as a hint.
    func tip(_ text: String) -> some View {
        modifier(Tip(text: text))
    }

    /// Where a window's tooltips are drawn; put it on the window's root view.
    func tooltipLayer() -> some View {
        modifier(TooltipLayer())
    }
}

private struct DelayedHover: ViewModifier {
    let enterDelay: Duration
    let animation: Animation?
    let action: (Bool) -> Void
    @State private var active = false
    @State private var pending: Task<Void, Never>?

    func body(content: Content) -> some View {
        content
            .onHover { inside in
                pending?.cancel()
                pending = nil
                if inside {
                    guard !active else { return }
                    pending = Task { @MainActor in
                        try? await Task.sleep(for: enterDelay)
                        guard !Task.isCancelled else { return }
                        active = true
                        emit(true)
                    }
                } else if active {
                    active = false
                    emit(false)
                }
            }
            .onDisappear {
                pending?.cancel()
                pending = nil
                if active {
                    active = false
                    emit(false)
                }
            }
    }

    private func emit(_ value: Bool) {
        if let animation {
            withAnimation(animation) { action(value) }
        } else {
            action(value)
        }
    }
}

private struct TooltipCenterKey: EnvironmentKey {
    static let defaultValue: TooltipCenter? = nil
}

extension EnvironmentValues {
    var tooltips: TooltipCenter? {
        get { self[TooltipCenterKey.self] }
        set { self[TooltipCenterKey.self] = newValue }
    }
}

private struct Tip: ViewModifier {
    let text: String
    @State private var id = UUID()
    @State private var frame: CGRect = .zero
    @Environment(\.tooltips) private var center

    func body(content: Content) -> some View {
        content
            // Tracks moves as well as resizes: a GeometryReader only reruns on
            // a size change, so a control that fades in on hover (a row's
            // trailing buttons) kept the spot it first appeared at.
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(TooltipLayer.space)) } action: { f in
                frame = f
                center?.move(id, anchor: f)
            }
            .onHover { inside in
                guard let center else { return }
                if inside { center.enter(id, text: text, anchor: frame) } else { center.leave(id) }
            }
            .simultaneousGesture(TapGesture().onEnded { center?.hide() })
            .onDisappear { center?.leave(id) }
            .accessibilityHint(text)
    }
}

private final class TooltipMotionBox {
    var reduceMotion = false
}

private struct TooltipLayer: ViewModifier {
    static let space = "cc-moss.tooltips"
    @State private var motionBox: TooltipMotionBox
    @State private var center: TooltipCenter
    @State private var cardSize: CGSize = .zero
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    init() {
        let box = TooltipMotionBox()
        _motionBox = State(initialValue: box)
        _center = State(initialValue: TooltipCenter { showing, updates in
            if box.reduceMotion {
                updates()
            } else {
                withAnimation(.easeOut(duration: showing ? 0.12 : 0.08), updates)
            }
        })
    }

    func body(content: Content) -> some View {
        content
            .coordinateSpace(name: Self.space)
            .environment(\.tooltips, center)
            .onAppear { motionBox.reduceMotion = reduceMotion }
            .onChange(of: reduceMotion) { _, next in motionBox.reduceMotion = next }
            .overlay(alignment: .topLeading) {
                GeometryReader { g in
                    if let text = center.text {
                        TooltipCard(text: text)
                            .id(text)
                            .onGeometryChange(for: CGSize.self) { $0.size } action: { cardSize = $0 }
                            .offset(position(in: g.size))
                            .transaction { $0.animation = nil }
                            .transition(reduceMotion ? .identity : .opacity)
                    }
                }
                .allowsHitTesting(false)
            }
    }

    /// Centred under the control; above it when there is no room below;
    /// always inside the window with a small margin.
    private func position(in bounds: CGSize) -> CGSize {
        let a = center.anchor
        let margin: CGFloat = 8
        var x = a.midX - cardSize.width / 2
        var y = a.maxY + 6
        if y + cardSize.height > bounds.height - margin { y = a.minY - cardSize.height - 6 }
        y = min(max(y, margin), max(margin, bounds.height - cardSize.height - margin))
        x = min(max(x, margin), max(margin, bounds.width - cardSize.width - margin))
        return CGSize(width: x, height: y)
    }
}

/// The card: small type, the panel's raised surface, a hairline and a soft
/// shadow; long text wraps at 240 pt.
private struct TooltipCard: View {
    let text: String
    @Environment(\.colorScheme) private var scheme

    /// One width for the text and its card: the text's natural width, at
    /// most 240 pt (measured, so wrapping and background always agree).
    private var width: CGFloat {
        let font = NSFont.systemFont(ofSize: 12)
        let natural = (text as NSString).size(withAttributes: [.font: font]).width
        return min(ceil(natural) + 1, 240)
    }

    var body: some View {
        Text(text)
            .font(.system(size: 12))
            .foregroundStyle(.primary)
            .lineSpacing(2)
            .multilineTextAlignment(.leading)
            .frame(width: width, alignment: .leading)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Theme.raised(scheme)))
            .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(Theme.hairline(scheme)))
            .shadow(color: .black.opacity(scheme == .dark ? 0.35 : 0.10), radius: 5, y: 2)
            .fixedSize()
    }
}
