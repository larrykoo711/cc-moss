import AppKit
import MossKit
import SwiftUI

/// The state filter: a segmented control whose white thumb slides to the
/// chosen segment. Each segment carries its count (iStat Menus' summary,
/// Raycast's polish).
struct StateFilterBar: View {
    let counts: StateCounts
    @Binding var filter: SessionState?
    @State private var hovered: Int?
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private struct Segment {
        let state: SessionState?
        let title: String
        let count: Int?
    }

    private var segments: [Segment] {
        [
            Segment(state: nil, title: L.t("All", "全部"), count: nil),
            Segment(state: .needsYou, title: SessionState.needsYou.shortLabel, count: counts.needsYou),
            Segment(state: .working, title: SessionState.working.shortLabel, count: counts.working),
            Segment(state: .waiting, title: SessionState.waiting.shortLabel, count: counts.waiting),
            Segment(state: .interrupted, title: SessionState.interrupted.shortLabel, count: counts.interrupted),
        ]
    }

    private var selectedIndex: Int {
        segments.firstIndex { $0.state == filter } ?? 0
    }

    /// Natural width of each segment: icon, count, padding, and the title
    /// only for the selected one (the others are icon + count).
    private var naturalWidths: [CGFloat] {
        let title = NSFont.systemFont(ofSize: 12, weight: .medium)
        let count = NSFont.systemFont(ofSize: 11, weight: .semibold)
        return segments.enumerated().map { i, seg in
            var w: CGFloat = 14
            if i == selectedIndex || seg.count == nil {
                w += 5 + (seg.title as NSString).size(withAttributes: [.font: title]).width
            }
            if let n = seg.count {
                w += 5 + ("\(n)" as NSString).size(withAttributes: [.font: count]).width
            }
            return ceil(w) + 22
        }
    }

    /// Each segment gets its natural width plus an equal share of what is
    /// left, so long labels ("Interrupted") never touch the edge.
    private func widths(total: CGFloat) -> [CGFloat] {
        let natural = naturalWidths
        let extra = max(0, total - natural.reduce(0, +)) / CGFloat(natural.count)
        return natural.map { $0 + extra }
    }

    var body: some View {
        // One thumb that always exists and only moves: a real slide, never a
        // cross-fade between two thumbs.
        GeometryReader { geo in
            let w = widths(total: geo.size.width)
            let x = w.prefix(selectedIndex).reduce(0, +)
            ZStack(alignment: .leading) {
                RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous)
                    .fill(Theme.raised(scheme))
                    .overlay(RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous).strokeBorder(Theme.hairline(scheme), lineWidth: 0.5))
                    .shadow(color: .black.opacity(scheme == .dark ? 0.4 : 0.10), radius: 2, y: 1)
                    .frame(width: w[selectedIndex], height: geo.size.height)
                    .offset(x: x)
                    .animation(reduceMotion ? nil : .spring(response: 0.32, dampingFraction: 0.86), value: selectedIndex)
                // Icons, labels and counts go straight to their new places;
                // only the thumb travels. Animating both made them cross paths.
                HStack(spacing: 0) {
                    ForEach(Array(segments.enumerated()), id: \.offset) { i, seg in
                        segment(i, seg).frame(width: w[i], height: geo.size.height)
                    }
                }
                .transaction { $0.animation = nil }
            }
        }
        .frame(height: 26)
        .padding(3)
        .background(
            RoundedRectangle(cornerRadius: Theme.Radius.md, style: .continuous)
                .fill(scheme == .dark ? Color.white.opacity(0.07) : Color.black.opacity(0.055))
        )
    }

    private func segment(_ i: Int, _ seg: Segment) -> some View {
        let on = i == selectedIndex
        let empty = seg.count == 0
        return Button {
            filter = seg.state
        } label: {
            HStack(spacing: 5) {
                Image(systemName: seg.state.map(Icons.state) ?? Icons.all)
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(seg.state.map(Theme.color) ?? Color.secondary)
                    .opacity(empty ? 0.4 : 1)
                // Only the chosen segment spells out its name; the rest are
                // icon and count, named by their tooltip.
                if on || seg.count == nil {
                    Text(seg.title)
                        .font(.system(size: 12, weight: .medium))
                        .lineLimit(1)
                        .fixedSize()
                        // No fade: a fading label would overlap its count
                        // while the segment narrows. Only widths animate.
                        .transition(.identity)
                }
                if let count = seg.count {
                    Text("\(count)")
                        .font(.system(size: 11, weight: .semibold, design: .rounded))
                        .monospacedDigit()
                        .foregroundStyle(.secondary)
                }
            }
            .foregroundStyle(on || hovered == i ? AnyShapeStyle(.primary) : AnyShapeStyle(.secondary))
            .opacity(empty && !on ? 0.6 : 1)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .contentShape(Rectangle())
        }
        .buttonStyle(RowPressStyle())
        .focusable(false)
        .tip(seg.title)
        .accessibilityLabel(seg.count.map { "\(seg.title) \($0)" } ?? seg.title)
        .delayedHover { hovered = $0 ? i : (hovered == i ? nil : hovered) }
    }

    /// Tab moves to the next segment, ⇧Tab to the previous one.
    static func cycle(_ current: SessionState?, forward: Bool) -> SessionState? {
        let order: [SessionState?] = [nil, .needsYou, .working, .waiting, .interrupted]
        let i = order.firstIndex { $0 == current } ?? 0
        return order[(i + (forward ? 1 : order.count - 1)) % order.count]
    }
}

