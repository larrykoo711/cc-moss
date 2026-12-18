import AppKit
import MossKit
import Observation

/// Last-known snapshots for Settings › Moss and Settings › Slack so switching
/// sidebar tabs paints the settled state on Frame 0 (SWR) with zero `.checking`
/// or disconnected-banner flicker while background refreshes run.
struct SettingsTabCache {
    var daemonCheck: DaemonCheck?
    var mossCheck: MossCheck?
    var mossMode: MossMode?
    var slackStatus: SlackStatus?
    var slackCheck: SlackCheck?
    var slackConfig: SlackConfigSnapshot?
    var slackDirectory: SlackDirectory?
    var hostReadiness: HostReadiness?
    var preventSleep: Bool?
    var autoRestoreOnBoot: Bool?
    var mossSearchOn: Bool?
    var mossCheckupOn: Bool?
    var mossBriefOn: Bool?
    var debugStatus: DebugStatus?
}

/// What the panel shows, refreshed from `cc-moss ls --json`.
@MainActor @Observable
final class AppModel {
    @ObservationIgnored var settingsCache = SettingsTabCache()
    enum Phase: Equatable {
        case loading
        case ready
        /// No cc-moss binary in any of the usual places.
        case notFound
        /// cc-moss ran but something went wrong; the message is its own words.
        case failed(String)
        /// cc-moss is newer than this app.
        case needsUpgrade
    }

    var phase: Phase = .loading
    var sessions: [Session] = [] { didSet { syncIcon() } }
    /// Moss, kept apart from `sessions`: pinned on top of the list, never
    /// counted, restored or dismissed.
    var moss: Session? { didSet { if moss != oldValue { syncIcon() } } }
    /// Archived sessions (T2.5), kept apart from `sessions` like Moss: never
    /// counted, offered for restore or shown in the folders.
    var archived: [Session] = []
    /// The "Archived" group is open.
    var archivedExpanded = false {
        didSet { if archivedExpanded != oldValue { requestPanelResize() } }
    }
    /// The line after a provider switch (T2.6), fed by the event stream.
    var providerBanner = ProviderBanner()
    var providerPlanID: String? {
        didSet { if providerPlanID != oldValue { requestPanelResize() } }
    }
    var recoveryOperations = RecoveryOperations()
    var providerConfirmations: ProviderConfirmations
    @ObservationIgnored let providerDefaults: UserDefaults?
    /// "Restart All" is running.
    var restartingAll = false

    /// The session with this id, Moss included (alerts name and open it).
    func session(_ id: String) -> Session? {
        sessions.first { $0.id == id } ?? moss.flatMap { $0.id == id ? $0 : nil }
    }

    /// Active sessions plus search-loaded closed sessions, so clicking "Bring Back"
    /// on a closed session found in search resolves its current snapshot instead
    /// of silently doing nothing.
    func restorableSession(_ id: String) -> Session? {
        session(id)
            ?? closedPool?.first { $0.id == id }
            ?? searchPool?.first { $0.id == id && !$0.isArchived }
    }
    /// The menu bar icon, following the sessions.
    @ObservationIgnored let icon = MenuBarIcon()
    var query = "" {
        didSet {
            guard query != oldValue else { return }
            selectFirst()
            // A search starts: read the closed sessions once, for its last section.
            if !searching {
                closedPool = nil
                searchPool = nil
                closedRead += 1 // a read still on its way is for a search that ended
            } else if closedPool == nil {
                loadClosed()
            }
            lookInWhatWasSaid()
            requestPanelResize()
        }
    }
    /// What `cc-moss find` found for the query (F44); nil until it answers.
    var saidResult: SaidResult? {
        didSet { if searching { requestPanelResize() } }
    }
    /// Bumped per query: an answer for an older one is dropped.
    @ObservationIgnored var saidRead = 0
    /// Every session `ls --all` knows (archived too), read when a search
    /// starts: where the sessions found in what was said come from.
    var searchPool: [Session]?
    /// A query is typed: the Sessions page is one ranked list.
    var searching: Bool { !query.trimmingCharacters(in: .whitespaces).isEmpty }
    /// Sessions closed in the last 30 days, read when a search starts.
    var closedPool: [Session]? {
        didSet { if searching { requestPanelResize() } }
    }
    /// Which read of the closed sessions counts: a late answer to an older one is dropped.
    @ObservationIgnored var closedRead = 0
    @ObservationIgnored let searchIndexes = SearchIndexes()
    /// Set from the summary strip: show only sessions in this state.
    var stateFilter: SessionState? {
        didSet {
            if stateFilter != oldValue {
                selectFirst()
                requestPanelResize()
            }
        }
    }
    var selectedID: String?
    var refreshing = false

    @ObservationIgnored private(set) var client: MossClient?
    /// True once background polling, watchers, and AskTaker have been started.
    /// Remains `false` during first-run onboarding lock so zero background loops run early.
    @ObservationIgnored private(set) var runtimeStarted = false
    /// The cc-moss binary in use, for the settings window.
    var cliPath: String?
    @ObservationIgnored private var watcher: DirectoryWatcher?
    @ObservationIgnored private var watchedDir: String?
    /// The cc-moss state directory learned from the latest snapshot.
    var stateDir: String? { watchedDir }
    /// Resolved state directory, falling back to the standard Rust daemon default
    /// (`$CC_MOSS_STATE_DIR` > `$XDG_STATE_HOME/cc-moss` > `~/.local/state/cc-moss`)
    /// before the first snapshot completes.
    var effectiveStateDir: String { watchedDir ?? NetworkStatusStore.defaultStateDir() }
    /// Live network hibernation status published by the daemon (`<stateDir>/daemon/network-status.json`).
    var networkStatus: NetworkStatus = .online {
        didSet { syncInteractionFreezeState() }
    }
    /// Active freeze reason while offline-hibernating, recovering, or in the 5s post-recovery settle window.
    var interactionFreezeReason: NetworkFreezeReason? = nil {
        didSet { if interactionFreezeReason != oldValue { requestPanelResize() } }
    }
    /// True while mutating / network-dependent UI controls must remain frozen.
    var interactionFrozen: Bool { interactionFreezeReason != nil }
    /// Bilingual freeze hint for tooltips and disabled control feedback (`nil` when interactive).
    var networkFreezeHint: String? { interactionFreezeReason?.hint() }
    @ObservationIgnored private var freezeCooldownTimer: Timer?
    /// Notifies `StatusItemController` when network hibernation / freeze state changes.
    @ObservationIgnored var onNetworkStatusChange: ((NetworkStatus, NetworkFreezeReason?) -> Void)?
    /// Stands in for the watcher while FSEvents doesn't answer.
    @ObservationIgnored private var poller: StatePoller?
    @ObservationIgnored private var timer: Timer?
    @ObservationIgnored private var lastLoad = Date.distantPast
    @ObservationIgnored private var paced: Task<Void, Never>?
    @ObservationIgnored var lastMossLoad = Date.distantPast
    @ObservationIgnored private var mossPaced: Task<Void, Never>?
    @ObservationIgnored private lazy var flight = SingleFlight { [weak self] in await self?.load() }

    /// Which terminal sessions open in.
    @ObservationIgnored let terminals: TerminalPrefs
    /// Set when a session could not be opened; the panel shows what to do.
    var openProblem: OpenProblem? {
        didSet { if openProblem != oldValue { requestPanelResize() } }
    }

    /// Bringing sessions back: what is in flight and what failed (T1.3).
    var cliCapabilities = CLICapabilities()
    var restoreFlow = RestoreFlow()
    var restoreSourceFlow = RestoreSourceFlow()
    @ObservationIgnored var restoreSourcePicker: NSOpenPanel?
    /// "Brought back N" on the banner, for a moment after bring-all-back.
    var restoreSummary: RestoreSummary? {
        didSet { requestPanelResize() }
    }
    /// The "stopped earlier" group is open.
    var olderExpanded = false {
        didSet { if olderExpanded != oldValue { requestPanelResize() } }
    }
    /// A short line in the action bar after something finished.
    var notice: String? {
        didSet { if notice != oldValue { requestPanelResize() } }
    }

