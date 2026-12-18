import AppKit
import MossKit
import SwiftUI

/// The menubar panel: search on top, a summary strip, sessions grouped by
/// project, and an action bar at the bottom (Raycast's layout, iStat Menus'
/// summary).
struct PanelView: View {
    @Bindable var model: AppModel
    /// Off-screen checks use the same complete row composition as the live list.
    var renderedSession: Session? = nil
    /// Unmount the heavy panel subtree while the menu bar window is ordered out
    /// so background model updates never re-diff hidden SwiftUI views.
    var hibernateWhenHidden = false
    /// Optional observer used by off-screen keyboard probes (`Render.swift`) to inspect menu state.
    var onMenuChange: ((PanelMenu?) -> Void)? = nil
    @FocusState private var searchFocused: Bool
    @FocusState private var replyFocused: Bool
    /// The open menu: one session's, cc-moss's own, or the searchable command palette.
    @State var menu: PanelMenu?
    @State private var previousFocus: PreviousFocus = .none
    @State private var toast: String?
    @Environment(\.colorScheme) private var scheme
    @Environment(\.openWindow) private var openWindow
    @Environment(\.closePanel) private var closePanel
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The key cap lit right now ("↵"), so the keyboard gets feedback too.
    @State private var litKey: String?
    /// The row under the pointer, which shows its buttons.
    @State var hoveredID: String?
    /// Row currently under the pointer synchronously (for immediate right-click within hover dwell).
    @State private var pointerRowID: String?
    /// Row waiting for `HoverTiming.row` dwell before revealing inline buttons.
    @State private var pendingHoverID: String?
    @State private var hoverTask: Task<Void, Never>?
    /// The menu's items as they were when it opened. Rebuilding them while
    /// open moved items under the pointer: a click meant for "Write a Note"
    /// could land on something else.
    @State private var menuSections: [[PanelAction]] = []
    /// The lit menu item; ↑↓ move it, Return runs it.
    @State private var menuIndex: Int?
    @State private var rightClicks: Any?
    @State private var scrolls: Any?
    /// Hover waits while the list scrolls (user 2026-10-18).
    @State private var hoverGate = HoverGate()

    private enum PreviousFocus: Equatable {
        case search
        case reply
        case mossInput
        case none
    }

    private var isPaletteOpen: Bool {
        if case .palette = menu { true } else { false }
    }

    private var isModalFormOpen: Bool {
        model.form != nil || model.closeGate.asking || model.endArchiveGate.asking
    }

    /// Search field takes keyboard focus only on the Sessions page when no modal form,
    /// command palette, inline reply line, or provider recovery card owns input.
    private var shouldFocusSearch: Bool {
        model.page == .sessions && model.form == nil && model.replyOpenID == nil && model.providerPlanID == nil && !isPaletteOpen
    }