struct SectionHeader: View {
    let project: Project
    let expanded: Bool
    let summary: FolderSummary
    let toggle: () -> Void
    @State private var hovering = false
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Button(action: toggle) {
            HStack(spacing: 6) {
                Image(systemName: Icons.expand)
                    .font(.system(size: 9, weight: .bold))
                    .foregroundStyle(.tertiary)
                    .frame(width: 10)
                    .rotationEffect(.degrees(expanded ? 90 : 0))
                    .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: expanded)
                Image(systemName: Icons.project)
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(.tertiary)
                Text(project.label)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(hovering ? .primary : .secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                if project.worktree != nil {
                    Image(systemName: Icons.worktree)
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(.secondary)
                        .tip(L.t("A git worktree of \((project.worktree!.repo as NSString).lastPathComponent)",
                                  "\((project.worktree!.repo as NSString).lastPathComponent) 的 git worktree"))
                        .accessibilityLabel("git worktree")
                }
                FolderSummaryStrip(summary: summary, expanded: expanded)
                Spacer(minLength: 4)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .frame(maxWidth: .infinity, minHeight: 30, alignment: .leading)
            .background(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .fill(hovering ? Theme.hover(scheme) : .clear)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(RowPressStyle())
        .focusable(false)
        .delayedHover { hovering = $0 }
        .padding(.top, 6)
        .padding(.bottom, 2)
        .tip(expanded ? project.path : "\(project.path) · \(summary.accessibilityText())")
        .accessibilityLabel("\(project.label), \(summary.accessibilityText())")
    }
}

/// Unified inline session count & state breakdown shown right after a folder title
/// (matching "Stopped earlier" and "Archived" group bars).
private struct FolderSummaryStrip: View {
    let summary: FolderSummary
    let expanded: Bool

    private var breakdown: [(count: Int, color: Color)] {
        var items: [(Int, Color)] = []
        let active = summary.needsYou + summary.working
        if active > 0 { items.append((active, Theme.brand)) }
        if summary.waiting > 0 { items.append((summary.waiting, Theme.amber)) }
        if summary.interrupted > 0 { items.append((summary.interrupted, Theme.red)) }
        return items
    }

    var body: some View {
        HStack(spacing: 6) {
            if expanded || breakdown.isEmpty {
                CountChip(count: summary.total)
            } else if breakdown.count == 1, breakdown[0].count == summary.total {
                // Single state across all sessions: fold the color dot into the chip
                // so we never repeat `● 6` next to `6`.
                CountChip(count: summary.total, dot: breakdown[0].color)
            } else {
                CountChip(count: summary.total)
                HStack(spacing: 5) {
                    ForEach(Array(breakdown.enumerated()), id: \.offset) { _, item in
                        HStack(spacing: 3) {
                            Circle()
                                .fill(item.color)
                                .frame(width: 5.5, height: 5.5)
                            Text("\(item.count)")
                                .font(.system(size: Theme.FontSize.badge, weight: .medium, design: .rounded))
                                .monospacedDigit()
                                .foregroundStyle(.secondary)
                        }
                    }
                }
            }
        }
        .fixedSize()
    }
}

/// Above the sessions you pinned.
struct PinnedHeader: View {
    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "pin.fill")
                .font(.system(size: 10, weight: .semibold))
                .foregroundStyle(.tertiary)
            Text(L.t("Pinned", "已置顶"))
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(.secondary)
        }
        .padding(.horizontal, 10)
        .padding(.top, 12)
        .padding(.bottom, 4)
    }
}

/// Above unpinned sessions asking for your attention (always expanded).
struct NeedsYouHeader: View {
    let count: Int

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: Icons.needsYou)
                .font(.system(size: 10.5, weight: .semibold))
                .foregroundStyle(Theme.brand)
            Text(L.t("Needs you · \(count)", "需要你 · \(count)"))
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(.secondary)
        }
        .padding(.horizontal, 10)
        .padding(.top, 12)
        .padding(.bottom, 4)
        .accessibilityElement(children: .combine)
    }
}

