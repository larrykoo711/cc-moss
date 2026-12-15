import Foundation
import Testing
@testable import MossKit

@Suite struct SingleInstancePolicyTests {
    @Test func ignoresEmptyOrMissingBundleIdentifier() {
        let peers = [SingleInstancePolicy.RunningApp(pid: 100)]
        #expect(SingleInstancePolicy.existingPeerPID(bundleIdentifier: nil, currentPID: 200, runningApps: peers) == nil)
        #expect(SingleInstancePolicy.existingPeerPID(bundleIdentifier: "", currentPID: 200, runningApps: peers) == nil)
    }

    @Test func returnsNilWhenOnlyCurrentProcessOrTerminatedPeersExist() {
        let apps = [
            SingleInstancePolicy.RunningApp(pid: 200, isTerminated: false),
            SingleInstancePolicy.RunningApp(pid: 101, isTerminated: true),
        ]
        #expect(
            SingleInstancePolicy.existingPeerPID(
                bundleIdentifier: "io.github.larrykoo711.cc-moss",
                currentPID: 200,
                runningApps: apps
            ) == nil
        )
    }

    @Test func findsActivePeerInstance() {
        let apps = [
            SingleInstancePolicy.RunningApp(pid: 101, isTerminated: true),
            SingleInstancePolicy.RunningApp(pid: 200, isTerminated: false),
            SingleInstancePolicy.RunningApp(pid: 150, isTerminated: false),
        ]
        #expect(
            SingleInstancePolicy.existingPeerPID(
                bundleIdentifier: "io.github.larrykoo711.cc-moss",
                currentPID: 200,
                runningApps: apps
            ) == 150
        )
    }

    @Test func derivesScopedNotificationName() {
        let name = SingleInstancePolicy.activationNotificationName(for: "io.github.larrykoo711.cc-moss")
        #expect(name.rawValue == "io.github.larrykoo711.cc-moss.activateExistingInstance")
    }
}
