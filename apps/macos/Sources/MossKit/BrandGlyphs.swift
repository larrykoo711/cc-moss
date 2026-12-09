import CoreGraphics
import Foundation

/// Authentic brand silhouettes (Direction B: official fill contours in a normalized 24×24 viewBox).
///
/// Sources & licenses:
/// - `claude`: RemixIcon `icons/Logos/claude-fill.svg` (Apache-2.0)
/// - `agy`: Official `antigravity.google/favicon.svg` silhouette (normalized to 24×24)
/// - `slack`: RemixIcon `icons/Logos/slack-fill.svg` (Apache-2.0)
public enum BrandGlyph: String, CaseIterable, Equatable, Hashable, Sendable {
    case claude
    case agy
    case slack

    /// Whether the original SVG uses `fill-rule="evenodd"`.
    public var usesEvenOddFill: Bool {
        self == .agy
    }
}

/// Pure CoreGraphics vector path builder for `BrandGlyph` assets.
public enum BrandGlyphPath {
    public static let viewBoxSize: CGFloat = 24

    // RemixIcon icons/Logos/claude-fill.svg (Apache-2.0), viewBox 0 0 24 24.
    private static let claudePathData =
        "M5.92 15.3L9.86 13.1L9.92 12.9L9.86 12.8H9.66L9 12.76L6.76 12.7L4.8 12.6L2.9 12.5L2.42 12.4L2 11.8L2.04 11.5L2.44 11.24L3.02 11.28L4.28 11.38L6.18 11.5L7.56 11.58L9.6 11.82H9.92L9.96 11.68L9.86 11.6L9.78 11.52L7.8 10.2L5.68 8.8L4.56 7.98L3.96 7.58L3.66 7.18L3.54 6.34L4.08 5.74L4.82 5.8L5 5.84L5.74 6.42L7.34 7.64L9.4 9.2L9.7 9.44L9.82 9.36L9.84 9.3L9.7 9.08L8.6 7L7.4 4.92L6.86 4.06L6.72 3.54C6.66 3.34 6.64 3.14 6.64 2.94L7.24 2.1L7.6 2L8.44 2.12L8.76 2.4L9.28 3.6L10.1 5.46L11.4 7.98L11.8 8.74L12 9.42L12.06 9.62H12.2V9.52L12.3 8.08L12.5 6.34L12.7 4.1L12.76 3.46L13.08 2.7L13.68 2.3L14.2 2.52L14.6 3.1L14.54 3.46L14.32 5L13.8 7.42L13.5 9.06H13.68L13.88 8.84L14.7 7.76L16.08 6.04L16.68 5.34L17.4 4.6L17.86 4.24H18.72L19.34 5.18L19.06 6.16L18.18 7.28L17.44 8.22L16.38 9.64L15.74 10.78L15.8 10.86H15.94L18.34 10.34L19.62 10.12L21.14 9.86L21.84 10.18L21.92 10.5L21.64 11.18L20 11.58L18.08 11.98L15.22 12.64L15.18 12.66L15.22 12.72L16.5 12.84L17.06 12.88H18.42L20.94 13.08L21.6 13.48L21.98 14.02L21.92 14.42L20.9 14.94L19.54 14.62L16.34 13.86L15.26 13.6H15.1V13.68L16.02 14.58L17.68 16.08L19.8 18.02L19.9 18.5L19.64 18.9L19.36 18.86L17.52 17.46L16.8 16.86L15.2 15.5H15.1V15.64L15.46 16.18L17.42 19.12L17.52 20.02L17.38 20.3L16.86 20.5L16.32 20.38L15.16 18.78L13.96 16.98L13.02 15.34L12.92 15.42L12.34 21.46L12.08 21.76L11.48 22L10.98 21.6L10.7 21L10.98 19.76L11.3 18.16L11.56 16.88L11.8 15.3L11.94 14.78V14.74H11.8L10.6 16.4L8.8 18.86L7.36 20.38L7.02 20.52L6.42 20.22L6.48 19.66L6.8 19.2L8.8 16.64L10 15.06L10.8 14.14L10.78 14.04H10.72L5.44 17.48L4.5 17.6L4.1 17.2L4.14 16.6L4.34 16.4L5.94 15.3H5.92Z"

    // Official antigravity.google/favicon.svg contour, normalized via translate(1.8, 1.5) scale(0.85).
    private static let agyPathData =
        "M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z"