/// Subtle warm-tinted capsule naming why a running session needs you.
struct NeedsYouChip: View {
    let text: String
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        Text(text)
            .font(.system(size: Theme.FontSize.caption, weight: .medium))
            .foregroundStyle(scheme == .dark ? Theme.brand : Color(red: 0.78, green: 0.22, blue: 0.11))
            .lineLimit(1)
            .truncationMode(.tail)
            .padding(.horizontal, 6)
            .padding(.vertical, 1.5)
            .background(
                Capsule().fill(Theme.brand.opacity(scheme == .dark ? 0.18 : 0.11))
            )
            .overlay(
                Capsule().strokeBorder(Theme.brand.opacity(scheme == .dark ? 0.28 : 0.20), lineWidth: 0.5)
            )
            .tip(text)
    }
}

/// One session in two lines: state, name, when / your note or its last message.
struct SessionRow: View {
    let session: Session
    let selected: Bool
    /// Under the pointer: a lighter wash than the selection.
    var hovered = false
    /// Buttons shown while the row is hovered, the main one last; empty
    /// otherwise.
    var actions: [PanelAction] = []
    /// "⋯": the rest of this session's actions. Nil when there are none.
    var more: (() -> Void)?
    /// Its "⋯" menu is open: the buttons stay and "⋯" stays lit.
    var menuOpen = false
    var perform: (PanelAction) -> Void = { _ in }
    /// Why it could not be brought back; replaces the second line.
    var problem: String?
    /// Pinned to the top: a filled pin after the name, always.
    var pinned = false
    /// Its reply line is open: the row and the line share one background.
    var lineOpen = false
    /// Pin or unpin; nil where there's no pin (Moss). On hover an outline
    /// pin offers it.
    var pin: (() -> Void)?
    /// On its way back right now.
    var restoring = false
    /// While searching: the name's matched characters, lit.
    var highlight: [Range<Int>] = []
    /// While searching: its folder, small, after the name.
    var folder: String?
    /// While searching: why it matched, in place of the second line.
    var reason: String?
    /// Something under way (moving into tmux): a spinner and these words in
    /// place of the second line.
    var progress: String?
    var providerStatus: ProviderRecovery.State?
    var showProviderPlan: (() -> Void)?
    var recoveryOperation: RecoveryOperation?
    var recoveryExpanded = false
    var restoreSourceExpanded = false
    /// Quiet monochrome Direction B assistant badge next to the title.
    var showAgentBadge = true
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// The name, with the matched characters in bold brand.
    private var title: AttributedString {
        var out = AttributedString(session.title)
        guard !highlight.isEmpty else { return out }
        let chars = Array(session.title)
        out = AttributedString()
        for (i, ch) in chars.enumerated() {
            var piece = AttributedString(String(ch))
            if highlight.contains(where: { $0.contains(i) }) {
                piece.foregroundColor = Theme.brand
                piece.font = .system(size: 13, weight: .bold)
            }
            out += piece
        }
        return out
    }

