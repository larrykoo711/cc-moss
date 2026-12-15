import Foundation

/// Pure decision logic for keeping at most one live app-bundle instance of
/// cc-moss running at a time, while leaving bare CLI / test-runner processes
/// (with no bundle identifier) unaffected.
public enum SingleInstancePolicy {
    public struct RunningApp: Equatable, Sendable {
        public var pid: Int32
        public var isTerminated: Bool

        public init(pid: Int32, isTerminated: Bool = false) {
            self.pid = pid
            self.isTerminated = isTerminated
        }
    }

    /// Returns the PID of another active instance to hand off to, or `nil`
    /// when this process is the sole instance (or has no bundle identifier).
    public static func existingPeerPID(
        bundleIdentifier: String?,
        currentPID: Int32,
        runningApps: [RunningApp]
    ) -> Int32? {
        guard let bundleIdentifier, !bundleIdentifier.isEmpty else { return nil }
        return runningApps.first { $0.pid != currentPID && !$0.isTerminated }?.pid
    }

    /// Distributed notification name posted by a duplicate launch so the
    /// primary instance brings its panel or onboarding window forward.
    public static func activationNotificationName(for bundleIdentifier: String) -> Notification.Name {
        Notification.Name("\(bundleIdentifier).activateExistingInstance")
    }
}