    var body: some View {
        Group {
            if let renderedSession {
                row(renderedSession).padding(8).background(Theme.surface(scheme))
            } else if hibernateWhenHidden && !model.panelShown {
                Color.clear
                    .frame(width: Theme.panelWidth)
                    .frame(maxHeight: .infinity)
            } else {
                panel.environment(\.panelShown, model.panelShown)
            }
        }
        .onAppear {
            guard renderedSession == nil else { return }
            model.terminals.rescan()
            model.checkForUpdate()
            if !hibernateWhenHidden { model.refresh() }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.didBecomeKeyNotification)) { note in
            // Only the panel's own window (not Settings, a dropdown or the
            // folder picker); an open form or non-Sessions page keeps its own focus.
            guard renderedSession == nil, note.object is KeyPanel else { return }
            model.checkForUpdate()
            if shouldFocusSearch { searchFocused = true }
            model.refresh()
        }
    }

    private var bannerTransition: AnyTransition {
        reduceMotion ? .opacity : .opacity.combined(with: .move(edge: .top))
    }

    private var bottomTransition: AnyTransition {
        reduceMotion ? .opacity : .opacity.combined(with: .move(edge: .bottom))
    }

    private func anim(_ animation: Animation) -> Animation? {
        reduceMotion ? nil : animation
    }

    private var panel: some View {
        HStack(spacing: 0) {
            NavRail(
                model: model,
                selectPage: { target in
                    guard !imeComposing(), !isModalFormOpen, !isPaletteOpen else { return }
                    closeMenu(restoreFocus: false)
                    switch target {
                    case .sessions: model.page = .sessions
                    case .queue: model.showQueue()
                    case .moss: model.showMoss()
                    }
                },
                openWebConsole: {
                    guard !imeComposing(), !isModalFormOpen, !isPaletteOpen else { return }
                    openWebConsole()
                },
                openSettings: {
                    guard !imeComposing() else { return }
                    closeMenu(restoreFocus: false)
                    showSettings()
                },
                appMenu: { toggleMenu(.app) },
                appMenuOpen: menu == .app
            )
            page
        }
        .frame(width: Theme.panelWidth)
        .frame(maxHeight: .infinity)
        .background(KeyPanelBridge(onKeyCommand: handleKeyEvent, onCancel: handlePanelCancel))
        .overlayPreferenceValue(MenuAnchorKey.self) { anchor in
            if let menu {
                if case let .palette(mode) = menu {
                    GeometryReader { _ in
                        let paletteWidth = CommandPaletteView.width(for: mode)
                        let x = Theme.railWidth + (Theme.pageWidth - paletteWidth) / 2
                        ZStack(alignment: .topLeading) {
                            Button { closeMenu() } label: {
                                Color.black.opacity(scheme == .dark ? 0.22 : 0.08)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .focusable(false)
                            CommandPaletteView(
                                mode: mode,
                                sessionTitle: paletteSession(for: mode)?.title,
                                contextEntries: contextPaletteEntries(for: mode),
                                globalEntries: globalPaletteEntries(),
                                onClose: { closeMenu() }
                            )
                            .offset(x: x, y: 44)
                        }
                    }
                    .transition(.opacity)
                } else {
                    // Opened without a click (screenshots start with it open): build the items now.
                    let sections = menuSections.isEmpty ? sections(for: menu) : menuSections
                    GeometryReader { geo in
                        ZStack(alignment: .topLeading) {
                            // A click anywhere else closes it, as a menu does: a button,
                            // since tap gestures don't fire here once the panel has
                            // the keyboard, and over the whole panel, rail included.
                            Button { closeMenu() } label: { Color.clear.contentShape(Rectangle()) }
                                .buttonStyle(.plain)
                                .focusable(false)
                            ActionsMenu(sections: sections, highlighted: $menuIndex) { closeMenu() }
                                .offset(menuOffset(menu, sections: sections, row: anchor.map { geo[$0] }, in: geo.size))
                        }
                    }
                    .transition(.opacity)
                }
            }
        }
        .background(Theme.surface(scheme))
        .tooltipLayer()
        .onAppear {
            onMenuChange?(menu)
            syncPanelHeightMetadata()
        }
        .onChange(of: menu) { _, next in
            onMenuChange?(next)
            syncPanelHeightMetadata()
        }
        .onChange(of: overlayFloor) { _, _ in syncPanelHeightMetadata() }
        .onChange(of: hoveredID != nil) { _, hovered in model.updatePanelRowHovered(hovered) }
        .onChange(of: model.queueItems.isEmpty) { _, empty in if empty { model.askQueue.emptied() } }
        .onChange(of: model.providerPlanID) { _, _ in searchFocused = shouldFocusSearch }
        .onChange(of: model.page) { _, page in
            if page == .sessions {
                if shouldFocusSearch { searchFocused = true }
            } else {
                searchFocused = false
                clearRowHover(dropPointer: true)
            }
        }
    }

    private var page: some View {
        VStack(spacing: 0) {
            if model.page == .queue {
                QueuePage(model: model)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if model.page == .moss {
                MossPage(model: model, settings: showMossSettings) { press in
                    if press.key == .escape { escape(); return .handled }
                    return shortcut(press)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                VStack(spacing: 0) {
                    searchBar
                    Rectangle().fill(Theme.hairline(scheme)).frame(height: 1)
                    if AccessLostBanner.shows() {
                        AccessLostBanner()
                            .padding(.horizontal, 10)
                            .padding(.top, 10)
                            .transition(bannerTransition)
                    }
                    if model.phase == .ready, case let tip = model.panelTip, tip != .none {
                        UpdateTipView(model: model, tip: tip)
                            .padding(.horizontal, 10)
                            .padding(.top, 10)
                            .transition(bannerTransition)
                    }
                    if model.phase == .ready, case let state = model.providerState, state != .hidden {
                        ProviderBannerView(model: model, state: state)
                            .padding(.horizontal, 10)
                            .padding(.top, 10)
                            .transition(bannerTransition)
                    }
                    if model.phase == .ready && !model.sessions.isEmpty {
                        StateFilterBar(counts: StateCounts(model.sessions), filter: $model.stateFilter)
                            .padding(.horizontal, 10)
                            .padding(.top, 10)
                            .padding(.bottom, 2)
                        if RestoreBanner.shows(model) {
                            RestoreBanner(model: model)
                                .padding(.horizontal, 10)
                                .padding(.top, 8)
                                .transition(bannerTransition)
                        }
                    }
                }
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height in
                    model.reportSessionsTopChrome(height)
                }
                content
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    // Room under the last row for the nudge floating over it.
                    .safeAreaPadding(.bottom, QueueNudge.shows(model) ? 56 : 0)
                    .overlay(alignment: .bottom) {
                        if QueueNudge.shows(model) {
                            QueueNudge(model: model)
                                .padding(.horizontal, 10)
                                .padding(.bottom, 8)
                                .transition(bottomTransition)
                        }
                    }
                // The session list's own bar (cc-moss's menu, new session);
                // To Do and Moss end with their own controls.
                actionBar
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height in
                        model.reportSessionsBottomChrome(height)
                    }
            }
        }
        .coordinateSpace(name: PanelLayoutSpace.page)
        .environment(\.hasPanelLayoutSpace, true)
        .frame(width: Theme.pageWidth)
        .frame(maxHeight: .infinity)
        // Keyboard focus lives in the search field; buttons never take it,
        // so no focus ring lands on the filter or the action pill.
        .focusEffectDisabled()
        .background(Theme.surface(scheme))
        .overlay {
            let showHostReplyOverlay = model.isMossHostMode && model.page == .sessions && model.hostPendingReply != nil
            if model.form != nil || model.closeGate.asking || model.endArchiveGate.asking || showHostReplyOverlay {
                ZStack(alignment: .bottom) {
                    FormScrim { dismissForm() }
                    Group {
                        switch model.form {
                        case .newSession:
                            NewSessionForm(model: model) { s in open(s) }
                                .padding(.horizontal, 14)
                        case .note(let s): NoteForm(model: model, session: s)
                        case .message(let s): MessageForm(model: model, session: s)
                        case .rename(let s): RenameForm(model: model, session: s)
                        case nil:
                            if let list = model.closeGate.pending { CloseConfirmCard(model: model, sessions: list) }
                            else if let s = model.endArchiveGate.pending { EndArchiveConfirmCard(model: model, session: s) }
                            else if let reply = model.hostPendingReply, model.isMossHostMode, model.page == .sessions {
                                HostMossReplyCard(model: model, reply: reply)
                            }
                        }
                    }
                    .padding(.bottom, 54)
                    .onKeyPress(.escape) { dismissForm(); return .handled }
                }
                .transition(.opacity)
            }
        }
        .overlay(alignment: .bottom) {
            if let problem = model.openProblem {
                OpenProblemCard(problem: problem, copy: copy) { model.openProblem = nil }
                    .padding(.horizontal, 10)
                    .padding(.bottom, 50)
                    .transition(bottomTransition)
            }
        }
        // An action that didn't work, on any page, above its footer (F25).
        .overlay(alignment: .bottom) {
            if let notice = model.failures.current, model.form == nil {
                FailureNoticeView(model: model, notice: notice)
                    .padding(.horizontal, 10)
                    .padding(.bottom, model.page == .sessions ? 52 : model.page == .moss ? 66 : 10)
                    .transition(bottomTransition)
                    .id(notice.id)
            }
        }
        .animation(anim(.easeOut(duration: 0.2)), value: model.failures)
        .animation(anim(.easeOut(duration: 0.12)), value: menu)
        .animation(anim(.easeOut(duration: 0.15)), value: model.form)
        .animation(anim(.easeOut(duration: 0.15)), value: model.closeGate.asking)
        .animation(anim(.easeOut(duration: 0.15)), value: model.endArchiveGate.asking)
        .animation(anim(.easeOut(duration: 0.15)), value: model.hostPendingReply?.id)
        // A form takes the keyboard from the search field, and gives it back when it closes.
        .onChange(of: model.form) { _, _ in searchFocused = shouldFocusSearch }
        .animation(anim(.easeOut(duration: 0.15)), value: model.openProblem)
        .animation(anim(.easeOut(duration: 0.2)), value: RestoreBanner.shows(model))
        .animation(anim(.easeOut(duration: 0.2)), value: AccessLostBanner.shows())
        .animation(anim(.easeOut(duration: 0.2)), value: model.providerState)
        .animation(anim(.easeOut(duration: 0.2)), value: model.askDesk)
        .animation(anim(.easeOut(duration: 0.15)), value: model.page)
        .animation(anim(.easeOut(duration: 0.2)), value: QueueNudge.shows(model))
        .onChange(of: model.selectedID) { _, id in
            model.openProblem = nil
            // Selecting another row (the keyboard, a click) closes a reply line.
            if let open = model.replyOpenID, open != id { model.closeReply() }
        }
        .onChange(of: model.pins) { _, _ in clearRowHover(dropPointer: true) }
        .onChange(of: model.listItems.map(\.id)) { _, ids in
            // The hovered row went away (filtered, closed): drop its buttons.
            if let p = pointerRowID, !ids.contains(p) { pointerRowID = nil }
            if (hoveredID.map { !ids.contains($0) } ?? false) || (pendingHoverID.map { !ids.contains($0) } ?? false) {
                clearRowHover()
            }
            model.requestPanelResize()
        }
        .onChange(of: QueueNudge.shows(model)) { _, _ in model.requestPanelResize() }
        .onChange(of: hasExpandedRestoreSource) { _, _ in model.requestPanelResize() }
        .onChange(of: model.closeGate.asking) { _, _ in syncPanelHeightMetadata() }
        .onChange(of: model.endArchiveGate.asking) { _, _ in syncPanelHeightMetadata() }
        .onChange(of: model.replyOpenID) { _, id in
            if id != nil { replyFocused = true } else if shouldFocusSearch { searchFocused = true }
        }
        .onAppear {
            if shouldFocusSearch { searchFocused = true }
            // Right-click a row: everything for that session, as in Finder.
            if rightClicks == nil {
                rightClicks = NSEvent.addLocalMonitorForEvents(matching: .rightMouseDown) { event in
                    guard event.window is KeyPanel, model.page == .sessions, model.form == nil,
                          let id = pointerRowID ?? hoveredID else { return event }
                    model.selectedID = id
                    openMenu(.session(id, full: true))
                    return nil
                }
            }
            // Scrolling: drop the hovered row's buttons; rows passing under
            // the pointer aren't hovered until it moves again.
            if scrolls == nil {
                scrolls = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { event in
                    if event.window is KeyPanel {
                        hoverGate.scrolled(pointer: NSEvent.mouseLocation)
                        if menu == nil { clearRowHover(dropPointer: true) }
                        if model.page == .moss && (model.mentionHover != nil || model.mentionMachine.lit != nil) {
                            model.resetMentionHover()
                        }
                    }
                    return event
                }
            }
        }
        .onDisappear {
            searchFocused = false
            closeMenu()
            clearRowHover(dropPointer: true)
            if let monitor = rightClicks {
                NSEvent.removeMonitor(monitor)
                rightClicks = nil
            }
            if let monitor = scrolls {
                NSEvent.removeMonitor(monitor)
                scrolls = nil
            }
        }
    }

    // MARK: Search

    private var searchBar: some View {
        HStack(spacing: 10) {
            Image(systemName: Icons.search)
                .font(.system(size: 15, weight: .medium))
                .foregroundStyle(.tertiary)
            TextField(L.t("Search sessions…", "搜索会话…"), text: $model.query)
                .textFieldStyle(.plain)
                .font(.system(size: 17))
                .focused($searchFocused)
                .onSubmit {
                    flash("↵")
                    // Return answers the "stop reminding?" card when it is up,
                    // and runs the lit item when a menu is.
                    if model.closeGate.asking {
                        model.confirmClose()
                    } else if model.endArchiveGate.asking {
                        model.confirmEndAndArchive()
                    } else if menu != nil {
                        runMenuItem()
                    } else if model.page == .sessions, case let .noMatch(q)? = model.listItems.first {
                        // Nothing found: Return asks Moss (blocked quietly while interaction is frozen).
                        if model.interactionFrozen {
                            if let hint = model.networkFreezeHint { model.say(hint) }
                        } else {
                            model.askMossToFind(q)
                        }
                    } else {
                        perform(primaryAction)
                    }
                }
                .onKeyPress(.downArrow) { menu != nil ? moveInMenu(1) : model.move(1); return .handled }
                .onKeyPress(.upArrow) { menu != nil ? moveInMenu(-1) : model.move(-1); return .handled }
                .onKeyPress(.escape) { escape(); return .handled }
                .onKeyPress(.tab, phases: .down) { press in
                    model.stateFilter = StateFilterBar.cycle(model.stateFilter, forward: !press.modifiers.contains(.shift))
                    return .handled
                }
                .onKeyPress(phases: .down) { press in shortcut(press) }
            if let freezeReason = model.interactionFreezeReason {
                NetworkStatusCapsule(reason: freezeReason)
                    .transition(reduceMotion ? .opacity : .opacity.combined(with: .scale(scale: 0.96)))
            }
            if model.refreshing {
                ProgressView().controlSize(.small).scaleEffect(0.7)
            }
        }
        .padding(.horizontal, 16)
        .frame(height: 50)
    }

    // MARK: Content

    @ViewBuilder private var content: some View {
        switch model.phase {
        case .loading:
            ProgressView().controlSize(.small)
        case .notFound:
            GuideCard(
                symbol: "shippingbox",
                title: L.t("cc-moss isn't installed yet", "还没装 cc-moss"),
                message: L.t("The menubar app is a window onto the cc-moss command. Install it, then set it up:",
                             "菜单栏 App 只是 cc-moss 命令的一扇窗。先装上它，再设置一下："),
                command: "brew install larrykoo711/tap/cc-moss && cc-moss install",
                copy: copy
            )
        case .failed(let message):
            GuideCard(
                symbol: "exclamationmark.triangle",
                title: L.t("cc-moss had a problem", "cc-moss 出了点状况"),
                message: message,
                command: "cc-moss doctor",
                copy: copy
            )
        case .needsUpgrade:
            GuideCard(
                symbol: "arrow.up.circle",
                title: L.t("This app is older than your cc-moss", "这个 App 比你的 cc-moss 旧"),
                message: L.t("Update both together and they'll understand each other again:",
                             "两个一起升级，就又能对上话了："),
                command: "cc-moss update",
                copy: copy
            )
        case .ready where model.sessions.isEmpty && model.archived.isEmpty:
            GuideCard(
                symbol: "sparkles",
                title: L.t("No sessions yet", "还没有会话"),
                message: L.t("Start Claude Code or Antigravity as usual and it shows up here. Or start a named one:",
                             "照常打开 Claude Code 或 Antigravity，它就会出现在这里。也可以开一个带名字的："),
                command: "cc-moss new my-first-session",
                copy: copy
            )
        case .ready where !model.searching && model.projects.isEmpty && model.needsYouShown.isEmpty
            && model.olderShown.isEmpty && model.pinnedShown.isEmpty && model.archivedShown.isEmpty:
            VStack(spacing: 6) {
                Text(L.t("Nothing matches", "没有对得上的会话"))
                    .font(.system(size: 13, weight: .medium))
                Text(L.t("Try fewer words, or clear the filter.", "少打几个字，或者清掉筛选试试。"))
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
            }
        case .ready:
            sessionList
        }
    }

    private var sessionList: some View {
        ScrollViewReader { proxy in
            ScrollView {
                // One flat list (user 2026-10-19): a row moving into Pinned
                // is the same row moving, not a copy left behind still lit.
                LazyVStack(alignment: .leading, spacing: 0, pinnedViews: []) {
                    ForEach(model.listItems) { item in
                        switch item {
                        case .pinnedHeader: PinnedHeader()
                        case let .needsYouHeader(count): NeedsYouHeader(count: count)
                        case let .projectHeader(project, expanded, summary):
                            SectionHeader(project: project, expanded: expanded, summary: summary) {
                                model.toggleFolder(project.path, currentlyExpanded: expanded)
                            }
                        case .olderHeader: OlderGroupHeader(model: model)
                        case let .row(s, pinned): row(s, pinned: pinned)
                        case let .hit(h, closed): row(h.session, pinned: model.pins.contains(h.session.id), hit: h, closed: closed)
                        case .closedHeader: ClosedHeader()
                        case let .archivedHeader(count): ArchivedGroupHeader(model: model, count: count)
                        case .archivedResultsHeader: ArchivedResultsHeader()
                        case let .noMatch(q): AskMossCard(query: q) { model.askMossToFind(q) }
                        case let .askMoss(q): AskMossLine(query: q) { model.askMossToFind(q) }
                        case .saidHeader: SaidHeader()
                        case let .said(h):
                            row(h.session, pinned: model.pins.contains(h.session.id), hit: h,
                                closed: h.session.state == .closed && !h.session.isArchived)
                        }
                    }
                }
                .padding(.horizontal, 6)
                .padding(.bottom, 6)
            }
            .scrollIndicators(.automatic)
            .scrollBounceBehavior(.basedOnSize)
            .onChange(of: model.selectedID, initial: true) { old, id in
                guard let id else { return }
                if old == id {
                    // Waking from hibernation with a pre-selected row (notification / Mo bubble):
                    // wait one tick for LazyVStack to mount its rows before scrolling.
                    DispatchQueue.main.async {
                        proxy.scrollTo(id)
                    }
                } else {
                    if reduceMotion {
                        proxy.scrollTo(id)
                    } else {
                        withAnimation(.easeOut(duration: 0.1)) { proxy.scrollTo(id) }
                    }
                }
            }
            // The row you just wrote to moved: bring it into view, once the
            // refreshed order is drawn.
            .onChange(of: model.revealTick) { _, _ in
                guard let id = model.selectedID else { return }
                DispatchQueue.main.async {
                    if reduceMotion {
                        proxy.scrollTo(id)
                    } else {
                        withAnimation(.easeOut(duration: 0.2)) { proxy.scrollTo(id) }
                    }
                }
            }
            // Archived sits at the very bottom: opened, its rows would land
            // below the fold. Bring the group up, header first.
            .onChange(of: model.archivedExpanded) { _, open in
                guard open else { return }
                DispatchQueue.main.async {
                    if reduceMotion {
                        proxy.scrollTo("header:archived", anchor: .top)
                    } else {
                        withAnimation(.easeOut(duration: 0.25)) { proxy.scrollTo("header:archived", anchor: .top) }
                    }
                }
            }
        }
    }

    private func row(_ s: Session, pinned: Bool = false, hit: SearchHit? = nil, closed: Bool = false) -> some View {
        // A click only selects; opening is deliberate: the button that
        // appears at the end of the hovered row, the action pill below, or
        // Return (user 2026-10-16). The row carries its own actions: the
        // few used most, then "⋯" for the rest (user 2026-10-18).
        let menuOpen = menuRow == s.id
        let shown = s.id == hoveredID || menuOpen
        let actions = RowActions(s, hopeless: model.restoreIsHopeless(s))
        // A button, not a tap gesture: inside the scrolling list a tap
        // gesture never fired once the panel had the keyboard, so a click
        // selected nothing (user 2026-10-18). Its own buttons still win.
        let shownSession = s
        let lineOpen = model.replyOpenID == s.id
        let rowNote = model.rowNote.flatMap { $0.id == s.id ? $0 : nil }
        let note = rowNote?.text
        let asking = !closed && model.adoptAsk?.id == s.id
        let providerOpen = !closed && model.providerPlanID == s.id
        let sourceOpen = model.restoreSourceExpanded(s)
        let open = lineOpen || asking || providerOpen || sourceOpen
        return VStack(spacing: 0) {
            rowButton(s, shownSession: shownSession, menuOpen: menuOpen, shown: shown, actions: actions,
                      lineOpen: open, pinned: pinned, hit: hit, closed: closed)
            if providerOpen {
                ProviderRecoveryView(model: model, session: s)
                    .transition(.opacity)
            }
            if sourceOpen {
                RestoreSourceChoiceView(model: model, session: s)
            }
            if lineOpen {
                ReplyLineView(model: model, session: s, focused: $replyFocused)
                    .transition(.opacity)
            }
            if asking {
                AdoptConfirmView(model: model, session: s)
                    .transition(.opacity)
            }
            if let note {
                HStack(spacing: 5) {
                    Image(systemName: "info.circle").font(.system(size: 10.5, weight: .semibold))
                    Text(note).font(.system(size: Theme.FontSize.caption)).lineLimit(1)
                    if rowNote?.adopt == true {
                        Text("·")
                        Button { model.askToAdopt(s) } label: {
                            Text(L.t("Make recoverable →", "转为托管会话 →"))
                                .font(.system(size: Theme.FontSize.caption, weight: .medium))
                                .foregroundStyle(Theme.brand)
                        }
                        .buttonStyle(PressStyle())
                        .focusable(false)
                    }
                }
                .foregroundStyle(Theme.caption)
                .padding(.leading, 44)
                .padding(.bottom, 7)
                .frame(maxWidth: .infinity, alignment: .leading)
                .transition(.opacity)
            }
        }
        .background(RoundedRectangle(cornerRadius: Theme.Radius.md, style: .continuous).fill(open ? Theme.selection(scheme) : .clear))
        .clipped()
        .animation(anim(.easeOut(duration: 0.18)), value: open)
        .animation(anim(.easeOut(duration: 0.18)), value: note)
        // A hairline of air between rows: two lit neighbours never merge into one block.
        .padding(.vertical, 1)
    }

    private func rowButton(_ s: Session, shownSession: Session, menuOpen: Bool, shown: Bool, actions: RowActions,
                           lineOpen: Bool, pinned: Bool, hit: SearchHit? = nil, closed: Bool = false) -> some View {
        Button {
            model.selectedID = s.id
            // Waiting for you: a reply line opens right under it.
            model.openReply(s)
        } label: {
            let moving = !closed && model.adopting.contains(s.id)
            let sourceOpen = model.restoreSourceExpanded(s)
            SessionRow(session: shownSession, selected: !closed && s.id == model.selected?.id, hovered: shown,
                       actions: sourceOpen ? [] : closed ? [bringBackClosed(s)] : shown && !moving ? actions.inline.map { action($0, for: s) } : [],
                       more: !closed && shown && !moving && !actions.more.isEmpty ? { toggleMenu(.session(s.id, full: false)) } : nil,
                       menuOpen: menuOpen,
                       perform: { perform($0) },
                       problem: model.restoreProblem(s) ?? (closed ? nil : model.adoptProblems[s.id]),
                       pinned: pinned,
                       lineOpen: lineOpen,
                       pin: s.isMoss || s.isArchived ? nil : { model.togglePin(s) },
                       restoring: (s.state == .interrupted || closed) && model.restoreFlow.isRunning(s.id),
                       highlight: hit?.nameRanges ?? [],
                       folder: (hit != nil || (!pinned && !closed && !s.isArchived && s.state == .needsYou)) ? Self.folderName(s) : nil,
                       reason: hit?.reason.map(Self.reasonText),
                       progress: moving ? L.t("Moving to managed session…", "正在转为托管会话…")
                           : model.restoreFlow.starting[s.id]?.recoveryNotice,
                       providerStatus: closed || model.providerPlanID == s.id || model.recoveryOperations[s.id] != nil ? nil
                           : ProviderRecovery.state(s, confirmations: model.providerConfirmations),
                       showProviderPlan: { model.toggleProviderPlan(s) },
                       recoveryOperation: closed ? nil : model.recoveryOperations[s.id],
                       recoveryExpanded: model.providerPlanID == s.id,
                       restoreSourceExpanded: sourceOpen)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusable(false)
        .anchorPreference(key: MenuAnchorKey.self, value: .bounds) { menuOpen ? $0 : nil }
        .onContinuousHover { phase in
            switch phase {
            case .active:
                pointerRowID = s.id
                // Rows under an open menu stay put, and rows sliding
                // under a still pointer during a scroll aren't hovered.
                // Dwell briefly (`HoverTiming.row`) so sweeping down the list
                // never flickers inline action buttons on intermediate rows.
                guard menu == nil, hoverGate.allowsHover(pointer: NSEvent.mouseLocation) else { return }
                guard hoveredID != s.id, pendingHoverID != s.id else { return }
                hoverTask?.cancel()
                pendingHoverID = s.id
                hoverTask = Task { @MainActor in
                    try? await Task.sleep(for: HoverTiming.row)
                    guard !Task.isCancelled, menu == nil, pendingHoverID == s.id,
                          hoverGate.allowsHover(pointer: NSEvent.mouseLocation) else { return }
                    hoveredID = s.id
                }
            case .ended:
                if pointerRowID == s.id { pointerRowID = nil }
                if pendingHoverID == s.id {
                    hoverTask?.cancel()
                    hoverTask = nil
                    pendingHoverID = nil
                }
                if hoveredID == s.id { hoveredID = nil }
            }
        }
        .handCursor()
    }

    // MARK: Action bar

    private var actionBar: some View {
        HStack(spacing: 8) {
            if let toast {
                Label(toast, systemImage: Icons.copied)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(.green)
                    .transition(.opacity)
            } else if let notice = model.notice {
                Text(notice)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .tip(notice)
                    .transition(.opacity)
            } else {
                if model.phase == .ready { NewSessionButton { model.startNewSession() } }
            }
            Spacer()
            // Raycast's floating pill with the main action; the rest live on
            // each session's row (user 2026-10-18).
            if model.page == .sessions, let primary = primaryAction {
                PillButton(action: { perform(primary) }) {
                    HStack(spacing: 6) {
                        ActionIcon(action: primary, symbolSize: 11)
                        Text(primary.title).font(.system(size: 12, weight: .medium))
                            .lineLimit(1).fixedSize()
                        KeyCap(text: "↵", lit: litKey == "↵")
                    }
                }
                .tip(primary.help ?? primary.title)
                .padding(.horizontal, 3)
                .frame(height: 32)
                .fixedSize()
                .background(Capsule().fill(Theme.raised(scheme)))
                .overlay(Capsule().strokeBorder(Theme.hairline(scheme), lineWidth: 1))
                .shadow(color: .black.opacity(scheme == .dark ? 0.35 : 0.08), radius: 6, y: 2)
            }
        }
        .padding(.leading, 14)
        .padding(.trailing, 8)
        .frame(height: 46)
        .animation(anim(.easeOut(duration: 0.15)), value: toast)
        .animation(anim(.easeOut(duration: 0.15)), value: model.notice)
    }

    // MARK: Actions

    /// Shared by Return, the action pill and off-screen action checks.
    var primaryAction: PanelAction? {
        guard let s = model.selected, model.phase == .ready, !model.restoreSourceExpanded(s) else { return nil }
        // Asking "Move into tmux?": Return says yes, and the pill says so.
        if let ask = model.adoptAsk, ask.id == s.id {
            return PanelAction(title: AppModel.adoptTitle(s, named: ask.named), icon: Icons.adopt, shortcut: "↵") { model.adopt(s) }
        }
        if model.adopting.contains(s.id) { return nil }
        return action(RowActions(s, hopeless: model.restoreIsHopeless(s)).primary, for: s)
    }

    /// What one row action looks like and does.
    /// A closed session found by the search: bring it back.
    private func bringBackClosed(_ s: Session) -> PanelAction {
        PanelAction(title: L.t("Bring Back", "找回"), icon: Icons.restore, shortcut: "",
                    help: L.t("Start it again, right where the conversation left off.", "重新开起来，接着上次的对话。")) {
            model.restore(s)
        }
    }

    static func folderName(_ s: Session) -> String { (s.cwd as NSString).lastPathComponent }

    /// Why a result matched, when its name doesn't show it.
    static func reasonText(_ r: SearchHit.Reason) -> String {
        switch r {
        case let .path(q): L.t("in path: \(q)", "路径里有 \(q)")
        case let .note(text): L.t("note: \(text)", "便条：\(text)")
        case let .prompt(text): L.t("last said: \(text)", "最后说：\(text)")
        case let .said(text): L.t("said: \(text)", "说过：\(text)")
        }
    }

    /// Pin to the top of the list, or unpin (⌘P).
    private func pinAction(for s: Session) -> PanelAction {
        let pinned = model.pins.contains(s.id)
        return PanelAction(title: pinned ? L.t("Unpin", "取消置顶") : L.t("Pin", "置顶"),
                           icon: pinned ? "pin.slash" : "pin", shortcut: "⌘P") {
            model.togglePin(s)
        }
    }

    private func action(_ kind: RowAction, for s: Session) -> PanelAction {
        switch kind {
        case .open:
            let terminal = model.terminals.current
            return PanelAction(title: L.t("Open", "打开"), icon: Icons.open, shortcut: "↵",
                               image: terminal.map { TerminalPrefs.icon($0, size: 16) },
                               help: terminal.map { L.t("Open in \($0.terminal.displayName)", "在\(zhPad($0.terminal.displayName))里打开") }) {
                open(s)
            }
        case .bringBack:
            return PanelAction(title: model.restoreFlow.isRunning(s.id) ? L.t("Bringing Back…", "正在找回…") : L.t("Bring Back", "找回"),
                               icon: Icons.restore, shortcut: "↵",
                               help: L.t("Restart as a recoverable session, right where the conversation left off.",
                                         "重新开起来，接着上次的对话继续。")) {
                model.restore(s)
            }
        case .stopReminding:
            // Nothing to bring back: offer to stop reminding instead.
            return PanelAction(title: L.t("Stop Reminding", "不再提醒"), icon: Icons.dismiss, shortcut: "↵",
                               help: L.t("Never offer this one for restore again. Still visible in History.",
                                         "以后不再提示找回；历史列表里仍可查看。")) {
                model.close([s])
            }
        case .copyPath:
            // Outside tmux an attach command is no use; its folder is (user 2026-10-16).
            let main = !s.canOpen && s.state != .interrupted
            return PanelAction(title: L.t("Copy Folder Path", "复制目录路径"), icon: Icons.copyPath, shortcut: main ? "↵" : "",
                               help: main ? L.t("Unmanaged session, so it can't be opened from here. It lives in the terminal tab it was started in.",
                                                "非托管会话，没法从这里打开；它还在当初启动它的那个终端标签页里。") : nil) {
                copy(s.cwd)
            }
        case .copyCommand:
            return PanelAction(title: L.t("Copy Command", "复制命令"), icon: Icons.copy, shortcut: "⇧⌘C") {
                if model.permitsRecordTarget(s) { copy(model.attachCommand(s)) }
            }
        case .copyRestoreCommand:
            // The way back that needs no app: paste it in a terminal.
            return PanelAction(title: L.t("Copy Restore Command", "复制找回命令"), icon: Icons.copy, shortcut: "⇧⌘C") {
                if model.permitsRecordTarget(s) { copy(model.restoreCommand(s)) }
            }
        case .message:
            return PanelAction(title: L.t("Send a Message…", "发消息…"), icon: Icons.message, shortcut: "⌘E",
                               help: L.t("Type something into this session, as if in its terminal",
                                         "替你在这个会话里输入一段话，就像在它的终端里打字")) {
                model.writeMessage(s)
            }
        case .rename:
            return PanelAction(title: L.t("Rename…", "重命名…"), icon: Icons.rename, shortcut: "") {
                model.startRename(s)
            }
        case .note:
            return PanelAction(title: L.t("Write a Note…", "写便条…"), icon: Icons.note, shortcut: "",
                               help: L.t("Write a note on this session", "给这个会话写一句便条")) {
                model.editNote(s)
            }
        case .close:
            return PanelAction(title: L.t("Stop Reminding…", "不再提醒…"), icon: Icons.dismiss, shortcut: "") {
                model.askToClose([s])
            }
        case .adopt:
            let wait = AppModel.adoptWait(s)
            return PanelAction(title: AppModel.adoptTitle(s), icon: Icons.adopt, shortcut: "",
                               help: wait ?? L.t("Ends it in its current terminal and continues as a managed session; the conversation is kept.",
                                                 "结束它在原终端里的进程，转为托管会话继续运行，对话不会丢。"),
                               disabled: wait != nil) {
                model.askToAdopt(s)
            }
        case .archive:
            return PanelAction(title: L.t("Archive", "归档"), icon: Icons.archive, shortcut: "",
                               help: L.t("Put it away in Archived. Bring it back any time.", "收进已归档，随时可以拿回来。")) {
                model.archive(s)
            }
        case .endAndArchive:
            return PanelAction(title: L.t("End and Archive…", "结束并归档…"), icon: Icons.archive, shortcut: "",
                               help: L.t("End it and put it in Archived. The conversation stays.", "结束它并收进归档，对话会留着。")) {
                model.askToEndAndArchive(s)
            }
        case .unarchive:
            return PanelAction(title: L.t("Bring Back", "拿回来"), icon: Icons.unarchive, shortcut: "↵",
                               help: L.t("Put it back in the list.", "放回列表里。")) {
                model.unarchive(s)
            }
        case .cleanUp:
            return PanelAction(title: L.t("Clean Up", "清理"), icon: Icons.cleanUp, shortcut: "",
                               help: L.t("Ask Moss to delete it. Moss asks you first, and the chat goes to the Trash.",
                                         "让 Moss 删掉它。Moss 会先问你，对话记录进废纸篓。")) {
                model.cleanUp(s)
            }
        case .providerPlan:
            return PanelAction(title: L.t("Model and Provider…", "模型与渠道…"), icon: Icons.provider, shortcut: "") {
                model.toggleProviderPlan(s)
            }
        case .restart:
            return PanelAction(title: L.t("Restart Session", "重开会话"), icon: Icons.restart, shortcut: "",
                               help: L.t("Reopen it in the same place and continue this conversation.",
                                         "在原处重新打开，继续这段对话。")) {
                model.restart(s)
            }
        }
    }

    /// cc-moss's own menu, behind the rail's gear: what isn't about one
    /// session, in the order a Mac app's own menu has it: about and
    /// updates, settings, help, quit. (New Session is in the footer and ⌘N;
    /// Refresh is ⌘R, the list refreshes by itself.)
    private var appSections: [[PanelAction]] {
        let about = PanelAction(title: L.t("About cc-moss", "关于 cc-moss"), icon: Icons.about, shortcut: "",
                                detail: model.version) { showSettings(.about) }
        let update: PanelAction = if let update = model.update {
            PanelAction(title: L.t("Update to \(update.latest)…", "更新到 \(update.latest)…"), icon: Icons.update, shortcut: "",
                        help: L.t("Runs cc-moss update in your terminal.", "在终端里运行 cc-moss update。"), dot: true) {
                model.runUpdate()
            }
        } else {
            PanelAction(title: L.t("Check for Updates…", "检查更新…"), icon: Icons.update, shortcut: "",
                        help: L.t("Settings › About shows whether a newer cc-moss is out.",
                                  "在 设置 › 关于 里查看有没有新版本。")) { showSettings(.about) }
        }
        let webAvail = model.webConsoleAvailability
        return [
            [about, update],
            [PanelAction(title: L.t("Open Web Console", "打开控制台"),
                         icon: Icons.webConsole,
                         shortcut: webAvail.enabled ? "⌘O" : "",
                         help: webAvail.enabled
                             ? L.t("See Moss's tasks, memory, and activity in your browser.",
                                   "在浏览器里查看 Moss 的任务、记忆和记录。")
                             : webAvail.reason,
                         disabled: !webAvail.enabled,
                         blocksInteraction: !webAvail.enabled) {
                 guard webAvail.enabled else { return }
                 openWebConsole()
             },
             PanelAction(title: L.t("Settings…", "设置…"), icon: Icons.settings, shortcut: "⌘,") { showSettings() }],
            [PanelAction(title: L.t("User Guide", "使用手册"), icon: Icons.guide, shortcut: "") {
                 open(L.t("https://github.com/larrykoo711/cc-moss/blob/main/docs/guide.en.md",
                          "https://github.com/larrykoo711/cc-moss/blob/main/docs/guide.md"))
             },
             PanelAction(title: L.t("Report a Problem", "报告问题"), icon: Icons.feedback, shortcut: "") {
                 open("https://github.com/larrykoo711/cc-moss/issues/new/choose")
             }],
            [PanelAction(title: L.t("Quit cc-moss", "退出 cc-moss"), icon: Icons.quit, shortcut: "⌘Q") {
                NSApplication.shared.terminate(nil)
            }],
        ]
    }

    private func open(_ link: String) {
        if let url = URL(string: link) { NSWorkspace.shared.open(url) }
    }

    private func sections(for menu: PanelMenu) -> [[PanelAction]] {
        switch menu {
        case .app:
            return appSections
        case let .session(id, full):
            guard let s = model.sessions.first(where: { $0.id == id }) ?? model.archived.first(where: { $0.id == id })
                ?? model.moss.flatMap({ $0.id == id ? $0 : nil }) else { return [] }
            let actions = RowActions(s, hopeless: model.restoreIsHopeless(s))
            var sections = (full ? actions.all : actions.more).map { $0.map { action($0, for: s) } }
            // Moss is pinned already, above everything; archived ones aren't in the list.
            if !s.isMoss && !s.isArchived { sections.append([pinAction(for: s)]) }
            return sections
        case .palette:
            return []
        }
    }

    // MARK: Command Palette

    private func paletteSession(for mode: CommandPaletteMode) -> Session? {
        guard case let .context(id) = mode else { return nil }
        return model.sessions.first(where: { $0.id == id })
            ?? model.archived.first(where: { $0.id == id })
            ?? model.moss.flatMap { $0.id == id ? $0 : nil }
    }

    private func contextPaletteEntries(for mode: CommandPaletteMode) -> [PaletteEntry] {
        guard let s = paletteSession(for: mode) else { return [] }
        let rowActions = RowActions(s, hopeless: model.restoreIsHopeless(s))
        var entries: [PaletteEntry] = rowActions.all.flatMap { $0 }.map { kind in
            let a = action(kind, for: s)
            return PaletteEntry(
                descriptor: CommandDescriptor(
                    id: .sessionAction(kind),
                    group: .session,
                    title: a.title,
                    icon: a.icon,
                    shortcut: a.shortcut,
                    keywords: Self.keywords(for: kind),
                    disabled: a.disabled,
                    blocksInteraction: a.blocksInteraction,
                    help: a.help
                ),
                image: a.image,
                perform: a.perform
            )
        }
        if !s.isMoss && !s.isArchived {
            let p = pinAction(for: s)
            entries.append(PaletteEntry(
                descriptor: CommandDescriptor(
                    id: .sessionPin,
                    group: .session,
                    title: p.title,
                    icon: p.icon,
                    shortcut: p.shortcut,
                    keywords: ["pin", "unpin", "top", "置顶", "取消置顶"]
                ),
                perform: p.perform
            ))
        }
        return entries
    }

    private func globalPaletteEntries() -> [PaletteEntry] {
        let endArchivable = model.selected.flatMap { Archive.endAllowed($0) ? $0 : nil }
        let webAvail = model.webConsoleAvailability
        let pageIndex: Int = switch model.page {
        case .sessions: 0
        case .queue: 1
        case .moss: 2
        }
        let ctx = CommandCatalogContext(
            phaseReady: model.phase == .ready,
            cliAvailable: model.client != nil,
            needsYouCount: model.allNeedsYou.count,
            restorableCount: model.restoreGroups.recent.count,
            restoreInFlight: model.restoreFlow.busy,
            endArchivableSessionTitle: endArchivable?.title,
            webConsoleEnabled: webAvail.enabled,
            webConsoleReason: CommandRegistry.plainWebConsoleReason(
                status: model.mossDesk.status,
                cliAvailable: model.client != nil
            ),
            isHostMode: model.isMossHostMode,
            canOpenMoss: model.canOpenMoss,
            currentDefaultAgent: model.defaultAgent,
            switchingDefaultAgent: model.switchingDefaultAgent,
            syncingToolkitSkills: model.syncingToolkitSkills,
            queueCount: model.queueCount,
            currentPage: pageIndex
        )
        return CommandRegistry.globalCommands(context: ctx).map { descriptor in
            PaletteEntry(descriptor: descriptor) {
                executeGlobalCommand(descriptor.id, endArchivable: endArchivable)
            }
        }
    }

    private func executeGlobalCommand(_ id: CommandID, endArchivable: Session?) {
        switch id {
        case .nextNeedsYou:
            model.jumpToNextNeedsYou()
        case .newSession:
            if model.phase == .ready { model.startNewSession() }
        case .restoreAll:
            model.restoreAll()
        case .endAndArchive:
            if let s = endArchivable { model.askToEndAndArchive(s) }
        case .openWebConsole:
            openWebConsole()
        case .openMossTerminal:
            openMossInTerminal()
        case .switchDefaultAgent:
            model.switchDefaultAgent()
        case .syncSkills:
            model.syncToolkitSkills()
        case .refresh:
            model.refresh()
        case .goSessions:
            model.page = .sessions
        case .goQueue:
            model.showQueue()
        case .goMoss:
            model.showMoss()
        case .openSettings:
            showSettings()
        case .exportDiagnostics:
            exportDiagnosticsBundle()
        case .copyDiagnosticSummary:
            copyDiagnosticsSummary()
        case .openLogsFolder:
            model.openLogsFolder()
            closePanel()
        case .sessionAction, .sessionPin:
            break
        }
    }

    private func exportDiagnosticsBundle() {
        model.say(L.t("Exporting diagnostic bundle…", "正在导出诊断包…"))
        Task {
            switch await model.exportDiagnosticsBundle() {
            case .success(let res):
                model.say(L.t(
                    "Exported \(res.filename) (\(res.formattedBytes)).",
                    "已导出 \(res.filename)（\(res.formattedBytes)）。"
                ))
            case .failure(let error):
                model.say(L.t(
                    "Couldn't export diagnostics: \(AppModel.describe(error))",
                    "导出诊断包失败：\(AppModel.describe(error))"
                ))
            }
        }
    }

    private func copyDiagnosticsSummary() {
        Task {
            switch await model.copyDiagnosticsSummary() {
            case .success:
                model.say(L.t("Diagnostic summary copied.", "已复制 24 小时诊断摘要。"))
            case .failure(let error):
                model.say(L.t(
                    "Couldn't copy summary: \(AppModel.describe(error))",
                    "复制诊断摘要失败：\(AppModel.describe(error))"
                ))
            }
        }
    }

    private func openMossInTerminal() {
        let onOpened: @MainActor (Bool) -> Void = { opened in
            if opened { closePanel() }
        }
        if model.canOpenMoss {
            model.openMoss(done: onOpened)
        } else {
            model.openMossWindow(done: onOpened)
        }
    }

    private static func keywords(for action: RowAction) -> [String] {
        switch action {
        case .open: ["open", "terminal", "attach", "打开", "终端"]
        case .bringBack: ["restore", "bring back", "recover", "找回", "恢复"]
        case .stopReminding, .close: ["dismiss", "close", "stop", "不再提醒", "关闭"]
        case .message: ["message", "send", "reply", "发消息", "回复"]
        case .rename: ["rename", "name", "重命名", "改名"]
        case .note: ["note", "memo", "便条", "备注"]
        case .copyCommand, .copyRestoreCommand: ["copy", "command", "复制", "命令"]
        case .copyPath: ["copy", "path", "folder", "复制", "路径", "文件夹"]
        case .adopt: ["adopt", "move", "移进"]
        case .archive: ["archive", "归档"]
        case .endAndArchive: ["end", "archive", "stop", "结束", "归档"]
        case .unarchive: ["unarchive", "bring back", "拿回来", "恢复"]
        case .cleanUp: ["clean", "delete", "trash", "清理", "删除"]
        case .restart: ["restart", "reopen", "重开", "重启"]
        case .providerPlan: ["model", "provider", "模型", "渠道"]
        }
    }

    // MARK: Menus

    private var menuRow: String? {
        if case let .session(id, _) = menu { id } else { nil }
    }

    private var hasExpandedRestoreSource: Bool {
        (model.sessions + (model.closedPool ?? [])).contains { model.restoreSourceExpanded($0) }
    }

    /// Temporary minimum panel height while overlays (forms, command palette,
    /// actions menus, or confirmation cards) are open over a compact list.
    private var overlayFloor: CGFloat {
        var floor: CGFloat = 0
        if let form = model.form {
            switch form {
            case .newSession: floor = max(floor, 430)
            case .note, .message, .rename: floor = max(floor, 340)
            }
        }
        if model.closeGate.asking || model.endArchiveGate.asking { floor = max(floor, 300) }
        if model.isMossHostMode && model.page == .sessions && model.hostPendingReply != nil { floor = max(floor, 340) }
        if model.openProblem != nil { floor = max(floor, 320) }
        if let menu {
            switch menu {
            case .palette:
                floor = max(floor, 430)
            case .app, .session:
                let secs = menuSections.isEmpty ? sections(for: menu) : menuSections
                floor = max(floor, ceil(ActionsMenu.height(secs)) + 64)
            }
        }
        return floor
    }

    private func syncPanelHeightMetadata() {
        model.updatePanelOverlayState(floor: overlayFloor, menuOpen: menu != nil)
    }

    private func clearRowHover(dropPointer: Bool = false) {
        hoverTask?.cancel()
        hoverTask = nil
        pendingHoverID = nil
        hoveredID = nil
        if dropPointer { pointerRowID = nil }
        model.updatePanelRowHovered(false)
    }

    private func captureFocusBeforePalette() {
        if replyFocused || (model.page == .sessions && model.replyOpenID != nil) {
            previousFocus = .reply
        } else if searchFocused || shouldFocusSearch {
            previousFocus = .search
        } else if model.page == .moss && model.mossTyping && !model.isMossHostMode {
            previousFocus = .mossInput
        } else {
            previousFocus = .none
        }
    }

    private func openPalette(_ mode: CommandPaletteMode) {
        if menu == .palette(mode) {
            closeMenu()
            return
        }
        if !isPaletteOpen {
            captureFocusBeforePalette()
        }
        clearRowHover()
        menuSections = []
        menuIndex = nil
        menu = .palette(mode)
    }

    private func openMenu(_ next: PanelMenu, keyboard: Bool = false) {
        if case let .palette(mode) = next {
            openPalette(mode)
            return
        }
        clearRowHover()
        menuSections = sections(for: next)
        menuIndex = keyboard ? 0 : nil
        menu = next
    }

    private func toggleMenu(_ next: PanelMenu, keyboard: Bool = false) {
        if menu == next { closeMenu() } else { openMenu(next, keyboard: keyboard) }
    }

    private func closeMenu(restoreFocus: Bool = true) {
        let wasPalette = isPaletteOpen
        let targetFocus = previousFocus
        menu = nil
        menuIndex = nil
        menuSections = []
        if wasPalette {
            previousFocus = .none
        }
        guard wasPalette && restoreFocus else { return }
        DispatchQueue.main.async {
            switch targetFocus {
            case .reply:
                if model.page == .sessions && model.replyOpenID != nil && !isModalFormOpen {
                    replyFocused = true
                }
            case .search:
                if shouldFocusSearch { searchFocused = true }
            case .mossInput:
                if model.page == .moss && model.mossTyping && !model.isMossHostMode && !isModalFormOpen {
                    model.mossInputFocusTick += 1
                }
            case .none:
                break
            }
        }
    }

    /// ⌘K: searchable context actions for the selected session, or global palette if none.
    private func commandK() {
        if model.page == .sessions, model.phase == .ready, let s = model.selected {
            openPalette(.context(sessionID: s.id))
        } else {
            openPalette(.global)
        }
    }

    /// ⌘⇧P: searchable panel-wide global command palette.
    private func commandShiftP() {
        openPalette(.global)
    }

    private func moveInMenu(_ step: Int) {
        let items = Array(menuSections.joined())
        let count = items.count
        guard count > 0 else { return }
        var next = ((menuIndex ?? (step > 0 ? -1 : count)) + step + count) % count
        for _ in 0..<count {
            if !items[next].blocksInteraction {
                menuIndex = next
                return
            }
            next = (next + (step >= 0 ? 1 : -1) + count) % count
        }
        menuIndex = nil
    }

    private func runMenuItem() {
        let items = Array(menuSections.joined())
        guard let i = menuIndex, items.indices.contains(i), !items[i].blocksInteraction else { return }
        closeMenu()
        items[i].perform()
    }

    /// Under its row, right edges lined up (above it when there's no room
    /// below).
    private func menuOffset(_ menu: PanelMenu, sections: [[PanelAction]], row: CGRect?, in size: CGSize) -> CGSize {
        let height = ActionsMenu.height(sections), width = ActionsMenu.width
        let floor = size.height - 50 // the action bar
        guard case .session = menu, let row else {
            // cc-moss's own, from the gear at the rail's foot: up and to the right.
            return CGSize(width: Theme.railWidth + 6, height: size.height - height - 10)
        }
        let below = row.maxY - 2
        let y = below + height <= floor ? below : max(row.minY - height + 2, 8)
        return CGSize(width: min(row.maxX - width - 4, size.width - width - 8), height: y)
    }

    private func dismissForm() {
        // A message on its way can't be called back: Esc and the scrim wait.
        guard !model.sendFlow.isSending else { return }
        model.form = nil
        model.closeGate.cancel()
        model.endArchiveGate.cancel()
        if model.hostPendingReply != nil {
            model.dismissHostReply()
        }
    }

    private func perform(_ action: PanelAction?) {
        closeMenu()
        action?.perform()
    }

    /// Open in the chosen terminal and get out of the way; if that fails,
    /// stay and say what to do instead.
    private func open(_ s: Session) {
        let panel = NSApplication.shared.keyWindow
        model.open(s) { opened in if opened { panel?.close() } }
    }

    private func copy(_ text: String) {
        model.copy(text)
        toast = L.t("Copied", "已复制")
        Task {
            try? await Task.sleep(nanoseconds: 1_500_000_000)
            toast = nil
        }
    }

    /// Light a shortcut's key caps briefly, so the keyboard gets feedback too.
    private func flash(_ key: String) {
        litKey = key
        Task {
            try? await Task.sleep(nanoseconds: 180_000_000)
            if litKey == key { litKey = nil }
        }
    }

    private func openWebConsole() {
        guard model.webConsoleAvailability.enabled else {
            if let reason = model.webConsoleAvailability.reason { model.say(reason) }
            return
        }
        closeMenu()
        model.openWebConsole { closePanel() }
    }

    private func showSettings(_ tab: SettingsView.Tab? = nil) {
        if let tab { SettingsView.show(tab) }
        closePanel()
        openWindow(id: "settings")
        SettingsWindow.bringToFront()
    }

    private func showMossSettings() {
        SettingsView.show(.moss)
        showSettings()
    }

    private func escape() {
        if model.providerPlanID != nil {
            model.providerPlanID = nil
        } else if model.failures.current != nil && model.form == nil && !model.closeGate.asking && !model.endArchiveGate.asking {
            model.failures.dismiss()
        } else if model.form != nil || model.closeGate.asking || model.endArchiveGate.asking {
            dismissForm()
        } else if menu != nil {
            closeMenu()
        } else if model.adoptAsk != nil {
            model.cancelAdopt()
        } else if model.openProblem != nil {
            model.openProblem = nil
        } else if model.stateFilter != nil {
            model.stateFilter = nil
        } else if !model.query.isEmpty {
            model.query = ""
        } else if model.mentionHover != nil {
            model.resetMentionHover()
        } else {
            closePanel()
        }
    }

    private func handlePanelCancel() -> Bool {
        if menu != nil {
            closeMenu()
            return true
        }
        if isModalFormOpen {
            dismissForm()
            return true
        }
        if model.providerPlanID != nil {
            model.providerPlanID = nil
            return true
        }
        if model.mentionHover != nil {
            model.resetMentionHover()
            return true
        }
        return false
    }

    private func handleKeyEvent(_ event: NSEvent) -> Bool {
        let keyPanel = event.window as? KeyPanel
        let composing = keyPanel?.isIMEComposing ?? imeComposing()
        let textState = keyPanel?.textInputState ?? (focused: false, hasSelection: false)
        var mods: ShortcutModifiers = []
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if flags.contains(.command) { mods.insert(.command) }
        if flags.contains(.shift) { mods.insert(.shift) }
        if flags.contains(.option) { mods.insert(.option) }
        if flags.contains(.control) { mods.insert(.control) }
        let context = PanelKeyContext(
            imeComposing: composing,
            textInputFocused: textState.focused,
            textHasSelection: textState.hasSelection,
            paletteOpen: isPaletteOpen,
            modalFormOpen: isModalFormOpen,
            onSessionsPage: model.page == .sessions,
            phaseReady: model.phase == .ready
        )
        switch PanelKeyRouter.decide(
            charactersIgnoringModifiers: event.charactersIgnoringModifiers ?? "",
            keyCode: event.keyCode,
            modifiers: mods,
            context: context
        ) {
        case let .perform(command):
            performKeyCommand(command)
            return true
        case .suppress:
            return true
        case .passThrough:
            return false
        }
    }

    private func performKeyCommand(_ command: PanelKeyCommand) {
        switch command {
        case .openContextPalette:
            commandK()
        case .openGlobalPalette:
            commandShiftP()
        case .togglePin:
            if let s = model.selected, !s.isMoss, !s.isArchived, model.page == .sessions {
                model.togglePin(s)
            }
        case .newSession:
            if model.phase == .ready {
                closeMenu(restoreFocus: false)
                model.startNewSession()
            }
        case .refresh:
            model.refresh()
        case .openSettings:
            closeMenu(restoreFocus: false)
            showSettings()
        case .openWebConsole:
            openWebConsole()
        case .messageOrNote:
            if let s = model.selected, model.phase == .ready, model.page == .sessions {
                Message.allowed(s) ? model.writeMessage(s) : model.editNote(s)
            }
        case .copyCommand:
            if let s = model.selected, model.page == .sessions, model.permitsRecordTarget(s) {
                copy(s.state == .interrupted ? model.restoreCommand(s) : model.attachCommand(s))
            }
        case .quit:
            NSApplication.shared.terminate(nil)
        case let .selectPage(index):
            closeMenu(restoreFocus: false)
            switch index {
            case 0: model.page = .sessions
            case 1: model.showQueue()
            case 2: model.showMoss()
            default: break
            }
        }
    }

    private func shortcut(_ press: KeyPress) -> KeyPress.Result {
        var mods: ShortcutModifiers = []
        if press.modifiers.contains(.command) { mods.insert(.command) }
        if press.modifiers.contains(.shift) { mods.insert(.shift) }
        if press.modifiers.contains(.option) { mods.insert(.option) }
        if press.modifiers.contains(.control) { mods.insert(.control) }
        let context = PanelKeyContext(
            imeComposing: imeComposing(),
            textInputFocused: true,
            textHasSelection: false,
            paletteOpen: isPaletteOpen,
            modalFormOpen: isModalFormOpen,
            onSessionsPage: model.page == .sessions,
            phaseReady: model.phase == .ready
        )
        guard let command = PanelKeyRouter.route(
            charactersIgnoringModifiers: press.characters,
            keyCode: 0,
            modifiers: mods,
            context: context
        ) else {
            return .ignored
        }
        performKeyCommand(command)
        return .handled
    }
}

/// Named coordinate space for measuring non-scrolling top chrome across pages.
enum PanelLayoutSpace {
    static let page = "cc-moss.panel.page"
}

private struct HasPanelLayoutSpaceKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    var hasPanelLayoutSpace: Bool {
        get { self[HasPanelLayoutSpaceKey.self] }
        set { self[HasPanelLayoutSpaceKey.self] = newValue }
    }
}

