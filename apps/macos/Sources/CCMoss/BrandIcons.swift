import AppKit
import MossKit
import SwiftUI

/// SwiftUI `Shape` backed by the exact normalized 24×24 `BrandGlyphPath` curves.
struct BrandGlyphShape: Shape {
    let glyph: BrandGlyph

    func path(in rect: CGRect) -> Path {
        Path(BrandGlyphPath.cgPath(for: glyph, in: rect))
    }
}

/// Crisp resolution-independent monochrome vector mark inheriting the active `foregroundStyle`.
struct BrandGlyphMark: View {
    let glyph: BrandGlyph
    var size: CGFloat = 14

    var body: some View {
        BrandGlyphShape(glyph: glyph)
            .fill(.foreground, style: FillStyle(eoFill: glyph.usesEvenOddFill))
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

/// Direction B macOS-native rounded brand tile (22×22 pt default, 8% top highlight, white silhouette).
///
/// Reused by `+ New Session`, Settings › Moss, and Settings › Slack.
struct BrandTile: View {
    let glyph: BrandGlyph
    var size: CGFloat = 22

    init(_ glyph: BrandGlyph, size: CGFloat = 22) {
        self.glyph = glyph
        self.size = size
    }

    init(_ agent: AgentKind, size: CGFloat = 22) {
        self.glyph = agent.brandGlyph
        self.size = size
    }

    private var gradientColors: [Color] {
        switch glyph {
        case .claude:
            // Warm terracotta (#E58C6E -> #D97757)
            [Color(red: 0xE5 / 255.0, green: 0x8C / 255.0, blue: 0x6E / 255.0),
             Color(red: 0xD9 / 255.0, green: 0x77 / 255.0, blue: 0x57 / 255.0)]
        case .agy:
            // Google blue (#4F96FF -> #2675EB)
            [Color(red: 0x4F / 255.0, green: 0x96 / 255.0, blue: 0xFF / 255.0),
             Color(red: 0x26 / 255.0, green: 0x75 / 255.0, blue: 0xEB / 255.0)]
        case .slack:
            // Deep aubergine (#6B2A75 -> #4A154B)
            [Color(red: 0x6B / 255.0, green: 0x2A / 255.0, blue: 0x75 / 255.0),
             Color(red: 0x4A / 255.0, green: 0x15 / 255.0, blue: 0x4B / 255.0)]
        }
    }

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: size * 0.273, style: .continuous)
                .fill(LinearGradient(colors: gradientColors, startPoint: .top, endPoint: .bottom))
            BrandGlyphMark(glyph: glyph, size: size * 0.60)
                .foregroundStyle(.white)
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

/// Quiet monochrome agent badge for session rows — keeps the status tile as the sole chromatic anchor.
struct AgentMicroBadge: View {
    let agent: AgentKind
    var showLabel = true
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 4) {
            BrandGlyphMark(glyph: agent.brandGlyph, size: 11)
            if showLabel {
                Text(agent.shortName)
                    .font(.system(size: Theme.FontSize.caption, weight: .medium))
                    .lineLimit(1)
            }
        }
        .foregroundStyle(showLabel ? AnyShapeStyle(.secondary) : AnyShapeStyle(.tertiary))
        .padding(.horizontal, showLabel ? 6 : 3)
        .padding(.vertical, showLabel ? 2 : 3)
        .background {
            if showLabel {
                RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous)
                    .fill(scheme == .dark ? Color.white.opacity(0.075) : Color.black.opacity(0.055))
            }
        }
        .overlay {
            if showLabel {
                RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous)
                    .strokeBorder(Color.primary.opacity(scheme == .dark ? 0.08 : 0.06), lineWidth: 0.5)
            }
        }
        .tip(agent.displayName)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(agent.displayName)
        .fixedSize()
    }
}

/// Native macOS sliding segmented switch for choosing between `Claude Code` and `Antigravity`.
///
/// Matches `StateFilterBar`: a single persistent `Theme.raised` thumb glides across a unified
/// track with spring physics while the labels stay anchored.
struct AgentSlidingSwitch: View {
    enum Style {
        /// Full-width two-column switch for `+ New Session` with 18pt `BrandTile` icons.
        case form
        /// Compact right-aligned switch for `Settings › General` with 13pt monochrome marks.
        case compact
    }

    @Binding var selection: AgentKind
    var style: Style = .form
    @State private var hovered: AgentKind?
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private let options = AgentKind.allCases
    private var selectedIndex: Int { options.firstIndex(of: selection) ?? 0 }

    private var formTrackFill: Color {
        // FormCard already sits on `Theme.raised`; in dark mode a sunken dark well
        // keeps the elevated sliding thumb clearly lighter than its track.
        scheme == .dark ? Color.black.opacity(0.28) : Color.black.opacity(0.055)
    }

    private var formThumbFill: Color {
        scheme == .dark ? Color(red: 0.30, green: 0.30, blue: 0.33) : Theme.raised(scheme)
    }