    // RemixIcon icons/Logos/slack-fill.svg (Apache-2.0), viewBox 0 0 24 24.
    private static let slackPathData =
        "M6.52739 14.5136C6.52739 15.5966 5.64264 16.4814 4.55959 16.4814C3.47654 16.4814 2.5918 15.5966 2.5918 14.5136C2.5918 13.4305 3.47654 12.5458 4.55959 12.5458H6.52739V14.5136ZM7.51892 14.5136C7.51892 13.4305 8.40366 12.5458 9.48671 12.5458C10.5698 12.5458 11.4545 13.4305 11.4545 14.5136V19.4407C11.4545 20.5238 10.5698 21.4085 9.48671 21.4085C8.40366 21.4085 7.51892 20.5238 7.51892 19.4407V14.5136ZM9.48671 6.52715C8.40366 6.52715 7.51892 5.6424 7.51892 4.55935C7.51892 3.4763 8.40366 2.59155 9.48671 2.59155C10.5698 2.59155 11.4545 3.4763 11.4545 4.55935V6.52715H9.48671ZM9.48671 7.51867C10.5698 7.51867 11.4545 8.40342 11.4545 9.48647C11.4545 10.5695 10.5698 11.4543 9.48671 11.4543H4.55959C3.47654 11.4543 2.5918 10.5695 2.5918 9.48647C2.5918 8.40342 3.47654 7.51867 4.55959 7.51867H9.48671ZM17.4732 9.48647C17.4732 8.40342 18.3579 7.51867 19.4409 7.51867C20.524 7.51867 21.4087 8.40342 21.4087 9.48647C21.4087 10.5695 20.524 11.4543 19.4409 11.4543H17.4732V9.48647ZM16.4816 9.48647C16.4816 10.5695 15.5969 11.4543 14.5138 11.4543C13.4308 11.4543 12.546 10.5695 12.546 9.48647V4.55935C12.546 3.4763 13.4308 2.59155 14.5138 2.59155C15.5969 2.59155 16.4816 3.4763 16.4816 4.55935V9.48647ZM14.5138 17.4729C15.5969 17.4729 16.4816 18.3577 16.4816 19.4407C16.4816 20.5238 15.5969 21.4085 14.5138 21.4085C13.4308 21.4085 12.546 20.5238 12.546 19.4407V17.4729H14.5138ZM14.5138 16.4814C13.4308 16.4814 12.546 15.5966 12.546 14.5136C12.546 13.4305 13.4308 12.5458 14.5138 12.5458H19.4409C20.524 12.5458 21.4087 13.4305 21.4087 14.5136C21.4087 15.5966 20.524 16.4814 19.4409 16.4814H14.5138Z"

    private static let cachedClaude: CGPath = parseSVGPath(claudePathData)
    private static let cachedAgy: CGPath = {
        let raw = parseSVGPath(agyPathData)
        var t = CGAffineTransform(translationX: 1.8, y: 1.5).scaledBy(x: 0.85, y: 0.85)
        return raw.copy(using: &t) ?? raw
    }()
    private static let cachedSlack: CGPath = parseSVGPath(slackPathData)

    /// Cached immutable `CGPath` in the normalized `0...24 × 0...24` coordinate space.
    public static func unitPath(for glyph: BrandGlyph) -> CGPath {
        switch glyph {
        case .claude: cachedClaude
        case .agy: cachedAgy
        case .slack: cachedSlack
        }
    }

    /// Scales and centers the normalized `24×24` glyph path inside `rect` preserving aspect ratio.
    public static func cgPath(for glyph: BrandGlyph, in rect: CGRect) -> CGPath {
        let base = unitPath(for: glyph)
        guard rect.width > 0, rect.height > 0 else { return CGMutablePath() }
        let side = min(rect.width, rect.height)
        let scale = side / viewBoxSize
        let dx = rect.minX + (rect.width - side) / 2
        let dy = rect.minY + (rect.height - side) / 2
        var transform = CGAffineTransform(translationX: dx, y: dy).scaledBy(x: scale, y: scale)
        return base.copy(using: &transform) ?? base
    }