    var body: some View {
        HStack(alignment: .center, spacing: 10) {
            stateIcon
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(title)
                        .font(.system(size: 13, weight: .medium))
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .layoutPriority(hovered ? 2 : 1)
                    if showAgentBadge && !session.isMoss {
                        AgentMicroBadge(agent: session.agentKind)
                            .fixedSize()
                            .layoutPriority(3)
                    }
                    if !session.isArchived, let hint = session.attentionHint {
                        NeedsYouChip(text: hint)
                            .fixedSize(horizontal: !hovered, vertical: true)
                            .frame(minWidth: hovered ? 44 : nil)
                            .layoutPriority(hovered ? 1 : 3)
                    }
                    if let folder, actions.isEmpty {
                        Text(folder)
                            .font(.system(size: Theme.FontSize.caption))
                            .foregroundStyle(.tertiary)
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                    if let pin, pinned || hovered {
                        PinButton(pinned: pinned, action: pin)
                            .fixedSize()
                            .layoutPriority(3)
                    }
                    if !session.canOpen {
                        Image(systemName: Icons.outsideTmux)
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundStyle(.tertiary)
                            .fixedSize()
                            .layoutPriority(3)
                            .tip(L.t("Unmanaged session: started outside cc-moss, so it can't be opened from here.",
                                      "非托管会话：不是通过 cc-moss 启动的，没法从这里打开。"))
                            .accessibilityLabel(L.t("unmanaged session", "非托管会话"))
                    }
                    if let title = recoveryOperation.flatMap({ recoveryExpanded ? nil : ($0.progressLabel ?? $0.title) }) ?? providerStatus?.title,
                       let showProviderPlan {
                        let warning = recoveryOperation.map(\.isFailure) ?? (providerStatus != .uncertain)
                        let tint: Color = warning ? Theme.amber : .secondary
                        Button(action: showProviderPlan) {
                            Label(title, systemImage: "chevron.down")
                                .font(.system(size: Theme.FontSize.caption, weight: .medium))
                                .foregroundStyle(tint)
                                .padding(.horizontal, 6)
                                .padding(.vertical, 3)
                                .background(tint.opacity(0.10), in: RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous))
                        }
                        .buttonStyle(PressStyle())
                        .accessibilityLabel(title + L.t(". Show details", "，展开说明"))
                        .fixedSize()
                        .layoutPriority(2)
                    }
                }
                if let progress {
                    HStack(spacing: 5) {
                        ProgressView().controlSize(.mini)
                        Text(progress).lineLimit(1)
                    }
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                } else if restoreSourceExpanded {
                    Text(session.restoreSource?.isKnown == true
                         ? L.t("Settings location needs attention", "设置位置需要修正")
                         : L.t("Confirm settings to continue", "需要确认设置"))
                        .font(.system(size: 12)).foregroundStyle(.secondary)
                        .lineLimit(1)
                } else if let reason {
                    HStack(spacing: 4) {
                        Image(systemName: "magnifyingglass")
                            .font(.system(size: 9.5, weight: .semibold))
                            .foregroundStyle(.tertiary)
                        Text(reason).lineLimit(1).truncationMode(.tail)
                    }
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                } else if let problem {
                    HStack(spacing: 4) {
                        Image(systemName: Icons.cannotRestore)
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundStyle(Theme.amber)
                        Text(problem).lineLimit(1).truncationMode(.tail)
                    }
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                    .tip(problem)
                } else if session.state == .interrupted, let path = session.restoreSource?.customLocation {
                    // The group above names the working folder; this is where settings come from.
                    HStack(spacing: 4) {
                        Image(systemName: Icons.settings)
                            .font(.system(size: 10))
                            .foregroundStyle(.tertiary)
                        Text(L.t("Settings: ", "设置：") + Grouping.tilde(path, home: NSHomeDirectory()))
                            .lineLimit(1).truncationMode(.middle)
                    }
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                    .tip(L.t("Settings are read from \(path)", "设置读取位置：\(path)"))
                } else if let sub = session.subtitle {
                    HStack(spacing: 4) {
                        Image(systemName: session.subtitleIsNote ? Icons.note : Icons.lastPrompt)
                            .font(.system(size: 10))
                            .foregroundStyle(.tertiary)
                        Text(sub).lineLimit(1).truncationMode(.tail)
                    }
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                }
            }
            .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
            .layoutPriority(1)
            ZStack(alignment: .trailing) {
                Text(L.ago(session.lastActiveAt))
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(.tertiary)
                    .fixedSize()
                    .opacity(actions.isEmpty && !restoring ? 1 : 0)
                if restoring {
                    ProgressView().controlSize(.small).scaleEffect(0.7)
                        .frame(width: 30, height: 30)
                        .accessibilityLabel(L.t("Bringing it back", "正在找回"))
                } else if !actions.isEmpty {
                    HStack(spacing: 4) {
                        ForEach(actions) { RowActionButton(action: $0, perform: perform) }
                        if let more {
                            RowActionButton(action: PanelAction(title: L.t("More", "更多"), icon: Icons.more, shortcut: "",
                                                                help: L.t("More for this session", "这个会话的更多操作")) {},
                                            lit: menuOpen) { _ in more() }
                        }
                    }
                    .transition(reduceMotion ? .opacity : .opacity.combined(with: .scale(scale: 0.9)))
                }
            }
            .fixedSize(horizontal: true, vertical: false)
            .layoutPriority(2)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: actions.isEmpty)
        }
        .padding(.horizontal, 10)
        .frame(height: 48)
        .background(
            RoundedRectangle(cornerRadius: Theme.Radius.md, style: .continuous)
                .fill(lineOpen ? .clear : selected ? Theme.selection(scheme) : hovered ? Theme.selection(scheme).opacity(0.5) : .clear)
        )
    }

    /// Raycast-style icon tile: the state's symbol on a tint of its colour,
    /// with a corner badge when the running session has active background work.
    private var stateIcon: some View {
        // Archived: put away, whatever state it stopped in.
        let color = session.isArchived ? Color.gray : Theme.color(session.state)
        let baseLabel = session.isArchived ? L.t("Archived", "已归档")
            : (session.attentionHint ?? session.state.label)
        let activeTasks = session.visibleActiveTasks
        let tipText = activeTasks?.iconTooltip(base: baseLabel) ?? baseLabel
        let accessibilityText = activeTasks?.iconAccessibilityLabel(base: baseLabel) ?? baseLabel
        let badge = activeTasks?.primaryBadge
        return ZStack {
            RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous)
                .fill(color.opacity(scheme == .dark ? 0.22 : 0.14))
            if session.isArchived {
                Image(systemName: Icons.archive)
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(color)
            } else if session.state == .working {
                WorkingRing()
            } else {
                Image(systemName: Icons.state(session.state))
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(color)
            }
        }
        .frame(width: 24, height: 24)
        .overlay(alignment: .bottomTrailing) {
            if badge != nil {
                Circle()
                    .frame(width: 14, height: 14)
                    .offset(x: 3, y: 3)
                    .blendMode(.destinationOut)
            }
        }
        .compositingGroup()
        .overlay(alignment: .bottomTrailing) {
            if let badge {
                ActiveTaskBadge(kind: badge)
                    .offset(x: 3, y: 3)
            }
        }
        .tip(tipText)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(accessibilityText)
        .accessibilityHint("")
    }
}

