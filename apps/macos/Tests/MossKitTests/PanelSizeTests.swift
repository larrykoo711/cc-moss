import Foundation
import Testing
@testable import MossKit

@Suite struct PanelSizeTests {
    @Test func threeSizesByCount() {
        #expect(PanelSize.tier(count: 0, previous: nil) == .compact)
        #expect(PanelSize.tier(count: 4, previous: nil) == .compact)
        #expect(PanelSize.tier(count: 5, previous: nil) == .regular)
        #expect(PanelSize.tier(count: 9, previous: nil) == .regular)
        #expect(PanelSize.tier(count: 10, previous: nil) == .tall)
    }

    @Test func upAtOnce() {
        #expect(PanelSize.tier(count: 5, previous: .compact) == .regular)
        #expect(PanelSize.tier(count: 12, previous: .compact) == .tall)
    }

    @Test func downOnlyTwoBelow() {
        #expect(PanelSize.tier(count: 4, previous: .regular) == .regular, "4 ↔ 5 doesn't flap")
        #expect(PanelSize.tier(count: 3, previous: .regular) == .compact)
        #expect(PanelSize.tier(count: 9, previous: .tall) == .tall)
        #expect(PanelSize.tier(count: 8, previous: .tall) == .regular)
        #expect(PanelSize.tier(count: 2, previous: .tall) == .compact)
    }

    @Test func fixedSizes() {
        #expect(PanelSize.height(.compact, visible: 1000) == 460)
        #expect(PanelSize.height(.regular, visible: 1000) == 580)
    }

    @Test func tallIsSeventyPercentWithinLimits() {
        #expect(PanelSize.height(.tall, visible: 1100) == 770, "70%")
        #expect(PanelSize.height(.tall, visible: 2000) == 900, "at most 900 on a big screen")
        #expect(PanelSize.height(.tall, visible: 900) == 720, "at least 720")
    }

    @Test func aSmallScreenCaps() {
        #expect(PanelSize.height(.tall, visible: 700) == 620, "screen less 80")
        #expect(PanelSize.height(.regular, visible: 600) == 520)
        #expect(PanelSize.height(.compact, visible: 450) == 420, "never below 420")
    }

    @Test func mossPageAdaptsCompactPanelHeightForStewardAndHost() {
        // Compact panel (few sessions) stays compact on Sessions, expands on Moss.
        #expect(PanelSize.height(.compact, visible: 1000, onMossPage: false, isMossHostMode: true) == 460)
        #expect(PanelSize.height(.compact, visible: 1000, onMossPage: true, isMossHostMode: false) == 580)
        #expect(PanelSize.height(.compact, visible: 1000, onMossPage: true, isMossHostMode: true) == 700)

        // Regular panel expands to 700 for Host mode, stays 580 for Steward.
        #expect(PanelSize.height(.regular, visible: 1000, onMossPage: true, isMossHostMode: false) == 580)
        #expect(PanelSize.height(.regular, visible: 1000, onMossPage: true, isMossHostMode: true) == 700)

        // Tall panel already exceeds the Moss floor and never shrinks.
        #expect(PanelSize.height(.tall, visible: 1200, onMossPage: true, isMossHostMode: true) == 840)

        // Small laptop screen caps safely at visible - 80.
        #expect(PanelSize.height(.compact, visible: 720, onMossPage: true, isMossHostMode: true) == 640)
    }
}

@Suite struct PanelHeightSpecTests {
    private let macbook13Visible = CGRect(x: 0, y: 50, width: 1280, height: 708)       // 13" Air w/ Dock
    private let macbook14Docked = CGRect(x: 0, y: 70, width: 1512, height: 874)        // 14" MBP w/ Dock
    private let macbook14Full = CGRect(x: 0, y: 0, width: 1512, height: 944)           // 14" MBP Dock auto-hide
    private let macbook16Full = CGRect(x: 0, y: 0, width: 1728, height: 1040)          // 16" MBP
    private let external5K = CGRect(x: -2560, y: 0, width: 2560, height: 1415)         // 27" 5K external
    private let tinyDisplay = CGRect(x: 0, y: 50, width: 1280, height: 460)            // Cramped scaled display

