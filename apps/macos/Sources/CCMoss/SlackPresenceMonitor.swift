import CoreGraphics
import Foundation
import MossKit

/// Lightweight macOS presence monitor for Slack auto-routing.
///
/// Observes screen lock/unlock (`DistributedNotificationCenter`) and input idle time
/// (`CGEventSource.secondsSinceLastEventType`, requiring no extra TCC permission) and writes
/// `<stateDir>/desktop/presence.json` while Slack and `slack.presence_route` are enabled.
@MainActor
final class SlackPresenceMonitor {
    static let shared = SlackPresenceMonitor()

    private static let screenLockedName = Notification.Name("com.apple.screenIsLocked")
    private static let screenUnlockedName = Notification.Name("com.apple.screenIsUnlocked")

    private(set) var state: SlackPresenceState = .activeAtMac
    private var enabled = false
    private var awayAfterMinutes = SlackPresenceEvaluator.defaultAwayAfterMinutes
    private var stateDirProvider: (() -> String?)?
    private var screenLocked = false
    private var observers: [NSObjectProtocol] = []
    private var timer: Timer?
    private var lastWrittenState: SlackPresenceState?
    private var lastWrittenAt: Date = .distantPast

    func attach(stateDirProvider: @escaping () -> String?) {
        self.stateDirProvider = stateDirProvider
        if enabled {
            evaluateNow(forceWrite: true)
        }
    }

    /// Re-reads Slack config from the CLI and updates/starts or stops monitoring immediately.
    func refresh(using client: MossClient?, stateDirProvider: (() -> String?)? = nil) {
        if let stateDirProvider {
            self.stateDirProvider = stateDirProvider
        }
        guard let client else { return }
        Task { @MainActor [weak self] in
            let cfg = await client.slackConfig()
            self?.update(enabled: cfg.enabled && cfg.presenceRoute, awayAfterMinutes: cfg.awayAfterMinutes)
        }
    }

    func update(enabled: Bool, awayAfterMinutes: Int) {
        self.awayAfterMinutes = max(1, awayAfterMinutes)
        if enabled == self.enabled {
            if enabled {
                evaluateNow(forceWrite: true)
            } else {
                removePresenceFile()
            }
            return
        }
        self.enabled = enabled
        if enabled {
            startWatching()
            evaluateNow(forceWrite: true)
        } else {
            stopWatching()
            state = .activeAtMac
            lastWrittenState = nil
            lastWrittenAt = .distantPast
            removePresenceFile()
        }
    }

    func stop() {
        enabled = false
        stopWatching()
        state = .activeAtMac
        lastWrittenState = nil
        lastWrittenAt = .distantPast
        removePresenceFile()
    }

    private func removePresenceFile() {
        guard let stateDir = stateDirProvider?(), !stateDir.isEmpty else { return }
        SlackPresenceStore.remove(stateDir: stateDir)
    }

    private func startWatching() {
        if observers.isEmpty {
            let center = DistributedNotificationCenter.default()
            observers.append(center.addObserver(forName: Self.screenLockedName, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.screenLocked = true
                    self?.evaluateNow(forceWrite: true)
                }
            })
            observers.append(center.addObserver(forName: Self.screenUnlockedName, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.screenLocked = false
                    self?.evaluateNow(forceWrite: true)
                }
            })
        }
        if timer == nil {
            timer = Timer.scheduledTimer(withTimeInterval: 30, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.evaluateNow(forceWrite: false)
                }
            }
        }
    }

    private func stopWatching() {
        timer?.invalidate()
        timer = nil
        let center = DistributedNotificationCenter.default()
        observers.forEach { center.removeObserver($0) }
        observers.removeAll()
    }

    func evaluateNow(forceWrite: Bool) {
        guard enabled else { return }
        let idle = Self.systemIdleSeconds()
        let next = SlackPresenceEvaluator.evaluate(
            idleSeconds: idle,
            screenLocked: screenLocked,
            awayAfterMinutes: awayAfterMinutes
        )
        state = next
        let now = Date()
        let shouldWrite = forceWrite
            || lastWrittenState != next
            || now.timeIntervalSince(lastWrittenAt) >= 60
        guard shouldWrite, let stateDir = stateDirProvider?(), !stateDir.isEmpty else { return }
        let hint = SlackPresenceHint(
            state: next,
            routeToSlack: SlackPresenceEvaluator.shouldRouteToSlack(state: next, presenceRouteEnabled: enabled),
            idleSeconds: idle,
            awayAfterMinutes: awayAfterMinutes,
            now: now
        )
        if (try? SlackPresenceStore.write(hint, stateDir: stateDir)) != nil {
            lastWrittenState = next
            lastWrittenAt = now
        }
    }

    private static func systemIdleSeconds() -> Double {
        guard let anyInput = CGEventType(rawValue: ~0) else { return 0 }
        let seconds = CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: anyInput)
        return seconds.isFinite ? max(0, seconds) : 0
    }
}