/// 11×11 circular active-task badge overlaid onto the destinationOut cutout
/// at the bottom-trailing corner of `SessionRow.stateIcon`.
private struct ActiveTaskBadge: View {
    let kind: ActiveTasks.BadgeKind

    var body: some View {
        ZStack {
            Circle()
                .fill(Theme.activeTaskColor(kind))
                .frame(width: 11, height: 11)
            Image(systemName: Icons.activeTask(kind))
                .font(.system(size: 6, weight: .bold))
                .foregroundStyle(.white)
        }
        .frame(width: 14, height: 14)
        .accessibilityHidden(true)
    }
}

/// A small turning arc in the brand colour: Claude is on it.
struct WorkingRing: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.panelShown) private var panelShown

    var body: some View {
        RingSpinner(turning: WorkingSpin.runs(panelShown: panelShown, reduceMotion: reduceMotion))
            .frame(width: 11, height: 11)
    }
}

/// The ring is turned by Core Animation, not by SwiftUI. A `TimelineView`
/// asked SwiftUI for a new frame 30 times a second, and every frame laid out
/// the whole panel again, its rows and their times included. A
/// `repeatForever` SwiftUI animation was no better: it also carried along the
/// ring's position when its row appeared or moved, so it drifted off the
/// icon's centre. Here the render server turns one layer, centred in
/// `layout()`, and the app does nothing between frames.
private struct RingSpinner: NSViewRepresentable {
    var turning: Bool

    func makeNSView(context: Context) -> RingView { RingView() }

    func updateNSView(_ view: RingView, context: Context) {
        view.turning = turning
    }
}

final class RingView: NSView {
    private let arc = CAShapeLayer()

    var turning = false {
        didSet { if turning != oldValue { applyTurning() } }
    }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        arc.fillColor = nil
        arc.strokeColor = NSColor(Theme.brand).cgColor
        arc.lineWidth = 1.8
        arc.lineCap = .round
        arc.strokeEnd = 0.72
        layer?.addSublayer(arc)
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    /// Top-left origin, as in SwiftUI: the arc starts at three o'clock and
    /// runs clockwise, and a positive turn is clockwise too.
    override var isFlipped: Bool { true }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        arc.bounds = bounds
        arc.position = CGPoint(x: bounds.midX, y: bounds.midY)
        arc.path = CGPath(ellipseIn: bounds, transform: nil)
        CATransaction.commit()
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        arc.contentsScale = window?.backingScaleFactor ?? 2
    }

    /// Removed, not paused, when it stops: nothing is left for the render
    /// server to play.
    private func applyTurning() {
        if turning {
            guard arc.animation(forKey: "turn") == nil else { return }
            let turn = CABasicAnimation(keyPath: "transform.rotation.z")
            turn.fromValue = 0
            turn.toValue = 2 * Double.pi
            turn.duration = 1.1
            turn.repeatCount = .infinity
            turn.isRemovedOnCompletion = false
            turn.preferredFrameRateRange = CAFrameRateRange(minimum: 10, maximum: 30, preferred: 30)
            arc.add(turn, forKey: "turn")
        } else {
            arc.removeAnimation(forKey: "turn")
        }
    }
}

/// Whether the sessions panel is on screen. Hidden, its window is only
/// ordered out and its views stay alive. Anywhere else (previews, Settings)
/// counts as shown.
private struct PanelShownKey: EnvironmentKey {
    static let defaultValue = true
}

