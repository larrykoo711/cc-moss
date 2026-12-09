import CoreGraphics
import Foundation
import Observation

/// The one tooltip of a window. Timing follows macOS with a deliberate dwell
/// even when warm, so sweeping across controls never causes tooltips to jitter.
@MainActor @Observable
public final class TooltipCenter {
    public private(set) var text: String?
    public private(set) var anchor: CGRect = .zero

    @ObservationIgnored private var owner: UUID?
    @ObservationIgnored private var latest: CGRect = .zero
    @ObservationIgnored private var pending: DispatchWorkItem?
    @ObservationIgnored private var hiddenAt: Date = .distantPast
    @ObservationIgnored private let animate: (Bool, () -> Void) -> Void
    @ObservationIgnored private let delayOverride: TimeInterval?

    public nonisolated static let defaultDelay: TimeInterval = 0.55
    public nonisolated static let minDelay: TimeInterval = 0.35
    public nonisolated static let warmDelay: TimeInterval = 0.22
    public nonisolated static let warmWindow: TimeInterval = 0.5

    public static var delay: TimeInterval {
        let ms = UserDefaults.standard.integer(forKey: "NSInitialToolTipDelay")
        let configured = ms > 0 ? Double(ms) / 1000 : defaultDelay
        return max(configured, minDelay)
    }

    public init(delayOverride: TimeInterval? = nil,
                animate: @escaping (Bool, () -> Void) -> Void = { _, updates in updates() }) {
        self.delayOverride = delayOverride
        self.animate = animate
    }

    public func enter(_ id: UUID, text: String, anchor: CGRect) {
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            hide()
            return
        }
        pending?.cancel()
        owner = id
        latest = anchor
        let warm = self.text != nil || Date().timeIntervalSince(hiddenAt) < Self.warmWindow
        let wait = delayOverride ?? (warm ? Self.warmDelay : Self.delay)
        let work = DispatchWorkItem { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.owner == id else { return }
                self.show(text, self.latest)
            }
        }
        pending = work
        DispatchQueue.main.asyncAfter(deadline: .now() + wait, execute: work)
    }

    /// The control moved while its tooltip is pending or up.
    public func move(_ id: UUID, anchor: CGRect) {
        guard owner == id else { return }
        latest = anchor
        if text != nil { self.anchor = anchor }
    }

    public func leave(_ id: UUID) {
        guard owner == id else { return }
        hide()
    }

    public func hide() {
        pending?.cancel()
        pending = nil
        owner = nil
        if text != nil { hiddenAt = Date() }
        animate(false) { text = nil }
    }

    private func show(_ text: String, _ anchor: CGRect) {
        self.anchor = anchor
        animate(true) { self.text = text }
    }
}
