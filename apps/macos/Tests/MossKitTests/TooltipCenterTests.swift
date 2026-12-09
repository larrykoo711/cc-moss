import CoreGraphics
import Foundation
import Testing
@testable import MossKit

@Suite struct TooltipCenterTests {
    @MainActor
    @Test func emptyAndWhitespaceTipsAreIgnoredAndHideExistingTip() async throws {
        let center = TooltipCenter(delayOverride: 0.01)
        let first = UUID()
        let second = UUID()
        let rect = CGRect(x: 10, y: 20, width: 80, height: 24)

        // Empty tip never schedules or shows anything.
        center.enter(first, text: "", anchor: rect)
        try await Task.sleep(for: .milliseconds(35))
        #expect(center.text == nil)

        // Whitespace-only tip is also ignored.
        center.enter(first, text: "   \n\t  ", anchor: rect)
        try await Task.sleep(for: .milliseconds(35))
        #expect(center.text == nil)

        // Valid tip shows normally.
        center.enter(first, text: "Copy path", anchor: rect)
        try await Task.sleep(for: .milliseconds(35))
        #expect(center.text == "Copy path")
        #expect(center.anchor == rect)

        // Entering an empty tip on another control hides the currently shown tip instead of keeping stale text.
        center.enter(second, text: "  ", anchor: .zero)
        #expect(center.text == nil)
        try await Task.sleep(for: .milliseconds(35))
        #expect(center.text == nil)
    }
}