    private var formThumbBorder: Color {
        scheme == .dark ? Color.white.opacity(0.14) : Theme.hairline(scheme)
    }

    private var compactTrackFill: Color {
        scheme == .dark ? Color.white.opacity(0.075) : Color.black.opacity(0.055)
    }

    var body: some View {
        switch style {
        case .form:
            formSwitch
        case .compact:
            compactSwitch
        }
    }

    private var formSwitch: some View {
        GeometryReader { geo in
            let segmentWidth = geo.size.width / CGFloat(options.count)
            ZStack(alignment: .leading) {
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .fill(formThumbFill)
                    .overlay(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .strokeBorder(formThumbBorder, lineWidth: 0.5)
                    )
                    .shadow(color: .black.opacity(scheme == .dark ? 0.42 : 0.11), radius: 2, y: 1)
                    .frame(width: segmentWidth, height: geo.size.height)
                    .offset(x: CGFloat(selectedIndex) * segmentWidth)
                    .animation(reduceMotion ? nil : .spring(response: 0.30, dampingFraction: 0.85), value: selectedIndex)

                HStack(spacing: 0) {
                    ForEach(options, id: \.self) { agent in
                        let active = agent == selection
                        Button {
                            selection = agent
                        } label: {
                            HStack(spacing: 6) {
                                BrandTile(agent, size: 18)
                                    .opacity(active ? 1 : 0.62)
                                Text(agent.displayName)
                                    .font(.system(size: 12, weight: active ? .semibold : .medium))
                                    .lineLimit(1)
                                    .fixedSize()
                            }
                            .foregroundStyle(active || hovered == agent ? AnyShapeStyle(.primary) : AnyShapeStyle(.secondary))
                            .frame(width: segmentWidth, height: geo.size.height)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .handCursor()
                        .focusable(false)
                        .accessibilityLabel(agent.displayName)
                        .accessibilityAddTraits(active ? .isSelected : [])
                        .delayedHover { inside in
                            hovered = inside ? agent : (hovered == agent ? nil : hovered)
                        }
                    }
                }
                .transaction { $0.animation = nil }
            }
        }
        .frame(height: 30)
        .padding(3)
        .background(
            RoundedRectangle(cornerRadius: 9.5, style: .continuous)
                .fill(formTrackFill)
        )
    }

    private var compactWidths: [CGFloat] {
        let font = NSFont.systemFont(ofSize: 12, weight: .medium)
        return options.map { agent in
            let textWidth = ceil((agent.settingsLabel as NSString).size(withAttributes: [.font: font]).width)
            // 13pt icon + 5pt gap + text + 18pt horizontal padding
            return 13 + 5 + textWidth + 18
        }
    }

    private var compactSwitch: some View {
        let widths = compactWidths
        let thumbX = widths.prefix(selectedIndex).reduce(0, +)
        return ZStack(alignment: .leading) {
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .fill(Theme.raised(scheme))
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .strokeBorder(Theme.hairline(scheme), lineWidth: 0.5)
                )
                .shadow(color: .black.opacity(scheme == .dark ? 0.40 : 0.10), radius: 1.5, y: 1)
                .frame(width: widths[selectedIndex], height: 24)
                .offset(x: thumbX)
                .animation(reduceMotion ? nil : .spring(response: 0.30, dampingFraction: 0.85), value: selectedIndex)

            HStack(spacing: 0) {
                ForEach(Array(options.enumerated()), id: \.element) { i, agent in
                    let active = agent == selection
                    Button {
                        selection = agent
                    } label: {
                        HStack(spacing: 5) {
                            BrandGlyphMark(glyph: agent.brandGlyph, size: 13)
                                .foregroundStyle(active ? AnyShapeStyle(.primary) : AnyShapeStyle(.tertiary))
                            Text(agent.settingsLabel)
                                .font(.system(size: 12, weight: .medium))
                                .lineLimit(1)
                                .fixedSize()
                        }
                        .foregroundStyle(active || hovered == agent ? AnyShapeStyle(.primary) : AnyShapeStyle(.secondary))
                        .frame(width: widths[i], height: 24)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(PressStyle())
                    .accessibilityLabel(agent.displayName)
                    .accessibilityAddTraits(active ? .isSelected : [])
                    .delayedHover { inside in
                        hovered = inside ? agent : (hovered == agent ? nil : hovered)
                    }
                }
            }
            .transaction { $0.animation = nil }
        }
        .padding(2)
        .background(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(compactTrackFill)
        )
        .fixedSize()
    }
}

/// Soft warm accent palette for Moss's `.host` (full-control) mode while keeping `.steward` quiet neutral.
enum MossModeTone {
    static func hostInk(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 1.0, green: 0.58, blue: 0.46)
            : Color(red: 0.78, green: 0.24, blue: 0.13)
    }