    /// Minimal, spec-compliant SVG `d` parser supporting `M/m`, `L/l`, `H/h`, `V/v`, `C/c`, `Z/z`,
    /// repeated coordinate tuples, and compact decimal/sign delimiters (e.g. `3.35.335`, `1.5-1.5`).
    static func parseSVGPath(_ data: String) -> CGPath {
        let bytes = Array(data.utf8)
        let path = CGMutablePath()
        var index = 0
        var command: UInt8 = 0
        var current = CGPoint.zero
        var subpathStart = CGPoint.zero

        func skipSeparators() {
            while index < bytes.count {
                let b = bytes[index]
                if b == 0x20 || b == 0x09 || b == 0x0A || b == 0x0D || b == 0x2C { // space, tab, LF, CR, comma
                    index += 1
                } else {
                    break
                }
            }
        }

        func isLetter(_ b: UInt8) -> Bool {
            (b >= 0x41 && b <= 0x5A) || (b >= 0x61 && b <= 0x7A)
        }

        func nextNumber() -> CGFloat? {
            skipSeparators()
            guard index < bytes.count else { return nil }
            let start = index
            if bytes[index] == 0x2D || bytes[index] == 0x2B { // - or +
                index += 1
            }
            var hasDigits = false
            var hasDot = false
            while index < bytes.count {
                let b = bytes[index]
                if b >= 0x30 && b <= 0x39 {
                    hasDigits = true
                    index += 1
                } else if b == 0x2E && !hasDot { // '.'
                    hasDot = true
                    index += 1
                } else {
                    break
                }
            }
            // Optional scientific notation exponent (e.g. 1e-4).
            if hasDigits && index < bytes.count && (bytes[index] == 0x65 || bytes[index] == 0x45) {
                let expStart = index
                index += 1
                if index < bytes.count && (bytes[index] == 0x2D || bytes[index] == 0x2B) {
                    index += 1
                }
                var expDigits = false
                while index < bytes.count && bytes[index] >= 0x30 && bytes[index] <= 0x39 {
                    expDigits = true
                    index += 1
                }
                if !expDigits { index = expStart }
            }
            guard hasDigits,
                  let token = String(bytes: bytes[start..<index], encoding: .utf8),
                  let value = Double(token) else {
                index = start
                return nil
            }
            return CGFloat(value)
        }

        loop: while true {
            skipSeparators()
            guard index < bytes.count else { break loop }
            if isLetter(bytes[index]) {
                command = bytes[index]
                index += 1
            } else if command == 0 {
                break loop
            }

            switch command {
            case UInt8(ascii: "M"), UInt8(ascii: "m"):
                let relative = command == UInt8(ascii: "m")
                guard let x = nextNumber(), let y = nextNumber() else { break loop }
                current = relative ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
                path.move(to: current)
                subpathStart = current
                // Subsequent coordinate pairs after M/m are treated as implicit L/l.
                command = relative ? UInt8(ascii: "l") : UInt8(ascii: "L")

            case UInt8(ascii: "L"), UInt8(ascii: "l"):
                let relative = command == UInt8(ascii: "l")
                guard let x = nextNumber(), let y = nextNumber() else { break loop }
                current = relative ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
                path.addLine(to: current)

            case UInt8(ascii: "H"), UInt8(ascii: "h"):
                let relative = command == UInt8(ascii: "h")
                guard let x = nextNumber() else { break loop }
                current = CGPoint(x: relative ? current.x + x : x, y: current.y)
                path.addLine(to: current)

            case UInt8(ascii: "V"), UInt8(ascii: "v"):
                let relative = command == UInt8(ascii: "v")
                guard let y = nextNumber() else { break loop }
                current = CGPoint(x: current.x, y: relative ? current.y + y : y)
                path.addLine(to: current)

            case UInt8(ascii: "C"), UInt8(ascii: "c"):
                let relative = command == UInt8(ascii: "c")
                guard let x1 = nextNumber(), let y1 = nextNumber(),
                      let x2 = nextNumber(), let y2 = nextNumber(),
                      let x = nextNumber(), let y = nextNumber() else { break loop }
                let c1 = relative ? CGPoint(x: current.x + x1, y: current.y + y1) : CGPoint(x: x1, y: y1)
                let c2 = relative ? CGPoint(x: current.x + x2, y: current.y + y2) : CGPoint(x: x2, y: y2)
                let end = relative ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
                path.addCurve(to: end, control1: c1, control2: c2)
                current = end

            case UInt8(ascii: "Z"), UInt8(ascii: "z"):
                path.closeSubpath()
                current = subpathStart
                command = 0

            default:
                // Unsupported command token; stop safely instead of spinning.
                break loop
            }
        }
        return path.copy() ?? path
    }
}