extension EnvironmentValues {
    var panelShown: Bool {
        get { self[PanelShownKey.self] }
        set { self[PanelShownKey.self] = newValue }
    }
}

/// What to show instead of the list: not installed, an error, nothing yet.
struct GuideCard: View {
    let symbol: String
    let title: String
    let message: String
    let command: String
    let copy: (String) -> Void

    var body: some View {
        VStack(spacing: 12) {
            Image(systemName: symbol)
                .font(.system(size: 28, weight: .light))
                .foregroundStyle(.secondary)
            Text(title).font(.system(size: 14, weight: .semibold))
            Text(message)
                .font(.system(size: 12))
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
            Button { copy(command) } label: {
                HStack(spacing: 8) {
                    Text(command)
                        .font(.system(size: 12, design: .monospaced))
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)
                    Image(systemName: "doc.on.doc").font(.system(size: 11))
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 7)
                .background(RoundedRectangle(cornerRadius: Theme.Radius.md, style: .continuous).fill(Color.primary.opacity(0.06)))
            }
            .buttonStyle(PressStyle())
            .focusable(false)
            .tip(L.t("Copy", "复制"))
        }
        .padding(28)
    }
}

/// The ⌘K panel: every action for the selected session, with its shortcut.
struct ActionsMenu: View {
    /// Groups, with a thin line between them.
    let sections: [[PanelAction]]
    /// The lit row, counted across groups; the keyboard moves it too.
    @Binding var highlighted: Int?
    let close: () -> Void
    @Environment(\.colorScheme) private var scheme

    static let width: CGFloat = 260
    private static let rowHeight: CGFloat = 30
    private static let spacing: CGFloat = 2
    private static let dividerHeight: CGFloat = 7

    /// Its height before it is drawn, to open it upward when there's no room below.
    static func height(_ sections: [[PanelAction]]) -> CGFloat {
        let rows = CGFloat(sections.joined().count), lines = CGFloat(max(sections.count - 1, 0))
        return 12 + rows * rowHeight + lines * dividerHeight + max(rows + lines - 1, 0) * spacing
    }

    var body: some View {
        let offsets = sections.indices.map { i in sections[..<i].map(\.count).reduce(0, +) }
        VStack(alignment: .leading, spacing: Self.spacing) {
            ForEach(sections.indices, id: \.self) { i in
                if i > 0 {
                    Rectangle().fill(Theme.hairline(scheme)).frame(height: 1)
                        .padding(.horizontal, 8)
                        .padding(.vertical, (Self.dividerHeight - 1) / 2)
                }
                ForEach(Array(sections[i].enumerated()), id: \.element.id) { j, a in
                    item(a, index: offsets[i] + j)
                }
            }
        }
        .padding(6)
        .frame(width: Self.width)
        .background(Theme.raised(scheme), in: RoundedRectangle(cornerRadius: Theme.Radius.lg, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.lg, style: .continuous).strokeBorder(Theme.hairline(scheme)))
        .shadow(color: .black.opacity(0.18), radius: 14, y: 6)
    }

    @ViewBuilder
    private func item(_ a: PanelAction, index: Int) -> some View {
        let row = HStack(spacing: 9) {
            ActionIcon(action: a, symbolSize: 12).foregroundStyle(.secondary)
                .opacity(a.disabled ? 0.4 : 1)
            Text(a.title).font(.system(size: 13)).lineLimit(1).fixedSize()
                .foregroundStyle(a.disabled ? AnyShapeStyle(.tertiary) : AnyShapeStyle(.primary))
            if a.dot { Circle().fill(Theme.brand).frame(width: 6, height: 6) }
            Spacer(minLength: 16)
            if let detail = a.detail {
                Text(detail).font(.system(size: 12)).monospacedDigit().foregroundStyle(.tertiary)
            }
            if !a.shortcut.isEmpty {
                KeyCap(text: a.shortcut)
                    .opacity(a.disabled ? 0.45 : 1)
            }
        }
        .padding(.horizontal, 10)
        .frame(height: Self.rowHeight)
        .background(
            RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous)
                .fill(!a.blocksInteraction && highlighted == index ? Theme.selection(scheme) : .clear)
        )
        .contentShape(Rectangle())