    static func hostFill(_ scheme: ColorScheme) -> Color {
        Theme.brand.opacity(scheme == .dark ? 0.18 : 0.11)
    }

    static func hostBorder(_ scheme: ColorScheme) -> Color {
        Theme.brand.opacity(scheme == .dark ? 0.34 : 0.26)
    }
}

/// Native macOS sliding segmented switch for Moss's permission mode (`Steward` ↔ `Host`).
///
/// Shares `AgentSlidingSwitch`'s spring physics; `.steward` stays neutral while `.host` carries
/// a restrained warm tint so full-control state is unmistakable at a glance.
struct MossModeSlidingSwitch: View {
    @Binding var selection: MossMode
    @State private var hovered: MossMode?
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private let options = MossMode.allCases
    private var selectedIndex: Int { options.firstIndex(of: selection) ?? 0 }

    private var trackFill: Color {
        scheme == .dark ? Color.white.opacity(0.075) : Color.black.opacity(0.055)
    }

    private var segmentWidths: [CGFloat] {
        let font = NSFont.systemFont(ofSize: 12, weight: .medium)
        return options.map { mode in
            let textWidth = ceil((mode.shortLabel() as NSString).size(withAttributes: [.font: font]).width)
            return max(56, textWidth + 24)
        }
    }

    var body: some View {
        let widths = segmentWidths
        let thumbX = widths.prefix(selectedIndex).reduce(0, +)
        let hostActive = selection == .host
        return ZStack(alignment: .leading) {
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .fill(Theme.raised(scheme))
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .fill(hostActive ? MossModeTone.hostFill(scheme) : .clear)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .strokeBorder(hostActive ? MossModeTone.hostBorder(scheme) : Theme.hairline(scheme), lineWidth: 0.5)
                )
                .shadow(color: .black.opacity(scheme == .dark ? 0.40 : 0.10), radius: 1.5, y: 1)
                .frame(width: widths[selectedIndex], height: 24)
                .offset(x: thumbX)
                .animation(reduceMotion ? nil : .spring(response: 0.30, dampingFraction: 0.85), value: selectedIndex)

            HStack(spacing: 0) {
                ForEach(Array(options.enumerated()), id: \.element) { i, mode in
                    let active = mode == selection
                    Button {
                        selection = mode
                    } label: {
                        Text(mode.shortLabel())
                            .font(.system(size: 12, weight: active ? .semibold : .medium))
                            .lineLimit(1)
                            .fixedSize()
                            .foregroundStyle(
                                active
                                    ? (mode == .host ? AnyShapeStyle(MossModeTone.hostInk(scheme)) : AnyShapeStyle(.primary))
                                    : (hovered == mode ? AnyShapeStyle(.primary) : AnyShapeStyle(.secondary))
                            )
                            .frame(width: widths[i], height: 24)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(PressStyle())
                    .tip(mode.summary())
                    .accessibilityLabel(mode.shortLabel())
                    .accessibilityAddTraits(active ? .isSelected : [])
                    .delayedHover { inside in
                        hovered = inside ? mode : (hovered == mode ? nil : hovered)
                    }
                }
            }
            .transaction { $0.animation = nil }
        }
        .padding(2)
        .background(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(trackFill)
        )
        .fixedSize()
    }
}

/// Direction B compact status pill for the Moss chat header: authentic 11pt monochrome glyph +
/// backend short name + mode (`Claude · 管家` neutral, `AGY · 主人` soft warm accent).
struct MossIdentityPill: View {
    let backend: AgentKind
    let mode: MossMode
    @Environment(\.colorScheme) private var scheme

    private var isHost: Bool { mode == .host }

    private var pillFill: Color {
        if isHost { return MossModeTone.hostFill(scheme) }
        return scheme == .dark ? Color.white.opacity(0.075) : Color.black.opacity(0.055)
    }

    private var pillBorder: Color {
        if isHost { return MossModeTone.hostBorder(scheme) }
        return Color.primary.opacity(scheme == .dark ? 0.08 : 0.06)
    }

    var body: some View {
        HStack(spacing: 4) {
            BrandGlyphMark(glyph: backend.brandGlyph, size: 11)
            Text(backend.shortName)
            Text("·")
                .opacity(0.45)
            Text(mode.shortLabel())
        }
        .font(.system(size: Theme.FontSize.caption, weight: .medium))
        .lineLimit(1)
        .foregroundStyle(isHost ? AnyShapeStyle(MossModeTone.hostInk(scheme)) : AnyShapeStyle(.secondary))
        .padding(.horizontal, 7)
        .padding(.vertical, 2.5)
        .background(
            RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous)
                .fill(pillFill)
        )
        .overlay(
            RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous)
                .strokeBorder(pillBorder, lineWidth: 0.5)
        )
        .fixedSize()
        .tip("\(backend.displayName) · \(mode.shortLabel()) — \(mode.summary())")
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(backend.displayName), \(mode.shortLabel())")
    }
}
