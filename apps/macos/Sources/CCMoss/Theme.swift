import AppKit
import MossKit
import SwiftUI

enum Theme {
    static let brand = Color(red: 1.0, green: 0.353, blue: 0.235) // #FF5A3C, the icon's colour
    static let amber = Color(red: 0.90, green: 0.68, blue: 0.30)
    static let red = Color(red: 0.93, green: 0.30, blue: 0.30)
    /// The panel: its side rail, then the page.
    static let railWidth: CGFloat = 56
    static let pageWidth: CGFloat = 500
    static let panelWidth: CGFloat = railWidth + pageWidth
    static let panelHeight: CGFloat = 540

    /// Unified type scale: readable text stays >= 12pt; only numeric badges & keycaps use 11pt.
    enum FontSize {
        static let title: CGFloat = 14
        static let body: CGFloat = 13
        static let caption: CGFloat = 12
        static let badge: CGFloat = 11
    }

    /// Four continuous corner-radius tiers plus the floating glass rail.
    enum Radius {
        static let sm: CGFloat = 6
        static let md: CGFloat = 8
        static let lg: CGFloat = 12
        static let xl: CGFloat = 14
        static let rail: CGFloat = 18
    }

    /// Raycast-like surfaces: a near-opaque layer over the frosted glass, so
    /// the wallpaper does not tint the panel.
    static func surface(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? Color(red: 0.11, green: 0.11, blue: 0.12).opacity(0.92) : Color(red: 0.985, green: 0.985, blue: 0.99).opacity(0.95)
    }

    /// The floating action bar and the ⌘K menu sit one step above the panel.
    static func raised(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? Color(red: 0.24, green: 0.24, blue: 0.26) : .white
    }

    static func selection(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? Color.white.opacity(0.10) : Color.black.opacity(0.075)
    }

    static func hover(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? Color.white.opacity(0.055) : Color.black.opacity(0.04)
    }

    /// Captions under a setting: adaptive WCAG AA contrast (>= 4.5:1) on both
    /// light (0.60 black) and dark (0.58 white) surfaces.
    static let caption = Color(nsColor: NSColor(name: nil) { appearance in
        appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            ? NSColor.white.withAlphaComponent(0.58)
            : NSColor.black.withAlphaComponent(0.60)
    })

    /// Green words ("Handled 2 just now"): dark enough on white for 4.5:1.
    static func okText(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? Color.green.opacity(0.85) : Color(red: 0.10, green: 0.50, blue: 0.22)
    }

    /// Amber words (warnings, errors): dark enough on white for WCAG AA (≈5.5:1).
    static func amberText(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? amber : Color(red: 0.64, green: 0.42, blue: 0.04)
    }

    static func hairline(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? Color.white.opacity(0.08) : Color.black.opacity(0.08)
    }

    static func color(_ state: SessionState) -> Color {
        switch state {
        case .needsYou: brand
        case .working: brand
        case .waiting: amber
        case .interrupted: red
        case .closed: .secondary
        }
    }

    static func symbol(_ state: SessionState) -> String {
        Icons.state(state)
    }

    static func activeTaskColor(_ kind: ActiveTasks.BadgeKind) -> Color {
        switch kind {
        case .subagent: .indigo
        case .cron: Color(red: 0.05, green: 0.54, blue: 0.56)
        case .background: .blue
        }
    }
}