        if a.blocksInteraction {
            if let help = a.help, !help.isEmpty {
                row
                    .opacity(0.62)
                    .onHover { if $0 { highlighted = nil } }
                    .tip(help)
                    .accessibilityElement(children: .combine)
                    .accessibilityLabel(L.t("\(a.title), unavailable", "\(a.title)，不可用"))
            } else {
                row
                    .opacity(0.62)
                    .onHover { if $0 { highlighted = nil } }
                    .accessibilityElement(children: .combine)
                    .accessibilityLabel(L.t("\(a.title), unavailable", "\(a.title)，不可用"))
            }
        } else {
            let btn = Button {
                close()
                a.perform()
            } label: {
                row
            }
            .buttonStyle(.plain)
            .handCursor()
            .focusable(false)
            .onHover { if $0 { highlighted = index } }

            if let help = a.help, !help.isEmpty {
                btn.tip(help)
            } else {
                btn
            }
        }
    }
}

/// A small segmented control in the panel's style: one white thumb slides
/// to the chosen option (used in settings instead of the system picker).
struct SlidingPicker<Value: Hashable>: View {
    @Binding var selection: Value
    let options: [(Value, String)]
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var index: Int { options.firstIndex { $0.0 == selection } ?? 0 }

    private var widths: [CGFloat] {
        let font = NSFont.systemFont(ofSize: 12, weight: .medium)
        return options.map { ceil(($0.1 as NSString).size(withAttributes: [.font: font]).width) + 24 }
    }

    var body: some View {
        let w = widths
        ZStack(alignment: .leading) {
            RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous)
                .fill(Theme.raised(scheme))
                .overlay(RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous).strokeBorder(Theme.hairline(scheme), lineWidth: 0.5))
                .shadow(color: .black.opacity(scheme == .dark ? 0.4 : 0.10), radius: 1.5, y: 1)
                .frame(width: w[index], height: 24)
                .offset(x: w.prefix(index).reduce(0, +))
                .animation(reduceMotion ? nil : .spring(response: 0.3, dampingFraction: 0.86), value: index)
            HStack(spacing: 0) {
                ForEach(Array(options.enumerated()), id: \.offset) { i, option in
                    Button { selection = option.0 } label: {
                        Text(option.1)
                            .font(.system(size: Theme.FontSize.caption, weight: .medium))
                            .foregroundStyle(i == index ? .primary : .secondary)
                            .frame(width: w[i], height: 24)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(PressStyle())
                }
            }
            .transaction { $0.animation = nil }
        }
        .padding(2)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.md, style: .continuous).fill(scheme == .dark ? Color.white.opacity(0.07) : Color.black.opacity(0.055)))
        .fixedSize()
    }
}

/// The small button at the end of a hovered session row: the chosen
/// terminal's icon to open it, or the action that fits (bring back, copy).
struct RowActionButton: View {
    let action: PanelAction
    /// Drawn as hovered: its menu is open.
    var lit = false
    let perform: (PanelAction) -> Void
    @State private var hovering = false
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let shown = hovering || lit
        Button { perform(action) } label: {
            Group {
                if let image = action.image {
                    Image(nsImage: image).resizable().interpolation(.high).frame(width: 18, height: 18)
                } else {
                    Image(systemName: action.icon).font(.system(size: 13, weight: .medium))
                }
            }
            .opacity(action.disabled ? 0.35 : 1)
            .frame(width: 30, height: 30)
            .background(RoundedRectangle(cornerRadius: Theme.Radius.md, style: .continuous).fill(shown ? Theme.raised(scheme) : Color.primary.opacity(0.06)))
            .overlay(RoundedRectangle(cornerRadius: Theme.Radius.md, style: .continuous).strokeBorder(shown ? Theme.hairline(scheme) : .clear))
            .shadow(color: .black.opacity(shown ? 0.08 : 0), radius: 2, y: 1)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressStyle())
        .focusable(false)
        .delayedHover { inside in
            if reduceMotion {
                hovering = inside
            } else {
                withAnimation(.easeOut(duration: 0.1)) { hovering = inside }
            }
        }
        .tip(action.help ?? action.title)
        .accessibilityLabel(action.title)
    }
}

/// The pin after a session's name: outline on hover to pin it, filled while
/// it's pinned (click again to unpin).
struct PinButton: View {
    let pinned: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            Image(systemName: pinned ? "pin.fill" : "pin")
                .font(.system(size: 10, weight: .semibold))
                .rotationEffect(.degrees(45))
                .foregroundStyle(pinned ? AnyShapeStyle(Theme.brand) : AnyShapeStyle(hovering ? .secondary : .tertiary))
                .frame(width: 16, height: 16)
                .contentShape(Rectangle())
        }
        .buttonStyle(PressStyle())
        .focusable(false)
        .delayedHover { hovering = $0 }
        .tip(pinned ? L.t("Unpin", "取消置顶") : L.t("Pin to top", "置顶"))
        .accessibilityLabel(pinned ? L.t("Unpin", "取消置顶") : L.t("Pin to top", "置顶"))
    }
}