/// Bridges `PanelView`'s root keyboard and cancel handlers onto its hosting `KeyPanel`.
private struct KeyPanelBridge: NSViewRepresentable {
    let onKeyCommand: (NSEvent) -> Bool
    let onCancel: () -> Bool

    func makeNSView(context: Context) -> BridgeView {
        BridgeView(onKeyCommand: onKeyCommand, onCancel: onCancel)
    }

    func updateNSView(_ view: BridgeView, context: Context) {
        view.onKeyCommand = onKeyCommand
        view.onCancel = onCancel
        view.attach(to: view.window as? KeyPanel)
    }

    static func dismantleNSView(_ view: BridgeView, coordinator: ()) {
        view.detach()
    }

    final class BridgeView: NSView {
        var onKeyCommand: (NSEvent) -> Bool
        var onCancel: () -> Bool
        private weak var attachedPanel: KeyPanel?

        init(onKeyCommand: @escaping (NSEvent) -> Bool, onCancel: @escaping () -> Bool) {
            self.onKeyCommand = onKeyCommand
            self.onCancel = onCancel
            super.init(frame: .zero)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError() }

        override func viewWillMove(toWindow newWindow: NSWindow?) {
            if newWindow == nil { detach() }
            super.viewWillMove(toWindow: newWindow)
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            attach(to: window as? KeyPanel)
        }