    /// The form floating over the panel: new session or a note (T2.5).
    var form: PanelForm? {
        didSet {
            if form != oldValue {
                sendFlow = .idle
                requestPanelResize()
            }
        }
    }
    /// A message to a session on its way (idle, sending, failed).
    var sendFlow = SendFlow()
    /// The reply line's own send: a form opening or closing must never
    /// unlock a reply still on its way (that sent it twice).
    var replyFlow = SendFlow()
    /// After a send, a note or a rename the session moves in the list: keep
    /// it selected and in view as the refreshed order arrives.
    @ObservationIgnored var reveal: (id: String, until: Date)?
    /// Bumped to scroll the selected row into view.
    var revealTick = 0
    /// The session whose row has its reply line open (one at a time).
    var replyOpenID: String? {
        didSet { if replyOpenID != oldValue { requestPanelResize() } }
    }
    /// What's in that line.
    var replyDraft = ""
    /// A quiet note under one row for a moment (why it can't be typed into);
    /// `adopt`: it ends with "Move into tmux →".
    var rowNote: (id: String, text: String, adopt: Bool)? {
        didSet { requestPanelResize() }
    }
    /// The row asking "Move into tmux?", and the name cc-moss said it'll get.
    var adoptAsk: AdoptAsk? {
        didSet { if adoptAsk != oldValue { requestPanelResize() } }
    }
    /// Sessions being moved into tmux right now.
    var adopting: Set<String> = []
    /// Why a move into tmux didn't happen, by session id, shown on its row.
    var adoptProblems: [String: String] = [:]

    /// The Sessions page, flat: headings and rows, each row once, its pin
    /// taken from the section it's in.
    var listItems: [SessionListItem] {
        if searching {
            return SessionList.searchItems(query: query, live: searchHits, archived: archivedHits, closed: closedHits,
                                           said: saidHits)
        }
        return SessionList.items(pinned: pinnedShown, needsYou: needsYouShown, projects: projects, older: olderShown,
                                 olderExpanded: olderExpanded, archived: archivedShown, archivedExpanded: archivedExpanded,
                                 folderCollapse: folderCollapse, filterScope: stateFilter?.rawValue)
    }
    /// You typed in the line: a suggestion arriving later leaves it alone.
    /// Claude Code's suggestion in that line: quiet until you touch it.
    var replyField = SuggestionField()
    /// A newer cc-moss, when the last check found one (the gear's dot).
    var update: UpdateInfo? {
        didSet { if update != oldValue { requestPanelResize() } }
    }
    @ObservationIgnored var updateCheckedAt: Date?

    /// Look for a newer cc-moss when the panel opens, about 30 seconds after
    /// launch and on a 6-hour timer, at most every 6 hours whatever asks (it
    /// goes online, as Settings › About does). Quiet when it can't. Never
    /// with `[update] check = false`: then nothing about updates shows.
    func checkForUpdate() {
        guard let client, updateCheckedAt.map({ Date().timeIntervalSince($0) > 6 * 3600 }) ?? true else { return }
        updateCheckedAt = Date()
        Task {
            // An older cc-moss doesn't know the key: checks stay on, as before.
            if let value = try? await client.config("update.check") { updateChecksOn = value != "false" }
            guard updateChecksOn else {
                update = nil
                return
            }
            guard let info = try? await client.updateInfo() else { return }
            update = info.available ? info : nil
            if info.available { onUpdateFound?(info) }
        }
    }