/// Visual tone shared by `CalloutBanner` and `.calloutSurface(_:cornerRadius:)`.
enum CalloutTone {
    case info
    case warning
    case error
    case success

    var tintColor: Color {
        switch self {
        case .info: Theme.brand
        case .warning: Theme.amber
        case .error: Theme.red
        case .success: Color.green
        }
    }

    func foreground(_ scheme: ColorScheme) -> Color {
        switch self {
        case .info: Theme.brand
        case .warning: Theme.amberText(scheme)
        case .error: Theme.red
        case .success: Theme.okText(scheme)
        }
    }
}

/// Shared info/warning/error/success callout banner matching exact Theme tokens
/// and spacing across Settings and Welcome views.
struct CalloutBanner<Accessory: View>: View {
    let tone: CalloutTone
    let symbol: String
    var alignment: VerticalAlignment = .center
    var cornerRadius: CGFloat = 12
    var padding: CGFloat = 12
    var badgeStyle: Bool = true
    let title: String?
    let message: String
    @ViewBuilder let accessory: () -> Accessory
    @Environment(\.colorScheme) private var scheme

    init(
        tone: CalloutTone,
        symbol: String,
        alignment: VerticalAlignment = .center,
        cornerRadius: CGFloat = 12,
        padding: CGFloat = 12,
        badgeStyle: Bool = true,
        title: String? = nil,
        message: String,
        @ViewBuilder accessory: @escaping () -> Accessory
    ) {
        self.tone = tone
        self.symbol = symbol
        self.alignment = alignment
        self.cornerRadius = cornerRadius
        self.padding = padding
        self.badgeStyle = badgeStyle
        self.title = title
        self.message = message
        self.accessory = accessory
    }

    var body: some View {
        HStack(alignment: alignment, spacing: badgeStyle ? 10 : 8) {
            if badgeStyle {
                ZStack {
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .fill(tone.tintColor.opacity(scheme == .dark ? 0.22 : 0.14))
                    Image(systemName: symbol)
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(tone.foreground(scheme))
                }
                .frame(width: 24, height: 24)
                .padding(.top, alignment == .top ? 1 : 0)
                .accessibilityHidden(true)
            } else {
                Image(systemName: symbol)
                    .font(.system(size: 12))
                    .foregroundStyle(tone.foreground(scheme))
                    .accessibilityHidden(true)
            }

            VStack(alignment: .leading, spacing: alignment == .top ? 3 : 2) {
                if let title, !title.isEmpty {
                    Text(title)
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(.primary)
                }
                Text(message)
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(title == nil ? AnyShapeStyle(tone.foreground(scheme)) : AnyShapeStyle(.secondary))
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            accessory()
        }
        .padding(padding)
        .frame(maxWidth: .infinity, alignment: .leading)
        .calloutSurface(tone, cornerRadius: cornerRadius)
        .accessibilityElement(children: .contain)
    }
}

extension CalloutBanner where Accessory == EmptyView {
    init(
        tone: CalloutTone,
        symbol: String,
        alignment: VerticalAlignment = .center,
        cornerRadius: CGFloat = 12,
        padding: CGFloat = 12,
        badgeStyle: Bool = true,
        title: String? = nil,
        message: String
    ) {
        self.init(
            tone: tone,
            symbol: symbol,
            alignment: alignment,
            cornerRadius: cornerRadius,
            padding: padding,
            badgeStyle: badgeStyle,
            title: title,
            message: message,
            accessory: { EmptyView() }
        )
    }
}

private struct CalloutSurfaceModifier: ViewModifier {
    let tone: CalloutTone
    let cornerRadius: CGFloat
    @Environment(\.colorScheme) private var scheme

    func body(content: Content) -> some View {
        content
            .background(
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .fill(tone.tintColor.opacity(scheme == .dark ? 0.14 : 0.08))
            )
            .overlay(
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .strokeBorder(tone.tintColor.opacity(scheme == .dark ? 0.24 : 0.22), lineWidth: 1)
            )
    }
}

extension View {
    func calloutSurface(_ tone: CalloutTone, cornerRadius: CGFloat = 12) -> some View {
        modifier(CalloutSurfaceModifier(tone: tone, cornerRadius: cornerRadius))
    }
}

/// Whether an input method is still composing in the focused field (a Chinese
/// word not yet picked): its Return, arrows and Escape belong to the input
/// method, not to our shortcuts (user 2026-10-20: Return sent the message).
@MainActor func imeComposing() -> Bool {
    guard let view = NSApp.keyWindow?.firstResponder as? NSTextView else { return false }
    return view.hasMarkedText()
}