        func attach(to panel: KeyPanel?) {
            if let old = attachedPanel, old !== panel {
                old.onKeyCommand = nil
                old.onCancel = nil
            }
            attachedPanel = panel
            guard let panel else { return }
            panel.onKeyCommand = { [weak self] event in self?.onKeyCommand(event) ?? false }
            panel.onCancel = { [weak self] in self?.onCancel() ?? false }
        }

        func detach() {
            attachedPanel?.onKeyCommand = nil
            attachedPanel?.onCancel = nil
            attachedPanel = nil
        }
    }
}

/// A menu in the panel: one session's ("⋯" shows what its row doesn't;
/// right-click shows everything), cc-moss's own behind the rail's gear,
/// or the searchable command palette (`⌘K` / `⌘⇧P`).
enum PanelMenu: Equatable {
    case session(String, full: Bool)
    case app
    case palette(CommandPaletteMode)

    var probeDescription: String {
        switch self {
        case .app: "app"
        case .session: "session"
        case .palette(.global): "palette(global)"
        case .palette(.context): "palette(context)"
        }
    }
}

/// Where the open session menu's row is, so the menu can sit under it.
struct MenuAnchorKey: PreferenceKey {
    static let defaultValue: Anchor<CGRect>? = nil
    static func reduce(value: inout Anchor<CGRect>?, nextValue: () -> Anchor<CGRect>?) {
        value = value ?? nextValue()
    }
}