    @Test func smartDefaultScalesMonotonicallyAcrossDisplaysWithinGoldenBand() {
        let hTiny = PanelHeightSpec.defaultHeight(visibleFrame: tinyDisplay, anchorTopY: tinyDisplay.maxY)
        let h13 = PanelHeightSpec.defaultHeight(visibleFrame: macbook13Visible, anchorTopY: macbook13Visible.maxY)
        let h14Docked = PanelHeightSpec.defaultHeight(visibleFrame: macbook14Docked, anchorTopY: macbook14Docked.maxY)
        let h14Full = PanelHeightSpec.defaultHeight(visibleFrame: macbook14Full, anchorTopY: macbook14Full.maxY)
        let h16 = PanelHeightSpec.defaultHeight(visibleFrame: macbook16Full, anchorTopY: macbook16Full.maxY)
        let h5K = PanelHeightSpec.defaultHeight(visibleFrame: external5K, anchorTopY: external5K.maxY)

        // Tiny screen clamps safely below visibleFrame height (460 - 12 = 448).
        #expect(hTiny == 448)
        // 13" laptop floors comfortably at 520pt.
        #expect(h13 == 520)
        // 14" MBP scales smoothly between 520pt and 660pt.
        #expect(h14Docked == 569)
        #expect(h14Full == 615)
        // 16" & 27" 5K cap default cleanly at 660pt so it never balloons by default.
        #expect(h16 == 660)
        #expect(h5K == 660)

        // Strictly monotonic as display grows.
        #expect(hTiny < h13)
        #expect(h13 < h14Docked)
        #expect(h14Docked < h14Full)
        #expect(h14Full < h16)
        #expect(h16 <= h5K)
    }

    @Test func resolveStableUsesDefaultWhenUnsetAndRespectsCustomHeightWithSafeClamping() {
        // Default (no custom height stored).
        let def = PanelHeightSpec.resolveStable(
            preferredHeight: nil,
            visibleFrame: macbook14Full,
            anchorTopY: macbook14Full.maxY
        )
        #expect(!def.isCustom)
        #expect(def.targetHeight == 615)
        #expect(def.defaultHeight == 615)
        #expect(def.minHeight == 460)
        #expect(def.screenCap == 900)

        // Custom dragged height inside [460, screenCap] is honored verbatim (rounded).
        let custom = PanelHeightSpec.resolveStable(
            preferredHeight: 742.4,
            visibleFrame: external5K,
            anchorTopY: external5K.maxY
        )
        #expect(custom.isCustom)
        #expect(custom.targetHeight == 742)
        #expect(custom.defaultHeight == 660)

        // Tall custom height saved on 5K clamps safely when opened on 13" laptop w/ Dock.
        let clampedOnSmall = PanelHeightSpec.resolveStable(
            preferredHeight: 840,
            visibleFrame: macbook13Visible,
            anchorTopY: macbook13Visible.maxY
        )
        #expect(clampedOnSmall.isCustom)
        #expect(clampedOnSmall.targetHeight == clampedOnSmall.screenCap)
        #expect(Double(macbook13Visible.maxY) - clampedOnSmall.targetHeight >= Double(macbook13Visible.minY) + PanelHeightSpec.bottomInset)

        // Custom height below floor lifts to 460pt (never crushes forms or command palette).
        let clampedFloor = PanelHeightSpec.resolveStable(
            preferredHeight: 300,
            visibleFrame: macbook14Full,
            anchorTopY: macbook14Full.maxY
        )
        #expect(clampedFloor.isCustom)
        #expect(clampedFloor.targetHeight == 460)

        // Tiny screen caps both minHeight and targetHeight inside visibleFrame.
        let tinyCustom = PanelHeightSpec.resolveStable(
            preferredHeight: 700,
            visibleFrame: tinyDisplay,
            anchorTopY: tinyDisplay.maxY
        )
        #expect(tinyCustom.targetHeight == 448)
        #expect(tinyCustom.minHeight == 448)
        #expect(tinyCustom.targetHeight < Double(tinyDisplay.height))
    }