/// The app's icon vocabulary (SF Symbols). Every state, action and piece of
/// metadata shows one of these next to its words; nothing picks a symbol ad hoc.
enum Icons {
    static let all = "square.stack"
    static let project = "folder"
    static let worktree = "arrow.triangle.branch"
    static let note = "note.text"
    static let lastPrompt = "quote.bubble"
    static let time = "clock"
    static let outsideTmux = "terminal"
    static let search = "magnifyingglass"
    static let copy = "doc.on.doc"
    static let copyPath = "folder"
    static let refresh = "arrow.clockwise"
    static let quit = "power"
    static let message = "paperplane"
    static let more = "ellipsis"
    static let rename = "character.cursor.ibeam"
    static let settings = "gearshape"
    static let webConsole = "globe"
    static let general = "gearshape"
    static let about = "info.circle"
    static let guide = "book"
    static let feedback = "exclamationmark.bubble"
    static let shortcuts = "command"
    static let permissions = "hand.raised"
    static let notifications = "bell.badge"
    static let choose = "folder.badge.gearshape"
    static let update = "arrow.down.circle"
    static let github = "chevron.left.forwardslash.chevron.right"
    static let copied = "checkmark.circle.fill"
    static let open = "arrow.up.forward.app"
    static let download = "arrow.down.circle"
    static let locked = "lock.shield"
    static let warning = "exclamationmark.triangle"
    /// A session is asking you something (permission, a question).
    static let needsYou = "hand.raised"
    /// Bring an interrupted session back.
    static let restore = "arrow.counterclockwise"
    /// Move a session that runs outside tmux into tmux.
    static let adopt = "rectangle.stack.badge.plus"
    /// Stop reminding: never offer this session for restore again.
    static let dismiss = "bell.slash"
    /// It could not come back, and why.
    static let cannotRestore = "exclamationmark.circle"
    /// The folded group of sessions that stopped long ago.
    static let older = "clock.arrow.circlepath"
    static let expand = "chevron.right"
    /// Archived sessions, and putting one there.
    static let archive = "archivebox"
    /// Back out of Archived.
    static let unarchive = "tray.and.arrow.up"
    /// Ask Moss to delete archived sessions.
    static let cleanUp = "trash"
    /// Restart in place to use the new provider.
    static let restart = "arrow.clockwise.circle"
    /// A provider switch that just works.
    static let provider = "arrow.left.arrow.right"
    /// One that needs a restart.
    static let providerRestart = "arrow.clockwise.circle.fill"
    /// Start a new named session.
    static let newSession = "plus"
    /// Pick another folder for it.
    static let chooseFolder = "folder.badge.plus"

    static func state(_ state: SessionState) -> String {
        switch state {
        case .needsYou: Icons.needsYou
        case .working: "waveform"
        case .waiting: "text.bubble"
        case .interrupted: "arrow.counterclockwise"
        case .closed: "checkmark.circle"
        }
    }

    /// Corner badges overlaid on a running session's status icon (macOS 14+ SF Symbols 1.0).
    static let activeSubtask = "square.grid.2x2.fill"
    static let activeCron = "timer"
    static let activeBackground = "bolt.fill"

    static func activeTask(_ kind: ActiveTasks.BadgeKind) -> String {
        switch kind {
        case .subagent: activeSubtask
        case .cron: activeCron
        case .background: activeBackground
        }
    }
}

/// Key caps, like Raycast's: one bordered square per key, so `⌘K` is two.
struct KeyCap: View {
    let text: String
    /// Lit for a moment when the shortcut was pressed on the keyboard.
    var lit = false
    @Environment(\.colorScheme) private var scheme

    /// `⇧⌘C` → ["⇧", "⌘", "C"]; `↵` stays one key.
    static func keys(_ text: String) -> [String] {
        text.map(String.init)
    }

    var body: some View {
        HStack(spacing: 3) {
            ForEach(Array(Self.keys(text).enumerated()), id: \.offset) { _, key in
                Text(key)
                    .font(.system(size: Theme.FontSize.badge, weight: .medium))
                    .foregroundStyle(lit ? AnyShapeStyle(.primary) : AnyShapeStyle(.secondary))
                    .frame(minWidth: 20, minHeight: 20)
                    .background(
                        RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous)
                            .fill(lit ? Theme.brand.opacity(0.22)
                                  : (scheme == .dark ? Color.white.opacity(0.06) : Color.black.opacity(0.035)))
                    )
                    .scaleEffect(lit ? 0.92 : 1)
                    .animation(.easeOut(duration: 0.1), value: lit)
                    .overlay(
                        RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous)
                            .strokeBorder(Theme.hairline(scheme), lineWidth: 1)
                    )
            }
        }
    }
}