struct PanelAction: Identifiable {
    /// Stable across redraws: a fresh id on every refresh made the row's
    /// buttons drop and reappear (a blink every few seconds).
    var id: String { "\(icon)|\(title)" }
    let title: String
    var icon: String = Icons.copy
    let shortcut: String
    /// Shown instead of `icon`: the chosen terminal's own app icon.
    var image: NSImage?
    var help: String?
    /// A brand dot after the title: something new (an update).
    var dot = false
    /// Dim words at the right end, where a shortcut would go (a version).
    var detail: String?
    /// Shown dimmed; clicking it says why it waits instead.
    var disabled = false
    /// Completely non-interactive (no hover highlight, no click action, tooltip still explains why).
    var blocksInteraction = false
    let perform: () -> Void
}

/// The line under a session's row for answering it in place: one line
/// (up to three), Claude Code's suggestion already in it and selected.
/// Return sends, ⇧Return makes a new line, Esc closes, ↓/↑ go to the next
/// or previous session waiting for you.
struct ReplyLineView: View {
    @Bindable var model: AppModel
    let session: Session
    var focused: FocusState<Bool>.Binding
    @State private var hovering = false
    @Environment(\.colorScheme) private var scheme

    private var sending: Bool { model.replyFlow.isSending }
    private var hasText: Bool { ReplyLine.toSend(model.replyDraft) != nil }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .bottom, spacing: 6) {
                TextField(ReplyLine.busy(session) ? L.t("It's busy; this waits until it's done", "它在忙，发出去会排在这一轮后面")
                                                  : L.t("Reply…", "回一句…"),
                          text: $model.replyDraft, axis: .vertical)
                    .textFieldStyle(.plain)
                    .font(.system(size: 13))
                    // An untouched suggestion is as quiet as a placeholder.
                    .foregroundStyle(model.replyField.untouched ? AnyShapeStyle(.tertiary) : AnyShapeStyle(.primary))
                    .simultaneousGesture(TapGesture().onEnded { model.replyEngaged() })
                    .onKeyPress(keys: [.leftArrow, .rightArrow]) { _ in model.replyEngaged(); return .ignored }
                    .lineLimit(1...3)
                    .focused(focused)
                    .disabled(sending)
                    // On its way: the words step back for "Sending…".
                    .opacity(sending ? 0 : 1)
                    .onChange(of: model.replyDraft) { _, text in model.replyEdited(text) }
                    .onKeyPress(.return, phases: .down) { press in
                        guard !imeComposing() else { return .ignored }
                        if press.modifiers.contains(.shift) {
                            NSApp.sendAction(#selector(NSResponder.insertNewlineIgnoringFieldEditor(_:)), to: nil, from: nil)
                        } else {
                            model.sendReply(session)
                        }
                        return .handled
                    }
                    .onKeyPress(.escape) {
                        guard !imeComposing() else { return .ignored }
                        model.closeReply()
                        return .handled
                    }
                    .onKeyPress(.downArrow) { imeComposing() ? .ignored : move(backwards: false) }
                    .onKeyPress(.upArrow) { imeComposing() ? .ignored : move(backwards: true) }
                    .padding(.horizontal, 9)
                    .padding(.vertical, 6)
                    .frame(minHeight: 30)
                    .background(RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .fill(Color.primary.opacity(scheme == .dark ? 0.06 : 0.04)))
                    .overlay {
                        if sending {
                            ZStack {
                                HStack(spacing: 6) {
                                    ProgressView().controlSize(.mini)
                                    Text(L.t("Sending…", "发送中…"))
                                        .font(.system(size: 12))
                                        .foregroundStyle(.secondary)
                                }
                            }
                            .contentShape(Rectangle())
                            .transition(.opacity)
                        }
                    }
                Button { model.sendReply(session) } label: {
                    Image(systemName: Icons.message)
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(hasText && (hovering || !sending) ? AnyShapeStyle(Theme.brand) : AnyShapeStyle(.secondary))
                        .frame(width: 28, height: 30)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PressStyle())
                .focusable(false)
                .disabled(!hasText || sending)
                .allowsHitTesting(!sending)
                .delayedHover { hovering = $0 }
                .tip(L.t("Send  ↵", "发送  ↵"))
                .accessibilityLabel(L.t("Send", "发送"))
            }
            if let failure = model.replyFlow.failure {
                Text(failure)
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(Theme.caption)
                    .lineLimit(2)
                    .padding(.leading, 2)
            }
        }
        // Under the session's name, inside the row's own background.
        .padding(.leading, 44)
        .padding(.trailing, 8)
        .padding(.bottom, 9)
        .animation(.easeOut(duration: 0.15), value: sending)
        .onAppear { focused.wrappedValue = true }
    }

    /// ↓/↑ go to the next session waiting for you, unless you're moving
    /// between lines of what you typed.
    private func move(backwards: Bool) -> KeyPress.Result {
        guard !model.replyDraft.contains("\n") else { return .ignored }
        model.moveReply(from: session, backwards: backwards)
        return .handled
    }
}