    /// The automatic checks besides the panel's: one a little after launch,
    /// then every 6 hours, so Mo can tell you even if the panel stays shut.
    func startUpdateChecks() {
        DispatchQueue.main.asyncAfter(deadline: .now() + 30) { [weak self] in self?.checkForUpdate() }
        updateTimer?.invalidate()
        updateTimer = Timer.scheduledTimer(withTimeInterval: 6 * 3600 + 60, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.checkForUpdate() }
        }
    }

    // MARK: Update tips (F38)

    /// `[update] check` as the CLI reads it; on until it says otherwise.
    var updateChecksOn = true
    /// A newer version was found by an automatic check (Mo's bubble).
    @ObservationIgnored var onUpdateFound: ((UpdateInfo) -> Void)?
    @ObservationIgnored private var updateTimer: Timer?
    /// What was seen, closed and told, on this Mac.
    @ObservationIgnored var tipsMemory = UpdateTipsMemory()
    /// The words for this version, bundled with the app.
    @ObservationIgnored var changelog = Changelog.load(Changelog.location())
    /// This open's "what's new" card, until it's closed or the panel is.
    var whatsNew: ChangelogEntry? {
        didSet { if whatsNew != oldValue { requestPanelResize() } }
    }
    /// The version whose bar you closed (mirrors `tipsMemory`, so the panel follows it).
    var barDismissed: String? {
        didSet { if barDismissed != oldValue { requestPanelResize() } }
    }

    /// What the top of the Sessions page shows about versions.
    var panelTip: PanelTip {
        UpdateTips.panelTip(whatsNew: whatsNew,
                            bar: UpdateTips.bar(app: version, info: update, checksOn: updateChecksOn,
                                                dismissed: barDismissed ?? tipsMemory.dismissed))
    }

    /// The panel opened: the card if this version is new to you (once).
    func showWhatsNewIfNew() {
        let r = UpdateTips.whatsNew(app: version, lastSeen: tipsMemory.lastSeen, changelog: changelog)
        if let remember = r.remember { tipsMemory.lastSeen = remember }
        if let entry = r.show { whatsNew = entry }
    }

    /// The bar's ×: hidden for this version; a later one shows again.
    func dismissUpdateBar(_ version: String) {
        tipsMemory.dismissed = version
        barDismissed = version
    }

    /// The gear menu's "Update to …": cc-moss update, in the chosen terminal.
    func runUpdate() {
        guard let cliPath else { return }
        let command = LaunchPlan.cliCommand(cli: cliPath, ["update"])
        let terminal = terminals.current
        Task {
            if let failure = await Opener.run(command: command, in: terminal) {
                copy(failure.command)
                say(L.t("Couldn't open \(failure.terminalName). The command is on your clipboard.",
                        "没能打开\(failure.terminalName)。命令已经复制好了。"))
            }
        }
    }

    @ObservationIgnored private var openingWebConsole = false

    /// Whether the embedded Web Console is currently available (requires moss-kube Host mode + running daemon + web.enabled).
    var webConsoleAvailability: WebConsoleAvailability {
        WebConsoleAvailability.evaluate(status: mossDesk.status, cliAvailable: client != nil)
    }

    /// Open Moss's local Web Console in the default browser via `cc-moss moss web --print-url`.
    func openWebConsole(onOpened: (@MainActor () -> Void)? = nil) {
        let availability = webConsoleAvailability
        guard availability.enabled else {
            if let reason = availability.reason { say(reason) }
            return
        }
        guard let client, !openingWebConsole else { return }
        openingWebConsole = true
        Task {
            defer { openingWebConsole = false }
            do {
                _ = try await client.openWebConsole { url in
                    await MainActor.run {
                        NSWorkspace.shared.open(url)
                    }
                }
                onOpened?()
            } catch {
                say(L.t("Couldn't open the console. Try again in a moment.",
                        "暂时没能打开控制台，稍后再试一次。"))
            }
        }
    }

    /// Current height of the open menubar panel, updated by `PanelController`
    /// from `PanelHeightSpec` and live non-elastic measurements.
    var panelHeight: CGFloat = Theme.panelHeight
    @ObservationIgnored var panelTier: PanelTier?
    /// Invoked whenever page content, banners, overlays, or measured heights
    /// change so `PanelController` coalesces and smoothly adapts panel height.
    @ObservationIgnored var onPanelResizeNeeded: (() -> Void)?

    /// Non-observable measurement caches (writing them never triggers SwiftUI re-renders).
    struct MeasuredPageMetrics: Equatable {
        var chromeHeight: CGFloat
        var bodyHeight: CGFloat
    }

    struct SessionsChromeFingerprint: Equatable {
        var phaseReady: Bool
        var hasSessions: Bool
        var accessLost: Bool
        var hasPanelTip: Bool
        var hasProviderBanner: Bool
        var hasRestoreBanner: Bool
    }

    struct HostMetricsFingerprint: Equatable {
        var hasKube: Bool
        var hasReply: Bool
        var replyBusy: Bool
        var hasNetworkBanner: Bool
        var hasBlockedBanner: Bool
        var hasNotice: Bool
        var signalCount: Int
    }

    struct QueueMetricsFingerprint: Equatable {
        var itemCount: Int
        var expandedItem: AskQueue.Item?
        var isEmpty: Bool
    }

    @ObservationIgnored private var measuredSessionsTopChrome: CGFloat?
    @ObservationIgnored private var measuredSessionsChromeFingerprint: SessionsChromeFingerprint?
    @ObservationIgnored private var measuredSessionsBottomChrome: CGFloat?
    @ObservationIgnored private var measuredHostMetrics: MeasuredPageMetrics?
    @ObservationIgnored private var measuredHostFingerprint: HostMetricsFingerprint?
    @ObservationIgnored private var measuredQueueMetrics: MeasuredPageMetrics?
    @ObservationIgnored private var measuredQueueFingerprint: QueueMetricsFingerprint?
    @ObservationIgnored private(set) var panelOverlayFloor: CGFloat = 0
    @ObservationIgnored private(set) var panelMenuOpen = false
    @ObservationIgnored private(set) var panelRowHovered = false

    /// Shrink-lock: while menus, popovers, forms, or row hover actions are active,
    /// growth is allowed immediately while shrinking waits until interaction settles.
    var isPanelShrinkLocked: Bool {
        panelMenuOpen
            || panelRowHovered
            || mossQuickOpen
            || mentionHover != nil
            || form != nil
            || closeGate.asking
            || endArchiveGate.asking
    }

    func requestPanelResize() {
        guard panelShown else { return }
        onPanelResizeNeeded?()
    }

    func reportSessionsTopChrome(_ height: CGFloat) {
        let quantized = ceil(max(0, height))
        let fp = currentSessionsChromeFingerprint()
        if measuredSessionsChromeFingerprint == fp,
           let previous = measuredSessionsTopChrome,
           abs(previous - quantized) <= 0.5 {
            return
        }
        measuredSessionsTopChrome = quantized
        measuredSessionsChromeFingerprint = fp
        if page == .sessions { requestPanelResize() }
    }

    func reportSessionsBottomChrome(_ height: CGFloat) {
        let quantized = ceil(max(0, height))
        if let previous = measuredSessionsBottomChrome, abs(previous - quantized) <= 0.5 { return }
        measuredSessionsBottomChrome = quantized
        if page == .sessions { requestPanelResize() }
    }

    func reportMossHostMetrics(chromeHeight: CGFloat, bodyHeight: CGFloat) {
        let next = MeasuredPageMetrics(chromeHeight: ceil(max(0, chromeHeight)), bodyHeight: ceil(max(0, bodyHeight)))
        let fp = currentHostMetricsFingerprint()
        if measuredHostFingerprint == fp,
           let previous = measuredHostMetrics,
           abs(previous.chromeHeight - next.chromeHeight) <= 0.5,
           abs(previous.bodyHeight - next.bodyHeight) <= 0.5 {
            return
        }
        measuredHostMetrics = next
        measuredHostFingerprint = fp
        if page == .moss && isMossHostMode { requestPanelResize() }
    }

    func reportQueueMetrics(chromeHeight: CGFloat, bodyHeight: CGFloat) {
        let next = MeasuredPageMetrics(chromeHeight: ceil(max(0, chromeHeight)), bodyHeight: ceil(max(0, bodyHeight)))
        let fp = currentQueueMetricsFingerprint()
        if measuredQueueFingerprint == fp,
           let previous = measuredQueueMetrics,
           abs(previous.chromeHeight - next.chromeHeight) <= 0.5,
           abs(previous.bodyHeight - next.bodyHeight) <= 0.5 {
            return
        }
        measuredQueueMetrics = next
        measuredQueueFingerprint = fp
        if page == .queue { requestPanelResize() }
    }

    func updatePanelOverlayState(floor: CGFloat, menuOpen: Bool) {
        let quantized = ceil(max(0, floor))
        let changed = abs(panelOverlayFloor - quantized) > 0.5 || panelMenuOpen != menuOpen
        panelOverlayFloor = quantized
        panelMenuOpen = menuOpen
        if changed { requestPanelResize() }
    }

    func updatePanelRowHovered(_ hovered: Bool) {
        guard panelRowHovered != hovered else { return }
        panelRowHovered = hovered
        if !hovered { requestPanelResize() }
    }

    private func currentSessionsChromeFingerprint() -> SessionsChromeFingerprint {
        SessionsChromeFingerprint(
            phaseReady: phase == .ready,
            hasSessions: !sessions.isEmpty,
            accessLost: AccessLostBanner.shows(),
            hasPanelTip: phase == .ready && panelTip != .none,
            hasProviderBanner: phase == .ready && providerState != .hidden,
            hasRestoreBanner: phase == .ready && !sessions.isEmpty && RestoreBanner.shows(self)
        )
    }

    private func currentHostMetricsFingerprint() -> HostMetricsFingerprint {
        guard let status = mossDesk.status else {
            return HostMetricsFingerprint(
                hasKube: false,
                hasReply: hostPendingReply != nil,
                replyBusy: hostReplyBusy,
                hasNetworkBanner: networkStatus.phase != .online,
                hasBlockedBanner: false,
                hasNotice: notice != nil,
                signalCount: 0
            )
        }
        let counts = MossHostCard.sessionCounts(from: sessions)
        let card = MossHostCard.make(
            status: status,
            liveSessions: counts.live,
            busySessions: counts.working + counts.waiting,
            waitingSessions: counts.waiting,
            networkStatus: networkStatus
        )
        let blocked = !status.shouldSuppressBlockedBanner(networkStatus: networkStatus) && status.blockedNotice() != nil
        return HostMetricsFingerprint(
            hasKube: card.rhythm != nil,
            hasReply: hostPendingReply != nil,
            replyBusy: hostReplyBusy,
            hasNetworkBanner: card.networkBanner != nil,
            hasBlockedBanner: blocked,
            hasNotice: notice != nil,
            signalCount: card.signals.count
        )
    }

    private func currentQueueMetricsFingerprint() -> QueueMetricsFingerprint {
        let items = queueItems
        let shown = askQueue.expanded ? askQueue.shown(in: items) : nil
        return QueueMetricsFingerprint(itemCount: items.count, expandedItem: shown, isEmpty: items.isEmpty)
    }

    private var effectiveOverlayFloor: Double {
        var floor = Double(panelOverlayFloor)
        if let form {
            switch form {
            case .newSession: floor = max(floor, 430)
            case .note, .message, .rename: floor = max(floor, 340)
            }
        }
        if closeGate.asking || endArchiveGate.asking { floor = max(floor, 300) }
        if isMossHostMode && page == .sessions && hostPendingReply != nil { floor = max(floor, 340) }
        if openProblem != nil { floor = max(floor, 320) }
        return floor
    }

    /// Resolves the content-driven panel height specification for the active page
    /// on the target screen.
    func resolvePanelHeight(visibleFrame: CGRect, anchorTopY: CGFloat? = nil) -> PanelHeightSpec.Result {
        switch page {
        case .sessions:
            let fp = currentSessionsChromeFingerprint()
            let topChrome: Double
            if measuredSessionsChromeFingerprint == fp, let measured = measuredSessionsTopChrome {
                topChrome = Double(measured)
            } else {
                var estimated = PanelHeightSpec.sessionsSearchChromeHeight
                if fp.accessLost { estimated += 78 }
                if fp.hasPanelTip { estimated += 58 }
                if fp.hasProviderBanner { estimated += 60 }
                if fp.phaseReady && fp.hasSessions {
                    estimated += PanelHeightSpec.sessionsFilterBarHeight
                    if fp.hasRestoreBanner { estimated += 62 }
                }
                topChrome = estimated
            }
            let bottomChrome = Double(measuredSessionsBottomChrome ?? CGFloat(PanelHeightSpec.sessionsActionBarHeight))
            let bodyHeight: Double
            switch phase {
            case .loading:
                bodyHeight = 160
            case .notFound, .failed, .needsUpgrade:
                bodyHeight = 240
            case .ready where sessions.isEmpty && archived.isEmpty:
                bodyHeight = 240
            case .ready where !searching && projects.isEmpty && needsYouShown.isEmpty
                && olderShown.isEmpty && pinnedShown.isEmpty && archivedShown.isEmpty:
                bodyHeight = 120
            case .ready:
                let expandedSources = Set(
                    (sessions + (closedPool ?? [])).compactMap { restoreSourceExpanded($0) ? $0.id : nil }
                )
                let expansions = PanelHeightSpec.SessionRowExpansion(
                    replyOpenID: replyOpenID,
                    adoptAskID: adoptAsk?.id,
                    providerPlanID: providerPlanID,
                    restoreSourceExpandedIDs: expandedSources,
                    rowNoteID: rowNote?.id
                )
                bodyHeight = PanelHeightSpec.sessionsBodyHeight(
                    items: listItems,
                    expansions: expansions,
                    hasQueueNudge: QueueNudge.shows(self)
                )
            }
            return PanelHeightSpec.resolve(
                page: .sessions,
                chromeHeight: topChrome + bottomChrome,
                bodyHeight: bodyHeight,
                overlayFloor: effectiveOverlayFloor,
                visibleFrame: visibleFrame,
                anchorTopY: anchorTopY
            )

        case .queue:
            let fp = currentQueueMetricsFingerprint()
            let chrome: Double
            let body: Double
            if measuredQueueFingerprint == fp, let measured = measuredQueueMetrics {
                chrome = Double(measured.chromeHeight)
                body = Double(measured.bodyHeight)
            } else {
                let estimated = PanelHeightSpec.estimatedQueueMetrics(
                    itemCount: fp.itemCount,
                    expanded: fp.expandedItem != nil
                )
                chrome = estimated.chrome
                body = estimated.body
            }
            return PanelHeightSpec.resolve(
                page: .queue,
                chromeHeight: chrome,
                bodyHeight: body,
                overlayFloor: effectiveOverlayFloor,
                visibleFrame: visibleFrame,
                anchorTopY: anchorTopY
            )

        case .moss where isMossHostMode:
            let fp = currentHostMetricsFingerprint()
            let chrome: Double
            let body: Double
            if measuredHostFingerprint == fp, let measured = measuredHostMetrics {
                chrome = Double(measured.chromeHeight)
                body = Double(measured.bodyHeight)
            } else {
                let estimated = PanelHeightSpec.estimatedMossHostMetrics(
                    hasKube: fp.hasKube,
                    signalCount: fp.signalCount,
                    hasReplyCard: fp.hasReply,
                    replyBusy: fp.replyBusy,
                    hasNetworkBanner: fp.hasNetworkBanner,
                    hasBlockedBanner: fp.hasBlockedBanner,
                    hasNotice: fp.hasNotice
                )
                chrome = estimated.chrome
                body = estimated.body
            }
            return PanelHeightSpec.resolve(
                page: .mossHost,
                chromeHeight: chrome,
                bodyHeight: body,
                overlayFloor: effectiveOverlayFloor,
                visibleFrame: visibleFrame,
                anchorTopY: anchorTopY
            )

        case .moss:
            let hasBlocked: Bool = {
                guard let status = mossDesk.status else { return false }
                return !status.shouldSuppressBlockedBanner(networkStatus: networkStatus) && status.blockedNotice() != nil
            }()
            let desired = PanelHeightSpec.mossStewardDesiredHeight(
                messageCount: mossDesk.messages.count,
                hasNetworkBanner: interactionFreezeReason != nil,
                hasBlockedBanner: hasBlocked,
                hasWaitingCard: queueCount > 0 || waitingReceipt.receipt() != nil
            )
            return PanelHeightSpec.resolve(
                page: .mossSteward,
                chromeHeight: 0,
                bodyHeight: desired,
                overlayFloor: effectiveOverlayFloor,
                visibleFrame: visibleFrame,
                anchorTopY: anchorTopY
            )
        }
    }

    /// Backwards-compatible wrapper that computes panel height for a screen of `visible` points.
    func sizePanel(visible: CGFloat) -> CGFloat {
        let frame = CGRect(x: 0, y: 0, width: Theme.panelWidth, height: visible)
        let result = resolvePanelHeight(visibleFrame: frame, anchorTopY: visible - PanelPlacement.margin)
        panelHeight = CGFloat(ceil(result.targetHeight))
        return panelHeight
    }

    /// Sessions pinned to the top of the list (this Mac only).
    var pins = Pins.load()
    /// Off for screenshots: their pins are never saved.
    @ObservationIgnored var pinsPersist = true
    /// Working-directory folder expand/collapse overrides (this Mac only).
    var folderCollapse = FolderCollapse.load()
    /// Off for screenshots: their folder collapse toggles are never saved.
    @ObservationIgnored var folderCollapsePersist = true
    /// Latest Moss reply to a panel hand-off in Host mode (e.g. archive purge confirmation).
    var hostPendingReply: MossMessage? {
        didSet { if hostPendingReply?.id != oldValue?.id { requestPanelResize() } }
    }
    /// True while a Host-mode panel hand-off is waiting on Moss to reply.
    var hostReplyBusy = false {
        didSet { if hostReplyBusy != oldValue { requestPanelResize() } }
    }
    /// The session card in Moss's reply whose name field is open
    /// ("<message id>/<session id>").
    var mossCardRenaming: String?
    /// The session mention in Moss's words whose card is showing.
    var mentionHover: MentionHover? {
        didSet { if mentionHover != oldValue { requestPanelResize() } }
    }
    /// The mention under the pointer right now: lit at once, before its card.
    var mentionMachine = MentionHoverMachine()
    /// Where each hovered mention is, for its card.
    @ObservationIgnored var mentionAnchors: [String: CGRect] = [:]
    @ObservationIgnored var mentionShow: Task<Void, Never>?
    @ObservationIgnored var mentionHide: Task<Void, Never>?
    /// Screenshots only: the suggestion every session "has".
    @ObservationIgnored var demoSuggestion: String?
    /// Claude Code's guess at what you'd say to Moss next, tied to the reply
    /// it answers (a late answer after you sent something is dropped).
    var mossGuess = MossGuess()
    /// The guess to offer now: for Moss's newest reply, while it isn't thinking.
    var mossSuggestion: String? {
        mossGuess.shown(newestReply: mossDesk.chat.last { $0.from == .moss }?.id ?? "none", waiting: mossDesk.waiting != nil)
    }
    /// The badge for that guess was closed: hidden until Moss's next reply (its id).
    var mossGuessHiddenFor: String?
    /// What cc-moss suggest said per session and turn (memory only).
    @ObservationIgnored var suggestionCache = SuggestionCache()
    /// Screenshots only: the conversation as if scrolled up while this many
    /// of Moss's messages came in.
    @ObservationIgnored var demoNewBelow: Int?
    /// Screenshots only: Moss's suggestion, never asked of cc-moss.
    @ObservationIgnored var demoMossSuggestion: String?
    /// The new-session form's fields; kept here so they survive the panel
    /// closing while the folder chooser is open.
    var newDraft = NewDraft()
    /// Settings › General: default assistant for new sessions (`sessions.default_agent`).
    var defaultAgent: AgentKind = .claude
    /// Settings › General: default reasoning effort for new sessions (`sessions.default_effort`).
    var defaultEffort: SessionEffort = .medium
    /// "Stop reminding" waits for a second, deliberate click.
    var closeGate = Confirmation<[Session]>()
    /// Actions that didn't work, newest shown at the bottom of the panel (F25).
    var failures = FailureNotices()
    /// The Moss page's "Handled N just now" line, after the waiting card empties.
    var waitingReceipt = WaitingReceipt()
    /// Screenshots only: the receipt set up for them survives the card appearing.
    @ObservationIgnored var demoKeepsReceipt = false
    /// Screenshots only: waiting rows (by session id) shown opened.
    @ObservationIgnored var demoWaitingOpen: Set<String> = []
    /// "End and archive" waits for a second, deliberate click too.
    var endArchiveGate = Confirmation<Session>()

    /// Questions sessions are waiting on (T1.4), from `cc-moss ask list`,
    /// and the cards that answer them.
    var asks: [Ask] = []
    var askDesk = AskDesk()
    /// Failed `ask list` reads in a row (one alone changes nothing).
    @ObservationIgnored var askFeed = AskFeed()
    /// Everything waiting on you, worked through on the panel's "To Do" page.
    var askQueue = AskQueue()
    /// The panel page the side rail has picked.
    var page: PanelPage = .sessions {
        didSet {
            // Back on the Moss page later, it opens on its actions again.
            if page != .moss {
                mossTyping = false
                mossQuickOpen = false
                if oldValue == .moss { resetMentionHover() }
            } else if oldValue != .moss {
                if panelShown && !isMossHostMode {
                    fetchMossSuggestion()
                }
                // Opened again: the latest page (10), every reply folded, read now.
                mossLimit = MossPaging.page
                mossExpanded = []
                if panelShown {
                    Task { await syncMoss() }
                }
            }
            if page == .moss && panelShown && !isMossHostMode { mossDesk.markRead() }
            if panelShown, page != oldValue {
                requestPanelResize()
            }
        }
    }
    /// The panel is on screen (the Moss page counts as read only then).
    var panelShown = false {
        didSet {
            if panelShown && page == .moss && !isMossHostMode { mossDesk.markRead() }
            if !panelShown {
                resetMentionHover()
                if oldValue {
                    // Next open starts fresh on the latest 10 messages, all folded.
                    mossLimit = MossPaging.page
                    mossExpanded = []
                }
                if !mossDesk.hasPendingPanelReplies {
                    mossPaced?.cancel()
                    mossPaced = nil
                }
            }
            // The daemon's "first panel open of the day" checkup reads this.
            if panelShown && !oldValue {
                panelOpeningMossSync = true
                PanelOpenedMark.touchIfShown(true, stateDir: watchedDir)
                reloadNetworkStatus()
            }
            // The "what's new" card: on the first open after an upgrade, for that open only.
            if panelShown && !oldValue { showWhatsNewIfNew() }
            if !panelShown { whatsNew = nil }
        }
    }
    /// Talking to Moss (T2.3): its status and the conversation.
    let mossDesk = MossDesk { _ in throw MossClient.Failure.command(L.t("cc-moss isn't installed yet.", "还没装 cc-moss。")) }
    /// The Moss page shows the text field instead of its action buttons.
    var mossTyping = false
    /// Bumped to return focus to the Moss input field after closing the command palette.
    var mossInputFocusTick = 0
    /// What's typed in the Moss page's field, not sent yet.
    var mossDraft = ""
    /// The quick bar's "⋯" list is open.
    var mossQuickOpen = false {
        didSet { if mossQuickOpen != oldValue { requestPanelResize() } }
    }
    /// What the quick bar couldn't fit, for "⋯".
    var quickOverflow: [MossQuickItem] = []
    /// How many messages the Moss page reads (10, up to 100 with "Load earlier").
    var mossLimit = MossPaging.page
    /// Moss's replies you unfolded, while the page is open.
    var mossExpanded: Set<String> = []
    /// Moss reads, one at a time; a request waits for a read that starts after it.
    @ObservationIgnored lazy var mossFlight = JoinedFlight { [weak self] in await self?.readMoss() }
    /// `moss/chat.jsonl` changed while off-screen; hydrated lazily when the panel opens or switches to Moss.
    @ObservationIgnored var mossChatDirty = false
    /// Monotonic version bumped every time `mossChatDirty` is set true, preventing
    /// an in-flight `readMoss()` from clearing a concurrent write.
    @ObservationIgnored var mossChatDirtyVersion: UInt64 = 0

    func markMossChatDirty() {
        mossChatDirty = true
        mossChatDirtyVersion &+= 1
    }
    /// Set on `panelShown: false -> true` so the opening refresh syncs a dirty Moss chat once for the rail dot.
    @ObservationIgnored var panelOpeningMossSync = false
    /// Explicit status refresh demand (Settings, Welcome, Host setup): refreshes `moss status` without forcing `moss chat` in Host mode.
    @ObservationIgnored var mossForceStatus = false
    /// Explicit chat+status demand ("Load earlier", panel send, off-screen Render): bypasses background gating.
    @ObservationIgnored var mossForceChat = false
    /// Last error returned by `mossStatus()` on the single-flight `readMoss()` channel (for `MossCard`).
    var lastMossStatusError: String?
    /// True while `EventFeed` has an active `cc-moss events --follow --json` stream running.
    var eventStreamActive = false
    /// Screenshots only: the conversation opens scrolled to its top.
    @ObservationIgnored var mossStartAtTop = false
    /// How many messages the last read returned (before digests are hidden).
    var mossLoaded = 0
    /// What was sent from the quick bar and when, for its order (this Mac only).
    var quickUses: [MossQuickUse] = MossQuickLog.load()
    /// Off for screenshots: their made-up uses are never saved.
    @ObservationIgnored var quickPersist = true
    /// The Moss page was opened at least once (F3: the rail stops pointing at it).
    var mossGuideSeen = MossGuide.seen()
    /// Bumped after every send: the quick bar re-ranks then (never while you hover).
    var quickSends = 0
    /// Moss answered something sent from the panel (for the alerts).
    @ObservationIgnored var onMossReplies: (([MossMessage]) -> Void)?
    /// Settings › Notifications › "Answer questions here" (`ask.enabled`).
    var askEnabled = true
    /// What changed in the question list, for the alerts.
    @ObservationIgnored var onAsks: ((AskDesk.Change) -> Void)?
    /// "The app is here": sessions wait a while for an answer from it.
    @ObservationIgnored var taker: AskTaker?

    /// `client` replaces the cc-moss lookup: demo screenshots pass a canned one.
    /// When `deferStartup` is true (first-run onboarding), locates the CLI for
    /// on-demand wizard commands without launching background polling or watchers.
    init(
        client: MossClient? = nil,
        terminals: TerminalPrefs? = nil,
        providerDefaults: UserDefaults? = .standard,
        deferStartup: Bool = false
    ) {
        self.providerDefaults = providerDefaults
        self.providerConfirmations = providerDefaults.map(ProviderConfirmations.load) ?? ProviderConfirmations()
        self.terminals = terminals ?? TerminalPrefs()
        mossDesk.say = { [weak self] text in
            guard let client = self?.client else { throw MossClient.Failure.command(L.t("cc-moss isn't installed yet.", "还没装 cc-moss。")) }
            return try await client.mossSay(text)
        }
        if let client {
            self.client = client
            runtimeStarted = true
            refresh()
            Task { await loadDefaultAgent() }
        } else if deferStartup {
            prepareClientOnly()
        } else {
            start()
        }
    }

    var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "dev"
    }

    /// Projects after the search, in display order. Sessions that stopped
    /// long ago are left out: they fold into `olderShown`.
    var projects: [Project] {
        Filter.apply(query, state: stateFilter, to: Grouping.projects(RestoreGroups.listed(unpinned)))
    }

    /// Sessions you pinned, in pin order, after the search and the state filter.
    var pinnedShown: [Session] {
        pins.split(sessions).pinned.filter { Filter.keeps($0, label: $0.title, query: query, state: stateFilter) }
    }

    /// Unpinned running sessions asking for attention, lifted into the triage section above projects.
    var needsYouShown: [Session] {
        guard !searching else { return [] }
        guard stateFilter == nil || stateFilter == .needsYou else { return [] }
        return SessionList.sortNeedsYou(RestoreGroups.listed(unpinned).filter { $0.state == .needsYou && !$0.isMoss })
    }

    /// Everything not pinned: the triage section, the folder groups, and the older group.
    var unpinned: [Session] { pins.split(sessions).rest }

    /// Pin a session to the top of the list, or unpin it.
    func togglePin(_ s: Session) {
        pins.toggle(s.id)
        if pinsPersist { pins.save() }
    }

    /// Manually expand or collapse a working-directory group and persist the choice.
    func toggleFolder(_ path: String, currentlyExpanded: Bool) {
        folderCollapse.toggle(path: path, currentlyExpanded: currentlyExpanded, filterScope: stateFilter?.rawValue)
        if folderCollapsePersist { folderCollapse.save() }
        requestPanelResize()
    }

    /// Ensure the folder containing `session` is expanded before jumping to it (e.g. from a notification).
    func expandFolderIfNeeded(for session: Session) {
        guard let project = projects.first(where: { $0.sessions.contains(where: { $0.id == session.id }) }) else { return }
        let summary = FolderSummary.make(project.sessions)
        let scope = stateFilter?.rawValue
        if !folderCollapse.isExpanded(path: project.path, summary: summary, filterScope: scope) {
            folderCollapse.setExpanded(true, for: project.path, filterScope: scope)
            if folderCollapsePersist { folderCollapse.save() }
            requestPanelResize()
        }
    }

    /// Sessions in the exact order the arrow keys walk them: follows `listItems`
    /// row order (Pinned → Needs you → Projects → Older → Archived). Never Moss.
    var visible: [Session] {
        if searching { return (searchHits + archivedHits + saidHits).map(\.session) }
        return listItems.compactMap { item in
            if case let .row(s, _) = item { return s }
            return nil
        }
    }

    /// Ranked results for the query, the state filter applied.
    var searchHits: [SearchHit] {
        let folders = Dictionary(Grouping.projects(sessions).flatMap { p in p.sessions.map { ($0.id, p.label) } },
                                 uniquingKeysWith: { a, _ in a })
        return searchIndexes.live(sessions, folders: folders).search(query)
            .filter { stateFilter == nil || $0.session.state == stateFilter }
    }

    /// Closed sessions that match (only without a state filter).
    var closedHits: [SearchHit] {
        guard stateFilter == nil, let closedPool else { return [] }
        return searchIndexes.closed(closedPool).search(query)
    }

    /// Sessions found in what was said, and not listed above already.
    var saidHits: [SearchHit] {
        guard stateFilter == nil, searching, let saidResult else { return [] }
        let shown = Set((searchHits + archivedHits + closedHits).map(\.session.id))
        return SaidSearch.hits(saidResult, pool: sessions + archived + (searchPool ?? []), shown: shown)
    }

    /// Ask cc-moss what was said, a moment after typing stops (F44): on this
    /// Mac only, from the index the daemon keeps.
    func lookInWhatWasSaid() {
        saidRead += 1
        let read = saidRead
        saidResult = nil
        let q = query.trimmingCharacters(in: .whitespaces)
        guard SaidSearch.asks(q), let client else { return }
        Task {
            try? await Task.sleep(for: .milliseconds(250))
            guard read == saidRead else { return }
            let found = await client.find(q)
            guard read == saidRead else { return }
            saidResult = found
        }
    }

    func loadClosed() {
        guard let client else { return }
        closedPool = []
        closedRead += 1
        let read = closedRead
        Task {
            guard let snap = try? await client.snapshotAll(), read == closedRead else { return }
            let since = Date().addingTimeInterval(-30 * 86_400)
            closedPool = snap.sessions.filter { $0.state == .closed && !$0.isMoss && !$0.isArchived && $0.lastActiveAt > since }
            searchPool = snap.sessions.filter { !$0.isMoss }
        }
    }

    /// Nothing found: ask Moss to look, on its page (or in Terminal/Slack in Host mode).
    func askMossToFind(_ q: String) {
        query = ""
        handOffToMoss(L.t("Find me a session: \(q)", "帮我找一个会话：\(q)"))
    }

    var selected: Session? {
        visible.first { $0.id == selectedID } ?? visible.first
    }

    /// Locates the bundled/installed CLI and builds `MossClient` without starting
    /// background timers, FSEvents watchers, AskTaker heartbeats, or snapshots.
    func prepareClientOnly() {
        // `cliPath` is the "cc-moss path" setting; empty means look in the
        // usual places.
        let override = UserDefaults.standard.string(forKey: "cliPath")
        guard let path = Locator(bundleURL: Bundle.main.bundleURL, override: override).locate() else {
            cliPath = nil
            client = nil
            phase = .notFound
            return
        }
        cliPath = path
        // cc-moss answers in the app's language.
        var env = ProcessInfo.processInfo.environment
        env["CC_MOSS_LANG"] = L.lang == .zh ? "zh" : "en"
        client = MossClient(executable: path, runner: ProcessRunner(environment: env))
    }

    func start() {
        prepareClientOnly()
        guard client != nil else { return }
        runtimeStarted = true
        startTaking()
        if timer == nil {
            // Hooks wake us through the watcher; this sweep finds sessions
            // whose process died without telling anyone.
            timer = Timer.scheduledTimer(withTimeInterval: 60, repeats: true) { [weak self] _ in
                Task { @MainActor in self?.refresh() }
            }
        }
        refresh()
        reloadNetworkStatus()
        Task {
            await loadDefaultAgent()
            await loadDefaultEffort()
        }
    }

    /// Reads `sessions.default_agent` from the CLI; falls back cleanly to `.claude`.
    func loadDefaultAgent() async {
        guard let client else { return }
        defaultAgent = await client.defaultAgent()
    }

    /// Writes `sessions.default_agent` through the CLI and updates the cached default.
    func saveDefaultAgent(_ agent: AgentKind) async throws {
        guard let client else {
            throw MossClient.Failure.command(L.t("cc-moss not found", "没找到 cc-moss"))
        }
        try await client.setDefaultAgent(agent)
        defaultAgent = agent
    }

    /// Reads `sessions.default_effort` from the CLI; falls back cleanly to `.medium`.
    func loadDefaultEffort() async {
        guard let client else { return }
        defaultEffort = await client.defaultEffort()
    }

    /// Writes `sessions.default_effort` through the CLI and updates the cached default.
    func saveDefaultEffort(_ effort: SessionEffort) async throws {
        guard let client else {
            throw MossClient.Failure.command(L.t("cc-moss not found", "没找到 cc-moss"))
        }
        try await client.setDefaultEffort(effort)
        defaultEffort = effort
    }

    private(set) var switchingDefaultAgent = false
    private(set) var syncingToolkitSkills = false

    /// All live sessions asking for attention, in the exact order shown on the Sessions page
    /// (pinned first, then the `Needs you` triage order).
    var allNeedsYou: [Session] {
        let split = pins.split(sessions)
        let pinnedNeeds = split.pinned.filter { $0.state == .needsYou && !$0.isMoss }
        let unpinnedNeeds = SessionList.sortNeedsYou(
            RestoreGroups.listed(split.rest).filter { $0.state == .needsYou && !$0.isMoss }
        )
        return pinnedNeeds + unpinnedNeeds
    }

    /// Cycle selection to the next session waiting on you, switching to Sessions and scrolling into view.
    func jumpToNextNeedsYou() {
        let list = allNeedsYou
        guard !list.isEmpty else {
            say(L.t("No sessions are waiting on you.", "没有需要你的会话。"))
            return
        }
        if searching { query = "" }
        if stateFilter != nil && stateFilter != .needsYou { stateFilter = nil }
        page = .sessions
        let next: Session
        if let current = selectedID, let idx = list.firstIndex(where: { $0.id == current }) {
            next = list[(idx + 1) % list.count]
        } else {
            next = list[0]
        }
        selectedID = next.id
        revealTick += 1
    }

    /// Toggle the default coding assistant between Claude Code and Antigravity.
    func switchDefaultAgent() {
        guard !interactionFrozen else {
            if let hint = networkFreezeHint { say(hint) }
            return
        }
        guard client != nil, !switchingDefaultAgent else { return }
        let next: AgentKind = defaultAgent == .claude ? .agy : .claude
        switchingDefaultAgent = true
        Task {
            defer { switchingDefaultAgent = false }
            do {
                try await saveDefaultAgent(next)
                say(L.t("New sessions now start with \(next.displayName).", "新会话默认改用 \(next.displayName)。"))
            } catch {
                say(L.t("Couldn't switch assistant right now. Try again in a moment.", "暂时没能切换默认助手，稍后再试一次。"))
            }
        }
    }

    /// Update built-in assistant skills via `cc-moss setup --skills-only --yes` without overwriting custom ones.
    func syncToolkitSkills() {
        guard !interactionFrozen else {
            if let hint = networkFreezeHint { say(hint) }
            return
        }
        guard let client, !syncingToolkitSkills else { return }
        let expectedPath = cliPath
        syncingToolkitSkills = true
        say(L.t("Syncing assistant skills…", "正在同步助手技能…"))
        Task {
            defer { syncingToolkitSkills = false }
            do {
                try await client.updateToolkitSkills()
                guard cliPath == expectedPath else { return }
                let fresh = await client.toolkitSkillStatus()
                guard cliPath == expectedPath else { return }
                say(fresh.syncOutcomeMessage())
            } catch {
                guard cliPath == expectedPath else { return }
                say(ToolkitSkillStatus.updateErrorSummary(for: error))
            }
        }
    }

    /// The settings (or language) changed: rebuild the client without starting
    /// background runtime loops early if first-run onboarding is still active.
    func relocate() {
        if runtimeStarted {
            start()
        } else {
            prepareClientOnly()
        }
    }

    func refresh() {
        if client == nil {
            // Installed since the app started?
            start()
            return
        }
        Task { await flight.request() }
    }

    /// Reloads `<stateDir>/daemon/network-status.json` off the main actor.
    func reloadNetworkStatus() {
        let dir = effectiveStateDir
        Task.detached(priority: .utility) { [weak self] in
            let loaded = NetworkStatusStore.read(stateDir: dir)
            await MainActor.run { [weak self] in
                guard let self else { return }
                if self.networkStatus != loaded {
                    self.networkStatus = loaded
                } else {
                    self.syncInteractionFreezeState()
                }
            }
        }
    }

    /// Recomputes `interactionFreezeReason` and arms a one-shot timer when in the
    /// 5-second post-recovery settle cooldown so controls unfreeze automatically.
    func syncInteractionFreezeState(now: Date = Date()) {
        let reason = networkStatus.freezeReason(now: now)
        let changed = interactionFreezeReason != reason
        if changed {
            interactionFreezeReason = reason
        }
        freezeCooldownTimer?.invalidate()
        freezeCooldownTimer = nil
        if let remaining = networkStatus.remainingFreezeCooldown(now: now) {
            let timer = Timer(timeInterval: remaining + 0.05, repeats: false) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.syncInteractionFreezeState()
                }
            }
            timer.tolerance = 0.05
            RunLoop.main.add(timer, forMode: .common)
            freezeCooldownTimer = timer
        }
        onNetworkStatusChange?(networkStatus, reason)
    }

    /// Something worth seeing changed: route by channel so Slack writing
    /// `moss/chat.jsonl` stays on the Moss channel and never triggers an
    /// unrelated `cc-moss ls` + `ask list` refresh.
    private func changed(_ scopes: StateChange.Scope) {
        if scopes.contains(.networkStatus) {
            reloadNetworkStatus()
        }
        if scopes.contains(.mossChat) {
            markMossChatDirty()
        }
        if !scopes.intersection([.registry, .asks]).isEmpty {
            scheduleRefresh()
        } else if scopes.contains(.mossChat) {
            mossChatChanged()
        }
    }

    private func scheduleRefresh() {
        guard paced == nil else { return }
        let wait = lastLoad.addingTimeInterval(StateChange.gap(panelShown: panelShown)).timeIntervalSinceNow
        paced = Task { @MainActor [weak self] in
            if wait > 0 {
                do {
                    try await Task.sleep(for: .seconds(wait))
                } catch {
                    return
                }
            }
            guard !Task.isCancelled else { return }
            self?.paced = nil
            self?.refresh()
        }
    }

    private func mossChatChanged() {
        guard MossReadPolicy.shouldReadOnChatFileChange(
            panelShown: panelShown,
            onMossPage: page == .moss,
            awaitingPanelReply: mossDesk.hasPendingPanelReplies,
            isHostMode: mossDesk.status?.mode == .host
        ) else { return }
        guard mossPaced == nil else { return }
        let wait = lastMossLoad.addingTimeInterval(StateChange.gap(panelShown: panelShown)).timeIntervalSinceNow
        mossPaced = Task { @MainActor [weak self] in
            if wait > 0 {
                do {
                    try await Task.sleep(for: .seconds(wait))
                } catch {
                    return
                }
            }
            guard !Task.isCancelled else { return }
            self?.mossPaced = nil
            await self?.syncMoss()
        }
    }

    /// Load now and wait for it; for screenshots.
    func loadNow() async { await load() }

    private func load() async {
        guard let client else { return }
        refreshing = true
        lastLoad = Date()
        defer { refreshing = false }
        do {
            let snap = try await client.snapshot()
            cliCapabilities = snap.capabilities
            let split = Grouping.splitMoss(snap.sessions)
            moss = split.moss
            // Archived ones live in their own group, out of every count.
            let shelf = Archive.split(split.others)
            if archived != shelf.archived { archived = shelf.archived }
            sessions = shelf.open
            recoveryOperations.observe(sessions)
            // Pins of sessions that are gone or closed go (saved with the next pin).
            let kept = pins.pruned(keeping: sessions)
            if kept != pins { pins = kept }
            let liveIDs = Set(sessions.map(\.id))
            if let pool = closedPool {
                let pruned = pool.filter { !liveIDs.contains($0.id) }
                if pruned != pool { closedPool = pruned }
            }
            if let pool = searchPool {
                let byID = Dictionary(sessions.map { ($0.id, $0) }, uniquingKeysWith: { _, last in last })
                let updated = pool.map { byID[$0.id] ?? $0 }
                if updated != pool { searchPool = updated }
            }
            let keepRestorable = Set(sessions.filter { $0.state == .interrupted }.map(\.id))
                .union((closedPool ?? []).map(\.id))
            restoreFlow.prune(keeping: keepRestorable)
            restoreSourceFlow.observe(sessions + (closedPool ?? []))
            if restoreSourceFlow.picker == nil { restoreSourcePicker?.cancel(nil) }
            // Suggestions of sessions that ended or went: forgotten.
            suggestionCache.keep(only: Set(sessions.filter { $0.state != .closed }.map(\.id)).union(["moss"]))
            phase = .ready
            if let dir = snap.stateDir { watch(dir) }
            if let reveal, reveal.until > Date(), visible.contains(where: { $0.id == reveal.id }) {
                selectedID = reveal.id
                revealTick += 1
            } else if selectedID == nil || !visible.contains(where: { $0.id == selectedID }) {
                selectFirst()
            }
            requestPanelResize()
            // The questions and Moss side by side: each can take a while.
            async let asks: Void = loadAsks()
            async let moss: Void = syncMoss()
            _ = await (asks, moss)
            requestPanelResize()
        } catch MossClient.Failure.newerSchema {
            phase = .needsUpgrade
            requestPanelResize()
        } catch MossClient.Failure.command(let message) {
            phase = .failed(message)
            requestPanelResize()
        } catch MossClient.Failure.timedOut {
            phase = .failed(L.t("cc-moss took too long to answer.", "cc-moss 太久没回话了。"))
            requestPanelResize()
        } catch {
            phase = .failed("\(error)")
            requestPanelResize()
        }
    }

    private func watch(_ dir: String) {
        guard dir != watchedDir else { return }
        watchedDir = dir
        // Starting and stopping a stream waits on fseventsd, which can stop
        // answering for good; on the main thread that froze the whole app.
        let old = watcher
        watcher = nil
        poller = nil
        Task.detached { old?.stop() }
        Task.detached { [weak self] in
            let started = DirectoryWatcher(path: dir, latency: 1.0) { [weak self] paths, rescan in
                let announced = FileManager.default.fileExists(atPath: dir + "/registry.changed")
                let scopes = StateChange.scopes(for: paths, rescan: rescan, in: dir, announced: announced)
                guard !scopes.isEmpty else { return }
                Task { @MainActor in self?.changed(scopes) }
            }
            guard let self else {
                started?.stop()
                return
            }
            await self.adopt(started, for: dir)
        }
        // No stream after a few seconds: look at the folder ourselves.
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(StatePoller.patience))
            guard let self, self.watchedDir == dir, self.watcher == nil, self.poller == nil else { return }
            self.poller = StatePoller(stateDir: dir) { [weak self] scopes in self?.changed(scopes) }
        }
        // Opened before the folder was known (a cold launch by a link): mark it now.
        PanelOpenedMark.touchIfShown(panelShown, stateDir: dir)
        // Presence and network monitors may have started before the state directory was known.
        SlackPresenceMonitor.shared.evaluateNow(forceWrite: true)
        NetworkMonitor.shared.publishNow()
        reloadNetworkStatus()
    }

    /// The watcher started off the main thread: kept if the folder is still
    /// the one watched, and then polling stops.
    private func adopt(_ started: DirectoryWatcher?, for dir: String) {
        guard watchedDir == dir else {
            Task.detached { started?.stop() }
            return
        }
        watcher = started
        if started != nil { poller = nil }
    }

    func selectFirst() { selectedID = visible.first?.id }

    /// Settings › General › Menu Bar: icon only, or icon and number.
    static let showCountKey = "menuBarShowsCount"

    func syncIcon() {
        icon.syncMotion()
        icon.update(Grouping.alerting(sessions, moss: moss),
                    showCount: UserDefaults.standard.bool(forKey: Self.showCountKey))
    }

    func move(_ delta: Int) {
        let list = visible
        guard !list.isEmpty else { return }
        let i = list.firstIndex { $0.id == selected?.id } ?? 0
        selectedID = list[min(max(i + delta, 0), list.count - 1)].id
    }

    /// cc-moss by absolute path, so commands work whatever the PATH.
    private var cli: String { client?.executable ?? "cc-moss" }

    /// The command that takes you into a session, for pasting into any terminal.
    func attachCommand(_ s: Session) -> String {
        LaunchPlan.attachCommand(cli: cli, handle: s.handle)
    }

    /// The command that brings an interrupted session back.
    func restoreCommand(_ s: Session) -> String {
        LaunchPlan.restoreCommand(cli: cli, handle: s.target)
    }

    /// Open `s` in the chosen terminal, off the main thread (AppleScript and
    /// `open` can take a while, or wait on a permission prompt). `done` gets
    /// true when it opened; otherwise `openProblem` or the notice says why.
    func open(_ s: Session, done: (@MainActor (Bool) -> Void)? = nil) {
        guard permitsRecordTarget(s) else { done?(false); return }
        terminals.settle()
        let handle = s.handle, cli = cli, terminal = terminals.current, style = terminals.openStyle
        Task {
            let problem = await Opener.open(handle: handle, cli: cli, in: terminal, style: style)
            openProblem = problem
            done?(problem == nil)
        }
    }

    func copy(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    // MARK: - Diagnostics

    /// Canonical local logs directory (`~/Library/Logs/cc-moss/`).
    var defaultLogsDirectoryURL: URL {
        if let cached = settingsCache.debugStatus?.logDirectoryURL {
            return cached
        }
        return FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Logs/cc-moss", isDirectory: true)
    }

    /// Exports recent macOS App `OSLogStore` entries to a private temp file, builds a
    /// redacted diagnostic bundle via `cc-moss debug bundle`, cleans up the temp file,
    /// and reveals the resulting archive in Finder.
    func exportDiagnosticsBundle(since: String = "24h") async -> Result<DebugBundleResult, Error> {
        guard let client else {
            return .failure(MossClient.Failure.command(L.t("cc-moss not found", "没找到 cc-moss")))
        }
        let tempLogURL = await Task.detached(priority: .utility) {
            OSLogCollector.writeRecentLogsToTempFile(windowSeconds: 7200)
        }.value
        defer {
            if let tempLogURL {
                try? FileManager.default.removeItem(at: tempLogURL)
            }
        }
        do {
            let result = try await client.exportDebugBundle(since: since, oslogPath: tempLogURL?.path)
            MossLog.settings.info(
                "exported diagnostic bundle \(result.filename, privacy: .public) bytes=\(result.bytes, privacy: .public) oslog=\(result.oslogIncluded, privacy: .public)"
            )
            NSWorkspace.shared.activateFileViewerSelecting([result.fileURL])
            if let updated = try? await client.debugStatus() {
                settingsCache.debugStatus = updated
            }
            return .success(result)
        } catch {
            MossLog.settings.error("failed to export diagnostic bundle: \(String(describing: error), privacy: .private)")
            return .failure(error)
        }
    }

    /// Generates a redacted 24-hour Markdown diagnostic summary and copies it to the clipboard.
    func copyDiagnosticsSummary(since: String = "24h") async -> Result<String, Error> {
        guard let client else {
            return .failure(MossClient.Failure.command(L.t("cc-moss not found", "没找到 cc-moss")))
        }
        do {
            let report = try await client.debugReport(since: since)
            copy(report.markdown)
            MossLog.settings.info("copied diagnostic summary (\(report.markdown.utf8.count, privacy: .public) bytes)")
            return .success(report.markdown)
        } catch {
            MossLog.settings.error("failed to generate diagnostic summary: \(String(describing: error), privacy: .private)")
            return .failure(error)
        }
    }

    /// Ensures the local cc-moss logs folder exists and reveals it in Finder.
    func openLogsFolder() {
        let url = defaultLogsDirectoryURL
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        NSWorkspace.shared.open(url)
    }

    /// Launches macOS Console.app for inspecting live unified logs.
    func openConsoleApp() {
        let consoleURL = NSWorkspace.shared.urlForApplication(withBundleIdentifier: "com.apple.Console")
            ?? URL(fileURLWithPath: "/System/Applications/Utilities/Console.app")
        NSWorkspace.shared.openApplication(at: consoleURL, configuration: NSWorkspace.OpenConfiguration()) { _, error in
            if let error {
                MossLog.settings.error("failed to open Console.app: \(error.localizedDescription, privacy: .private)")
            }
        }
    }
}

/// The panel's pages, picked in its side rail.
enum PanelPage: Equatable {
    case sessions
    /// Questions and replies waiting on you (user 2026-10-18).
    case queue
    /// Moss's status and a conversation with it (T2.3).
    case moss
}