    @Test func bottomEdgeDragClampsToPixelIntegersWithinBounds() {
        let cap = PanelHeightSpec.screenCap(visibleFrame: macbook14Docked, anchorTopY: macbook14Docked.maxY)
        #expect(cap == 862)
        #expect(PanelHeightSpec.clampedDragHeight(400, visibleFrame: macbook14Docked, anchorTopY: macbook14Docked.maxY) == 460)
        #expect(PanelHeightSpec.clampedDragHeight(602.6, visibleFrame: macbook14Docked, anchorTopY: macbook14Docked.maxY) == 603)
        #expect(PanelHeightSpec.clampedDragHeight(1200, visibleFrame: macbook14Docked, anchorTopY: macbook14Docked.maxY) == 862)

        // On 5K display, user may drag taller up to maxScreenCap (900pt).
        #expect(PanelHeightSpec.clampedDragHeight(1200, visibleFrame: external5K, anchorTopY: external5K.maxY) == 900)
    }

    @Test func screenChangePreservesFittingHeightAndOnlyClampsOnOverflow() {
        // Already fits on target screen: keep exact height with zero spurious resize.
        #expect(PanelHeightSpec.clampedForScreenChange(
            currentHeight: 615,
            visibleFrame: external5K,
            anchorTopY: external5K.maxY
        ) == 615)

        // Overflows smaller screen after monitor unplug / Dock grow: clamp down safely.
        #expect(PanelHeightSpec.clampedForScreenChange(
            currentHeight: 780,
            visibleFrame: macbook13Visible,
            anchorTopY: macbook13Visible.maxY
        ) == 696)
    }

    @Test func panelHeightStorePersistsAndClearsCleanly() {
        let defaults = scratchDefaults("panel-height-store")

        #expect(PanelHeightStore.load(from: defaults) == nil)

        PanelHeightStore.save(712.4, to: defaults)
        #expect(PanelHeightStore.load(from: defaults) == 712)

        // Reset back to smart default removes stored override.
        PanelHeightStore.save(nil, to: defaults)
        #expect(PanelHeightStore.load(from: defaults) == nil)

        // Invalid / non-positive entries are ignored safely.
        defaults.set(-50.0, forKey: PanelHeightSpec.preferredHeightDefaultsKey)
        #expect(PanelHeightStore.load(from: defaults) == nil)
        defaults.set(0.0, forKey: PanelHeightSpec.preferredHeightDefaultsKey)
        #expect(PanelHeightStore.load(from: defaults) == nil)
    }

    @Test func secondaryWindowAndSettingsBoundsClampCleanly() {
        // Welcome / Setup windows keep nominal on tall displays, clamp to visible - 48 on compact ones.
        #expect(PanelHeightSpec.clampedWindowHeight(nominal: 640, visibleHeight: 944) == 640)
        #expect(PanelHeightSpec.clampedWindowHeight(nominal: 656, visibleHeight: 600) == 552)

        // Settings resizable bounds.
        let normal = PanelHeightSpec.settingsHeightBounds(visibleHeight: 944)
        #expect(normal.min == 500)
        #expect(normal.initial == 680)
        #expect(normal.max == 880)

        let compact = PanelHeightSpec.settingsHeightBounds(visibleHeight: 720)
        #expect(compact.min == 500)
        #expect(compact.initial == 624)
        #expect(compact.max == 656)

        let tiny = PanelHeightSpec.settingsHeightBounds(visibleHeight: 520)
        #expect(tiny.max == 456)
        #expect(tiny.min == 456)
        #expect(tiny.initial == 456)
    }
}