/// Above the closed sessions a search found.
/// Above the sessions found in what was said in them (F44).
struct SaidHeader: View {
    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "text.magnifyingglass")
                .font(.system(size: 10, weight: .semibold))
                .foregroundStyle(.tertiary)
            Text(L.t("In what was said", "在对话内容里找到"))
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(.secondary)
            Text(L.t("on this Mac", "只在本机"))
                .font(.system(size: Theme.FontSize.caption))
                .foregroundStyle(.tertiary)
        }
        .padding(.horizontal, 10)
        .padding(.top, 12)
        .padding(.bottom, 4)
    }
}

struct ClosedHeader: View {
    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "archivebox")
                .font(.system(size: 10, weight: .semibold))
                .foregroundStyle(.tertiary)
            Text(L.t("Closed", "已关闭"))
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(.secondary)
            Text(L.t("last 30 days", "最近 30 天"))
                .font(.system(size: Theme.FontSize.caption))
                .foregroundStyle(.tertiary)
        }
        .padding(.horizontal, 10)
        .padding(.top, 12)
        .padding(.bottom, 4)
    }
}

/// Nothing found: a quiet way to ask Moss instead.
struct AskMossCard: View {
    let query: String
    let action: () -> Void
    @State private var hovering = false
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        Button(action: action) {
            HStack(spacing: 12) {
                MossAvatar(size: 32)
                VStack(alignment: .leading, spacing: 2) {
                    Text(L.t("No match for “\(query)”", "没找到「\(query)」"))
                        .font(.system(size: 13.5, weight: .semibold))
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Text(L.t("Ask Moss to find it", "让 Moss 帮你找找看"))
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                }
                Spacer(minLength: 8)
                HStack(spacing: 4) {
                    Text(L.t("Ask Moss", "问 Moss"))
                    Image(systemName: "arrow.right").font(.system(size: 10.5, weight: .bold))
                    KeyCap(text: "↵")
                }
                .font(.system(size: 12.5, weight: .semibold))
                .foregroundStyle(.white)
                .padding(.leading, 12)
                .padding(.trailing, 6)
                .frame(height: 28)
                .background(Capsule().fill(Theme.brand.opacity(hovering ? 1 : 0.92)))
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 12)
            .background(RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(Theme.brand.opacity(scheme == .dark ? (hovering ? 0.2 : 0.14) : (hovering ? 0.12 : 0.08))))
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(Theme.brand.opacity(hovering ? 0.45 : 0.25)))
            .contentShape(Rectangle())
        }
        .buttonStyle(PressStyle())
        .focusable(false)
        .delayedHover { hovering = $0 }
        .padding(.horizontal, 4)
        .padding(.top, 8)
        .accessibilityLabel(L.t("Ask Moss to find “\(query)”", "让 Moss 帮你找「\(query)」"))
    }
}

/// Results, but maybe not the one: a quiet line above them that asks Moss.
/// Not a row the arrow keys walk to.
struct AskMossLine: View {
    let query: String
    let action: () -> Void
    @State private var hovering = false
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Image(systemName: "sparkle.magnifyingglass")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(Theme.brand.opacity(0.85))
                Text(L.t("Not what you need?", "不是你要找的？"))
                    .foregroundStyle(.secondary)
                    .fixedSize()
                Text(L.t("Ask Moss to find “\(query)” →", "让 Moss 帮你找「\(query)」→"))
                    .foregroundStyle(Theme.brand)
                    .fontWeight(hovering ? .semibold : .medium)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer(minLength: 0)
            }
            .font(.system(size: 12))
            .padding(.horizontal, 10)
            .frame(height: 30)
            .background(RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous).fill(hovering ? Theme.brand.opacity(scheme == .dark ? 0.12 : 0.07) : .clear))
            .contentShape(Rectangle())
        }
        .buttonStyle(PressStyle())
        .focusable(false)
        .delayedHover { hovering = $0 }
        .padding(.top, 4)
        .padding(.bottom, 2)
    }
}
