import Foundation
import Testing
@testable import MossKit

@Suite struct PanelPlacementTests {
    // The built-in screen at the origin, an external one to its left (as in
    // the cold-start report).
    let builtIn = PanelPlacement.Screen(frame: CGRect(x: 0, y: 0, width: 1512, height: 982),
                                        visible: CGRect(x: 0, y: 0, width: 1512, height: 944))
    let external = PanelPlacement.Screen(frame: CGRect(x: -2560, y: 0, width: 2560, height: 1440),
                                         visible: CGRect(x: -2560, y: 0, width: 2560, height: 1415))
    let size = CGSize(width: 476, height: 460)

    @Test func underTheIconWhenItIsLaidOut() {
        // The icon in the menu bar: left edges lined up, just under the bar.
        let icon = CGRect(x: 800, y: 952, width: 24, height: 24)
        let f = PanelPlacement.frame(anchor: icon, screens: [builtIn, external], mouse: .zero, size: size)
        #expect(f.minX == 800)
        #expect(f.maxY == builtIn.visible.maxY)
    }

    @Test func anEmptyIconFrameFallsBackToTheTopRightUnderThePointer() {
        let f = PanelPlacement.frame(anchor: .zero, screens: [builtIn, external],
                                     mouse: CGPoint(x: -1000, y: 700), size: size)
        #expect(external.visible.contains(f))
        #expect(f.maxX == external.visible.maxX - 8)
        #expect(f.maxY == external.visible.maxY - 8)
    }

    @Test func noIconAndNoScreenUnderThePointerUsesTheMainScreen() {
        let f = PanelPlacement.frame(anchor: nil, screens: [builtIn, external], mouse: CGPoint(x: 9999, y: 9999), size: size)
        #expect(builtIn.visible.contains(f))
    }

    /// What the cold start gave: a small rectangle at the bottom left, not
    /// in any menu bar.
    @Test func anIconNotInAMenuBarIsNotUsed() {
        let f = PanelPlacement.frame(anchor: CGRect(x: 8, y: 0, width: 24, height: 22), screens: [builtIn],
                                     mouse: CGPoint(x: 100, y: 100), size: size)
        #expect(f.maxY == builtIn.visible.maxY - 8, "the top right, not the bottom left")
        #expect(f.maxX == builtIn.visible.maxX - 8)
    }

    @Test func anIconOffEveryScreenIsNotUsed() {
        let f = PanelPlacement.frame(anchor: CGRect(x: 8, y: -500, width: 24, height: 24), screens: [builtIn],
                                     mouse: CGPoint(x: 100, y: 100), size: size)
        #expect(builtIn.visible.contains(f), "the cold-start frame below every screen never happens again")
    }

    @Test func aPanelThatWouldSpillIsKeptInside() {
        // An icon near the right edge: the panel slides left to fit.
        let icon = CGRect(x: 1500, y: 955, width: 10, height: 24)
        let f = PanelPlacement.frame(anchor: icon, screens: [builtIn], mouse: .zero, size: size)
        #expect(f.maxX <= builtIn.visible.maxX - 8)
        #expect(builtIn.visible.contains(f))
    }

    @Test func targetScreenAndPlacementAlwaysPickTheSameMonitor() {
        let screens = [builtIn, external]

        // 1. Valid icon on external display wins even if pointer sits on built-in display.
        let externalIcon = CGRect(x: -400, y: 1416, width: 24, height: 24)
        let t1 = PanelPlacement.target(anchor: externalIcon, screens: screens, mouse: CGPoint(x: 200, y: 200))
        #expect(t1?.screen == external)
        #expect(PanelPlacement.targetScreen(anchor: externalIcon, screens: screens, mouse: CGPoint(x: 200, y: 200)) == external)
        let f1 = PanelPlacement.frame(anchor: externalIcon, screens: screens, mouse: CGPoint(x: 200, y: 200), size: size)
        #expect(external.visible.contains(f1))

        // 2. Cold-start bottom-left invalid icon falls back to pointer's display (external).
        let invalidIcon = CGRect(x: 8, y: 0, width: 24, height: 22)
        let t2 = PanelPlacement.target(anchor: invalidIcon, screens: screens, mouse: CGPoint(x: -1000, y: 700))
        #expect(t2?.screen == external)
        #expect(t2?.usableAnchor == nil)
        let f2 = PanelPlacement.frame(anchor: invalidIcon, screens: screens, mouse: CGPoint(x: -1000, y: 700), size: size)
        #expect(external.visible.contains(f2))

        // 3. Nil icon + pointer off all screens picks main screen (builtIn) consistently.
        let t3 = PanelPlacement.target(anchor: nil, screens: screens, mouse: CGPoint(x: 9999, y: 9999))
        #expect(t3?.screen == builtIn)
        let f3 = PanelPlacement.frame(anchor: nil, screens: screens, mouse: CGPoint(x: 9999, y: 9999), size: size)
        #expect(builtIn.visible.contains(f3))
    }

    @Test func heightSpecAndPlacementStayInsideDockedMonitor() {
        let dockedExternal = PanelPlacement.Screen(
            frame: CGRect(x: -2560, y: 0, width: 2560, height: 1440),
            visible: CGRect(x: -2560, y: 70, width: 2560, height: 1345)
        )
        let icon = CGRect(x: -500, y: 1416, width: 24, height: 24)
        let resolved = PanelPlacement.target(anchor: icon, screens: [builtIn, dockedExternal], mouse: .zero)
        #expect(resolved?.screen == dockedExternal)
        guard let resolved else { return }

        let spec = PanelHeightSpec.resolve(
            page: .sessions,
            chromeHeight: 150,
            bodyHeight: 1500,
            visibleFrame: resolved.screen.visible,
            anchorTopY: resolved.anchorTopY
        )
        let placed = PanelPlacement.frame(
            anchor: icon,
            screens: [builtIn, dockedExternal],
            mouse: .zero,
            size: CGSize(width: 556, height: spec.targetHeight)
        )
        #expect(dockedExternal.visible.contains(placed))
        #expect(placed.maxY == resolved.anchorTopY)
        #expect(placed.minY >= dockedExternal.visible.minY + CGFloat(PanelHeightSpec.bottomInset))
    }
}
