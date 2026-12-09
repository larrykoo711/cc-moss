import CoreGraphics
import Foundation
import Testing
@testable import MossKit

@Suite struct BrandIconTests {
    @Test func testBrandIconShapesProduceValidNonEmptyBounds() {
        let viewport = CGRect(x: 0, y: 0, width: BrandGlyphPath.viewBoxSize, height: BrandGlyphPath.viewBoxSize)

        for glyph in BrandGlyph.allCases {
            let path = BrandGlyphPath.unitPath(for: glyph)
            #expect(!path.isEmpty, "\(glyph.rawValue) path must not be empty")

            let bounds = path.boundingBoxOfPath
            #expect(bounds.width > 12, "\(glyph.rawValue) width too small: \(bounds)")
            #expect(bounds.height > 12, "\(glyph.rawValue) height too small: \(bounds)")
            #expect(viewport.contains(bounds), "\(glyph.rawValue) bounds \(bounds) must fit inside 0...24")

            // Verify scaling at every optical ladder size stays sharp and strictly inside its target rect.
            for side in [CGFloat(12), 14, 16, 18, 22, 32] {
                let target = CGRect(x: 0, y: 0, width: side, height: side)
                let scaled = BrandGlyphPath.cgPath(for: glyph, in: target)
                #expect(!scaled.isEmpty)
                let sb = scaled.boundingBoxOfPath
                #expect(sb.minX >= -0.01 && sb.minY >= -0.01)
                #expect(sb.maxX <= side + 0.01 && sb.maxY <= side + 0.01)
            }
        }
    }

    @Test func testSlackHasEightClosedSubpaths() {
        var moveCount = 0
        var closeCount = 0
        BrandGlyphPath.unitPath(for: .slack).applyWithBlock { element in
            switch element.pointee.type {
            case .moveToPoint: moveCount += 1
            case .closeSubpath: closeCount += 1
            default: break
            }
        }
        #expect(moveCount == 8)
        #expect(closeCount == 8)
    }

    @Test func testBrandGlyphMetadataAndFillRules() {
        #expect(BrandGlyph.agy.usesEvenOddFill)
        #expect(!BrandGlyph.claude.usesEvenOddFill)
        #expect(!BrandGlyph.slack.usesEvenOddFill)
        #expect(BrandGlyphPath.cgPath(for: .claude, in: .zero).isEmpty)
    }

    @Test func testSVGParserHandlesCompactTokensAndMalformedInput() {
        // Compact SVG tokens without spaces between chained decimals or signs.
        let compact = BrandGlyphPath.parseSVGPath("M1.5.5c1.25.25 2.5-1.5 3.5.5z")
        #expect(!compact.isEmpty)
        let b = compact.boundingBoxOfPath
        #expect(b.minX >= 1.49 && b.maxX <= 5.01)

        // Malformed / truncated input terminates safely without hanging.
        let malformed = BrandGlyphPath.parseSVGPath("M10 10 L Q1 2")
        #expect(!malformed.isEmpty)
        let empty = BrandGlyphPath.parseSVGPath("???")
        #expect(empty.isEmpty)
    }
}
