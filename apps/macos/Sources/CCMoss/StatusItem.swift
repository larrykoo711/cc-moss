import AppKit
import MossKit
import OSLog
import SwiftUI

/// cc-moss:// links on their way to the panel, for watching a cold start:
/// `log stream --level debug --predicate 'subsystem == "io.github.larrykoo711.cc-moss" && category == "link"'`
let linkLog = Logger(subsystem: "io.github.larrykoo711.cc-moss", category: "link")

/// Owns the menu bar item. We drive an `NSStatusItem` ourselves rather than
/// SwiftUI's `MenuBarExtra`: a label change there costs a full scene update
/// per frame, while setting `button.image` is all an animation frame needs.
@MainActor
final class StatusItemController {
    let panel: PanelController
    /// Optional click interceptor; returning `true` consumes the click (e.g.
    /// bringing first-run onboarding forward instead of opening the panel).
    var onClick: (() -> Bool)?
    private let item: NSStatusItem
    private let icon: MenuBarIcon
    private var onboardingPending = false

    init(model: AppModel) {
        icon = model.icon
        item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        panel = PanelController(model: model)
        guard let button = item.button else { return }
        button.imagePosition = .imageOnly
        button.target = self
        button.action = #selector(clicked)
        // Open on press, like a menu.
        button.sendAction(on: [.leftMouseDown, .rightMouseDown])
        panel.anchor = { [weak self] in self?.buttonFrame }
        panel.onVisibilityChange = { [weak button] shown in button?.highlight(shown) }
        show(icon.image)
        icon.onImage = { [weak self] image in self?.show(image) }
    }

    private func show(_ image: NSImage) {
        guard let button = item.button else { return }
        button.image = image
        let label = onboardingPending
            ? L.t("cc-moss: Finish setup", "cc-moss：完成初始设置")
            : ("cc-moss: " + icon.state.label)
        if button.accessibilityLabel() != label { button.setAccessibilityLabel(label) }
    }

    func setOnboardingPending(_ pending: Bool) {
        onboardingPending = pending
        show(icon.image)
    }

    /// The status button is in the menu bar (it has a window): the panel can
    /// be placed under it.
    var isPlaced: Bool { item.button?.window != nil }

    /// The button's rectangle on screen.
    private var buttonFrame: NSRect? {
        guard let button = item.button, let window = button.window else { return nil }
        return window.convertToScreen(button.convert(button.bounds, to: nil))
    }

    @objc private func clicked() {
        if onClick?() == true { return }
        panel.toggle()
    }
}

/// A borderless panel that can take the keyboard (for the search field)
/// without a title bar; `close()` (Esc in the panel, opening Settings) only hides it.
class KeyPanel: NSPanel {
    var onClose: (() -> Void)?
    var onCancel: (() -> Bool)?
    /// Root-level Command shortcut handler (routed via `PanelKeyRouter` inside `PanelView`).
    var onKeyCommand: ((NSEvent) -> Bool)?

    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }

    /// Whether the panel's focused text field currently holds an active IME composition.
    var isIMEComposing: Bool {
        guard let view = firstResponder as? NSTextView else { return false }
        return view.hasMarkedText()
    }

    /// Whether a text field inside this panel currently owns keyboard focus and has a selection.
    var textInputState: (focused: Bool, hasSelection: Bool) {
        guard let view = firstResponder as? NSTextView else { return (false, false) }
        return (true, view.selectedRange().length > 0)
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if event.type == .keyDown,
           NSApp.keyWindow == nil || NSApp.keyWindow === self,
           onKeyCommand?(event) == true {
            return true
        }
        return super.performKeyEquivalent(with: event)
    }

    override func close() {
        orderOut(nil)
        onClose?()
    }

    override func cancelOperation(_ sender: Any?) {
        if onCancel?() == true { return }
        close()
    }
}

/// The sessions panel under the menu bar item. `show()` / `toggle()` are
/// public so a global hotkey or a notification click can open it too.
@MainActor
final class PanelController {
    /// Where the status button is on screen; nil puts the panel under the menu bar's right side.
    var anchor: (() -> NSRect?)?
    var onVisibilityChange: ((Bool) -> Void)?
    private(set) var isShown = false

    private let model: AppModel
    private var window: KeyPanel?
    private var host: NSView?
    private var monitors: [Any] = []
    private var observers: [NSObjectProtocol] = []
    /// A click on the status button first takes the key away from the
    /// panel (hiding it), then toggles: don't reopen it straight away.
    private var hiddenAt: TimeInterval = 0
    /// Until then, losing the key or the app's activation doesn't hide the
    /// panel: a link that launched the app opens it while the launch is
    /// still settling who's frontmost.
    private var steadyUntil: TimeInterval = 0

    /// Shown and visible on screen.
    var isVisible: Bool { isShown && window?.isVisible == true }

    /// Show it, and keep it through the next `seconds` of focus changes.
    func show(holding seconds: TimeInterval) {
        steadyUntil = ProcessInfo.processInfo.systemUptime + seconds
        closedOnPurpose = false
        show()
    }

    /// Closed on purpose (Esc, a click elsewhere, the icon, opening
    /// something) since a link last showed it: a later check doesn't bring it back.
    private(set) var closedOnPurpose = false

    private var steady: Bool { ProcessInfo.processInfo.systemUptime < steadyUntil }

    static let cornerRadius: CGFloat = 14

    init(model: AppModel) {
        self.model = model
        self.model.onPanelResizeNeeded = { [weak self] in
            self?.resizeToFit(animated: true)
        }
    }

    /// Smoothly adapts the open panel's height (e.g. switching between compact
    /// Sessions and the Moss Host dashboard) while keeping the top edge anchored
    /// beneath the menu bar.
    func resizeToFit(animated: Bool = true) {
        guard isShown, let panel = window, let visible = screen()?.visibleFrame else { return }
        let targetHeight = model.sizePanel(visible: visible.height)
        guard abs(panel.frame.height - targetHeight) > 0.5 else { return }
        let topY = panel.frame.maxY
        let idealY = topY - targetHeight
        let minY = visible.minY + 12
        let maxY = max(minY, visible.maxY - targetHeight)
        let clampedY = min(max(idealY, minY), maxY)
        let nextFrame = NSRect(x: panel.frame.origin.x, y: clampedY, width: Theme.panelWidth, height: targetHeight)
        panel.setFrame(nextFrame, display: true, animate: animated)
        panel.invalidateShadow()
    }

    func toggle() {
        if isShown {
            hide("toggled")
        } else if ProcessInfo.processInfo.systemUptime - hiddenAt > 0.25 {
            show()
        }
    }

    func show() {
        let wasShown = isShown
        if !wasShown {
            isShown = true
            onVisibilityChange?(true)
        }
        let panel = window ?? makeWindow()
        window = panel
        // Its size is picked as it opens, never while it's open.
        if !wasShown, let visible = screen()?.visibleFrame {
            let height = model.sizePanel(visible: visible.height)
            if abs(panel.frame.height - height) > 0.5 {
                panel.setContentSize(NSSize(width: Theme.panelWidth, height: height))
            }
        }
        position(panel)
        // Lay out the freshly awakened panel before ordering it front so
        // waking from background hibernation never flashes a blank frame.
        if !wasShown {
            if let host {
                host.needsLayout = true
                host.layoutSubtreeIfNeeded()
            }
            panel.contentView?.needsLayout = true
            panel.contentView?.layoutSubtreeIfNeeded()
        }
        // Key without activating the app: the search field takes typing at
        // once and the app you were in stays frontmost.
        panel.makeKeyAndOrderFront(nil)
        panel.invalidateShadow()
        guard !wasShown else { return }
        startWatching(panel)
    }

    func hide(_ reason: String = "asked") {
        guard isShown else { return }
        linkLog.debug("panel hidden: \(reason, privacy: .public)")
        window?.orderOut(nil)
        didHide()
    }

    /// Show it again when it is meant to be up but isn't on screen (ordered
    /// out by something that didn't go through `hide`).
    func showAgain(holding seconds: TimeInterval) {
        if isShown, window?.isVisible != true {
            linkLog.debug("panel was shown but not on screen: resetting")
            isShown = false
            stopWatching()
        }
        show(holding: seconds)
        linkLog.debug("panel shown again; visible: \(self.isVisible)")
    }

    private func didHide() {
        guard isShown else { return }
        closedOnPurpose = true
        isShown = false
        hiddenAt = ProcessInfo.processInfo.systemUptime
        stopWatching()
        onVisibilityChange?(false)
    }

    private func makeWindow() -> KeyPanel {
        let size = NSSize(width: Theme.panelWidth, height: model.panelHeight)
        let panel = KeyPanel(
            contentRect: NSRect(origin: .zero, size: size),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered, defer: true
        )
        panel.isFloatingPanel = true
        panel.level = .statusBar
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary, .transient]
        panel.animationBehavior = .utilityWindow
        panel.onClose = { [weak self] in self?.didHide() }
        panel.onCancel = { [weak model] in
            guard let model, model.mentionHover != nil else { return false }
            model.resetMentionHover()
            return true
        }

        // Frosted glass behind the panel's own near-opaque surface, rounded.
        let glass = NSVisualEffectView(frame: NSRect(origin: .zero, size: size))
        glass.material = .popover
        glass.blendingMode = .behindWindow
        glass.state = .active
        glass.maskImage = Self.roundedMask(radius: Self.cornerRadius)
        glass.autoresizingMask = [.width, .height]
        let host = NSHostingView(rootView: PanelView(model: model, hibernateWhenHidden: true)
            .environment(\.closePanel) { [weak self] in self?.hide("closed from inside (Esc, opened something)") }
            .followsLanguage())
        host.frame = glass.bounds
        host.autoresizingMask = [.width, .height]
        host.wantsLayer = true
        host.layer?.cornerRadius = Self.cornerRadius
        host.layer?.cornerCurve = .continuous
        host.layer?.masksToBounds = true
        glass.addSubview(host)
        self.host = host
        panel.contentView = glass
        return panel
    }

    /// Under the status button, left edges aligned, kept on its screen.
    /// The screen the status button is on.
    private func screen() -> NSScreen? {
        let button = anchor?()
        return NSScreen.screens.first { s in button.map { s.frame.intersects($0) } ?? false } ?? NSScreen.main
    }

    /// Placed by `PanelPlacement`: under the icon when it's laid out, else
    /// the top right of the screen under the pointer; always on a screen.
    private func position(_ panel: NSPanel) {
        let screens = ([NSScreen.main].compactMap { $0 } + NSScreen.screens.filter { $0 != NSScreen.main })
            .map { PanelPlacement.Screen(frame: $0.frame, visible: $0.visibleFrame) }
        let frame = PanelPlacement.frame(anchor: anchor?(), screens: screens, mouse: NSEvent.mouseLocation,
                                         size: panel.frame.size)
        panel.setFrame(frame, display: false)
        linkLog.debug("panel placed at \(frame.debugDescription, privacy: .public); icon: \((self.anchor?()).map { $0.debugDescription } ?? "none", privacy: .public)")
    }

    /// The icon got a real place after the panel opened without one (a cold
    /// launch): put the panel under it.
    func reanchor() {
        guard isShown, let window else { return }
        position(window)
    }

    private func startWatching(_ panel: NSPanel) {
        // A click anywhere in another app.
        if let m = NSEvent.addGlobalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown], handler: { [weak self] _ in
            MainActor.assumeIsolated {
                // A dropdown open over the panel closes on the same click;
                // look again once it has.
                guard PanelHold.active else { self?.hide("a click in another app"); return }
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in
                    if !PanelHold.active { self?.hide("a click in another app") }
                }
            }
        }) {
            monitors.append(m)
        }
        let center = NotificationCenter.default
        // Another window of ours (Settings) or another app took the keyboard;
        // not our own dropdown or folder picker over the panel (PanelHold).
        observers.append(center.addObserver(forName: NSWindow.didResignKeyNotification, object: panel, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, !PanelHold.active else { return }
                // Another window of ours has the key now, or the app is
                // active (the keyboard went somewhere real); key going to
                // nobody while the app isn't active took nothing from us.
                let reason = PanelHide.Reason.resignedKey(keyTaken: NSApp.keyWindow != nil && NSApp.keyWindow !== panel)
                guard PanelHide.shouldHide(reason, appActive: NSApp.isActive, justOpenedByLink: self.steady) else {
                    linkLog.debug("resign key ignored (app active: \(NSApp.isActive), just opened by a link: \(self.steady))")
                    return
                }
                self.hide("resigned key")
            }
        })
        observers.append(center.addObserver(forName: NSApplication.didResignActiveNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, !PanelHold.active else { return }
                guard PanelHide.shouldHide(.appResignedActive, appActive: NSApp.isActive, justOpenedByLink: self.steady) else {
                    linkLog.debug("resign active ignored (just opened by a link)")
                    return
                }
                self.hide("app resigned active")
            }
        })
    }

    private func stopWatching() {
        monitors.forEach(NSEvent.removeMonitor)
        monitors.removeAll()
        observers.forEach(NotificationCenter.default.removeObserver)
        observers.removeAll()
    }

    /// A stretchable rounded-rectangle mask for the glass.
    private static func roundedMask(radius: CGFloat) -> NSImage {
        let edge = radius * 2 + 1
        let image = NSImage(size: NSSize(width: edge, height: edge), flipped: false) { rect in
            NSColor.black.setFill()
            NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius).fill()
            return true
        }
        image.capInsets = NSEdgeInsets(top: radius, left: radius, bottom: radius, right: radius)
        image.resizingMode = .stretch
        return image
    }
}

/// How the panel's content hides its window (Esc, opening Settings). The
/// default closes whatever window has the keyboard, for previews.
private struct ClosePanelKey: EnvironmentKey {
    static let defaultValue: @MainActor () -> Void = { NSApplication.shared.keyWindow?.close() }
}

extension EnvironmentValues {
    var closePanel: @MainActor () -> Void {
        get { self[ClosePanelKey.self] }
        set { self[ClosePanelKey.self] = newValue }
    }
}

/// Creates the status item once the app has launched.
@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    let model: AppModel
    private(set) var statusItem: StatusItemController?
    /// Mo, the desktop pet; present (and invisible) even while switched off.
    private(set) var pet: PetController?
    /// True during startup preflight or while gated inside onboarding (first-run
    /// or restart self-check failed), keeping all background runtime loops off.
    private var onboardingLocked = true
    private var preflightChecking = true
    private var pendingPanelOpen = false
    private var lockedRestartRepair = false
    private var lockedDefaultStep: WelcomeFlow.Step = .welcome
    private var lockedOpenHostSetup = false
    private var runtimeActivated = false

    override init() {
        self.model = AppModel(deferStartup: true)
        super.init()
    }

    /// The panel, for code that wants to open it (hotkey, notifications).
    var panel: PanelController? { statusItem?.panel }

    /// The one reader of the event stream, and where its alerts go (T2.3).
    private var events: EventFeed?
    /// A cc-moss:// link that arrived before the panel existed (a cold start).
    private var pendingLink: PanelLink?
    private var alerts: AlertCenter?
    private var startup: StartupReminder?
    private var workspaceObservers: [NSObjectProtocol] = []
    private var defaultsObserver: NSObjectProtocol?
    private var singleInstanceObserver: NSObjectProtocol?
    private var dndWakeTimer: Timer?
    private var duplicateInstance = false

    /// Before SwiftUI sees any event: hand off immediately if another app-bundle
    /// instance is already running, otherwise apply appearance and take URL links.
    func applicationWillFinishLaunching(_ notification: Notification) {
        if handOffToExistingInstanceIfNeeded() {
            duplicateInstance = true
            return
        }
        AppAppearance.apply()
        takeLinks()
    }

    /// `cc-moss://` links as an Apple Event, handled here. Left to SwiftUI,
    /// a link went to the Settings window scene and opened Settings too.
    private func takeLinks() {
        NSAppleEventManager.shared().setEventHandler(self, andSelector: #selector(openLink(_:reply:)),
                                                     forEventClass: AEEventClass(kInternetEventClass),
                                                     andEventID: AEEventID(kAEGetURL))
        linkLog.debug("link handler installed")
    }

    @objc private func openLink(_ event: NSAppleEventDescriptor, reply: NSAppleEventDescriptor) {
        guard let raw = event.paramDescriptor(forKeyword: keyDirectObject)?.stringValue, let url = URL(string: raw) else { return }
        linkLog.debug("link event received: \(raw, privacy: .public)")
        application(NSApp, open: [url])
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        if duplicateInstance || handOffToExistingInstanceIfNeeded() {
            duplicateInstance = true
            NSApp.terminate(nil)
            return
        }
        if let bundleID = Bundle.main.bundleIdentifier, !bundleID.isEmpty {
            installSingleInstanceObserver(bundleID: bundleID)
        }
        // SwiftUI may set its own link handler while launching: ours again.
        takeLinks()
        // Ask the system once now, off the main thread: Settings and Welcome
        // then know "Open at login" before they open.
        Task { await LoginItem.refresh() }
        // Dev only: `defaults write io.github.larrykoo711.cc-moss DevShowInDock -bool true` shows a Dock icon so screen-control tools find the app.
        if UserDefaults.standard.bool(forKey: "DevShowInDock") { NSApp.setActivationPolicy(.regular) }
        let status = StatusItemController(model: model)
        status.onClick = { [weak self] in
            guard let self else { return false }
            if self.preflightChecking {
                self.pendingPanelOpen = true
                return true
            }
            guard self.onboardingLocked else { return false }
            self.bringOnboardingForward()
            return true
        }
        status.setOnboardingPending(FirstRunLaunchGate.isLocked(.standard))
        statusItem = status
        // The global shortcut does what a click on the icon does (or tests
        // itself on Step 5 of Welcome, never opening the panel while locked).
        HotKeyCenter.shared.onPress = { [weak self] in
            guard let self else { return }
            if WelcomeWindow.isShown, let tried = WelcomeWindow.onShortcut {
                tried()
            } else if self.preflightChecking {
                self.pendingPanelOpen = true
            } else if self.onboardingLocked {
                self.bringOnboardingForward()
            } else {
                self.panel?.toggle()
            }
        }
        startLanguage()
        WelcomeWindow.openPanel = { [weak self] in self?.panel?.show() }
        WelcomeWindow.onOnboardingComplete = { [weak self] openPanel in
            self?.activateRuntimeAfterOnboarding(openPanel: openPanel)
        }

        Task { @MainActor [weak self] in
            await self?.runStartupPreflight()
        }
    }

    /// Runs before starting any background daemon/watchers/pet/alerts:
    /// 1. First-time installs (`!welcomeSeen`) stay strictly inside Welcome.
    /// 2. Restarts (`welcomeSeen`) self-check CLI, terminal tools, tmux, selected
    ///    Claude/AGY installation & login, and Host FDA/Slack; any missing item
    ///    gates the app inside onboarding until fixed and Ready.
    private func runStartupPreflight() async {
        let resume = OnboardingResume.consume(from: .standard)
        let welcomeSeen = !WelcomeFlow.shouldShow(.standard)

        if !welcomeSeen {
            let startStep = resume?.welcomeStep ?? .welcome
            let openHost = resume.map { $0.destination == .welcomeWithHostSetup || $0.destination == .hostSetupOnly } ?? false
            lockedRestartRepair = false
            lockedDefaultStep = startStep
            lockedOpenHostSetup = openHost
            preflightChecking = false
            onboardingLocked = true
            statusItem?.setOnboardingPending(true)
            let delay = resume != nil ? 0.55 : 0.75
            try? await Task.sleep(for: .seconds(delay))
            guard onboardingLocked else { return }
            WelcomeWindow.show(
                model: model,
                start: startStep,
                openHostSetupOnAppear: openHost,
                firstRunLocked: true,
                isRestartRepair: false
            )
            return
        }

        // Returning install / restart: verify dependencies, assistant login, and Host readiness.
        let prereqs = await evaluateRestartPrerequisites()
        let verdict = StartupPreflight.evaluate(
            welcomeSeen: true,
            resume: resume,
            prerequisites: prereqs
        )

        preflightChecking = false
        switch verdict {
        case .launchRuntime:
            onboardingLocked = false
            let shouldOpenPanel = pendingPanelOpen
            pendingPanelOpen = false
            activateRuntime(openPendingLink: !shouldOpenPanel)
            if shouldOpenPanel {
                pendingLink = nil
                panel?.show()
            }
            if let resume {
                // Skip reopening Welcome if a restart-repair Host user just
                // fixed their last blocker (e.g. FDA Quit & Reopen) and is now Ready.
                let skipCompletedRepair = prereqs.mode == .host && resume.destination != .hostSetupOnly
                if !skipCompletedRepair {
                    try? await Task.sleep(for: .seconds(0.5))
                    switch resume.destination {
                    case .welcome:
                        WelcomeWindow.show(model: model, start: resume.welcomeStep)
                    case .welcomeWithHostSetup:
                        WelcomeWindow.show(
                            model: model,
                            start: resume.welcomeStep,
                            openHostSetupOnAppear: true
                        )
                    case .hostSetupOnly:
                        HostModeSetupWindow.show(model: model)
                    }
                }
            }

        case let .requireOnboarding(startStep, openHostSetup, isRestartRepair, _):
            onboardingLocked = true
            pendingPanelOpen = false
            lockedRestartRepair = isRestartRepair
            lockedDefaultStep = startStep
            lockedOpenHostSetup = openHostSetup
            statusItem?.setOnboardingPending(true)
            try? await Task.sleep(for: .seconds(0.4))
            guard onboardingLocked else { return }
            WelcomeWindow.show(
                model: model,
                start: startStep,
                openHostSetupOnAppear: openHostSetup,
                firstRunLocked: true,
                isRestartRepair: isRestartRepair
            )
        }
    }

    private func evaluateRestartPrerequisites() async -> FirstRunLaunchGate.Prerequisites {
        guard let client = model.client else {
            return FirstRunLaunchGate.Prerequisites.evaluate(
                cliAvailable: false,
                plan: nil,
                mode: .steward,
                hostGateReady: false
            )
        }
        async let planTask: InstallPlan? = try? client.installPlan()
        async let rawAgentTask: String? = try? client.config("sessions.default_agent")
        async let modeTask: MossMode = client.mossMode()

        let plan = await planTask
        let rawAgent = await rawAgentTask
        let mode = await modeTask

        let configuredAgent: AgentKind? = rawAgent
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() }
            .flatMap(AgentKind.init(rawValue:))
        let effectiveAgent = configuredAgent ?? plan?.preferredAgent ?? .claude
        model.defaultAgent = effectiveAgent

        var hostGateReady = (mode != .host)
        if mode == .host {
            async let readinessTask: HostReadiness? = try? client.hostCheck()
            async let slackStatusTask: SlackStatus? = try? client.slackStatus()
            async let slackEnabledTask: String? = try? client.config(SlackConfigSnapshot.enabledKey)
            async let slackOwnerTask: String? = try? client.config(SlackConfigSnapshot.ownerUserIdKey)

            let readiness = await readinessTask
            let initialSlackStatus = await slackStatusTask
            let slackEnabled = HostReadiness.boolValue(await slackEnabledTask, default: false)
            let slackOwner = await slackOwnerTask
            let slackStatus = await StartupPreflight.pollSlackStatusForBootHandshake(
                initial: initialSlackStatus,
                slackEnabled: slackEnabled,
                configuredOwnerUserId: slackOwner,
                maxWaitAttempts: 10
            ) {
                try? await client.slackStatus()
            }
            let fda = await FullDiskAccess.probeEffective(readiness: readiness)
            if let fda {
                PermissionCenter.shared.syncFullDiskAccess(fda.grant)
            }
            var installedAgents: [AgentKind] = []
            if plan?.hasClaude == true { installedAgents.append(.claude) }
            if plan?.hasAgy == true { installedAgents.append(.agy) }
            let gate = HostModeGate.evaluate(
                readiness: readiness,
                liveFullDiskAccess: fda?.grant ?? .unknown,
                installedAgents: installedAgents,
                slackStatus: slackStatus,
                slackOwnerUserId: slackOwner,
                deferBackgroundService: true
            )
            hostGateReady = gate.isReady
        }

        return FirstRunLaunchGate.Prerequisites.evaluate(
            cliAvailable: true,
            plan: plan,
            selectedAgent: effectiveAgent,
            mode: mode,
            hostGateReady: hostGateReady,
            requireAllParts: false
        )
    }

    private func activateRuntime(openPendingLink: Bool) {
        guard !runtimeActivated else { return }
        runtimeActivated = true
        statusItem?.setOnboardingPending(false)
        if !model.runtimeStarted {
            model.start()
        }
        pet = PetController(model: model) { [weak self] in self?.panel?.show() }
        startAlerts()
        HotKeyCenter.shared.start()
        // An update can take Accessibility away; the panel says so.
        PermissionCenter.shared.checkAtLaunch(terminals: model.terminals, client: model.client)
        startSlackPresence()
        if openPendingLink, let link = pendingLink {
            pendingLink = nil
            linkLog.debug("pending link handled")
            DispatchQueue.main.async { [weak self] in self?.open(link) }
        }
    }

    private func activateRuntimeAfterOnboarding(openPanel: Bool) {
        onboardingLocked = false
        activateRuntime(openPendingLink: !openPanel)
        if openPanel {
            pendingLink = nil
            panel?.show()
        }
    }

    private func bringOnboardingForward() {
        guard !preflightChecking else { return }
        if SlackSetupWindow.isShown {
            SlackSetupWindow.bringForward()
        } else if HostModeSetupWindow.isShown {
            HostModeSetupWindow.bringForward()
        } else if WelcomeWindow.isShown {
            WelcomeWindow.bringForward()
        } else {
            let saved = OnboardingResume.peek(from: .standard)
            let openHost = saved.map { $0.destination == .welcomeWithHostSetup || $0.destination == .hostSetupOnly }
                ?? lockedOpenHostSetup
            WelcomeWindow.show(
                model: model,
                start: saved?.welcomeStep ?? lockedDefaultStep,
                openHostSetupOnAppear: openHost,
                firstRunLocked: true,
                isRestartRepair: lockedRestartRepair
            )
        }
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        WelcomeWindow.appIsTerminating = true
        return .terminateNow
    }

    /// `[ui] language` from the CLI's config; a switch reaches the CLI's own
    /// answers too (its client runs with the app's language).
    private func startLanguage() {
        LanguageState.shared.onChange = { [weak self] in self?.model.relocate() }
        guard let client = model.client else { return }
        Task { await LanguageState.shared.load(from: client) }
    }

    /// Lightweight macOS presence monitor for Slack auto-routing when enabled.
    private func startSlackPresence() {
        SlackPresenceMonitor.shared.attach { [weak self] in self?.model.stateDir }
        guard let client = model.client else { return }
        Task {
            let cfg = await client.slackConfig()
            SlackPresenceMonitor.shared.update(enabled: cfg.enabled && cfg.presenceRoute, awayAfterMinutes: cfg.awayAfterMinutes)
        }
    }

    /// Opened again (Spotlight, `open -a cc-moss`, the Dock icon when it
    /// shows): the panel, as a click on the menu bar icon would. Handy when
    /// the icon is hidden behind the notch or other icons.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        surfacePrimaryUI()
        return false
    }

    private func surfacePrimaryUI() {
        if preflightChecking {
            pendingPanelOpen = true
        } else if onboardingLocked {
            bringOnboardingForward()
        } else if SlackSetupWindow.isShown {
            SlackSetupWindow.bringForward()
        } else if HostModeSetupWindow.isShown {
            HostModeSetupWindow.bringForward()
        } else if WelcomeWindow.isShown {
            WelcomeWindow.bringForward()
        } else {
            panel?.show()
        }
    }

    private func handOffToExistingInstanceIfNeeded() -> Bool {
        guard let bundleID = Bundle.main.bundleIdentifier, !bundleID.isEmpty else { return false }
        let currentPID = ProcessInfo.processInfo.processIdentifier
        let running = NSRunningApplication.runningApplications(withBundleIdentifier: bundleID)
        let peers = running.map {
            SingleInstancePolicy.RunningApp(pid: $0.processIdentifier, isTerminated: $0.isTerminated)
        }
        guard let peerPID = SingleInstancePolicy.existingPeerPID(
            bundleIdentifier: bundleID,
            currentPID: currentPID,
            runningApps: peers
        ) else {
            return false
        }
        if let peer = running.first(where: { $0.processIdentifier == peerPID }) {
            peer.activate()
        }
        DistributedNotificationCenter.default().postNotificationName(
            SingleInstancePolicy.activationNotificationName(for: bundleID),
            object: nil,
            userInfo: nil,
            deliverImmediately: true
        )
        linkLog.info("another cc-moss instance (pid \(peerPID)) is already running; handing off and exiting")
        return true
    }

    private func installSingleInstanceObserver(bundleID: String) {
        guard singleInstanceObserver == nil else { return }
        let name = SingleInstancePolicy.activationNotificationName(for: bundleID)
        singleInstanceObserver = DistributedNotificationCenter.default().addObserver(
            forName: name,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.surfacePrimaryUI()
            }
        }
    }

    /// `cc-moss://panel[/sessions|queue|moss]`: the panel, on that page.
    func application(_ application: NSApplication, open urls: [URL]) {
        guard let link = urls.lazy.compactMap(PanelLink.init).first else { return }
        // Launched by the link: it comes before the panel exists, or while
        // first-run onboarding is still active. Keep until runtime activates.
        guard !onboardingLocked, panel != nil else {
            pendingLink = link
            linkLog.debug("link kept until onboarding completes and panel exists")
            if onboardingLocked {
                bringOnboardingForward()
            }
            return
        }
        open(link)
    }

    /// The panel on `link`'s page, from inside the app (Settings › Moss).
    static func show(_ link: PanelLink) {
        (NSApp.delegate as? AppDelegate)?.open(link)
    }

    private func open(_ link: PanelLink) {
        switch link {
        case .panel: break
        case .sessions: model.page = .sessions
        case .queue: model.showQueue()
        case .moss: model.showMoss()
        }
        showForLink(tries: 10)
    }

    /// Show the panel for a link: once the status button is in the menu bar
    /// (right after a cold launch it may not be yet; tried every 0.1 s for
    /// about a second), held through the launch's focus changes, and shown
    /// again once if it didn't stay up.
    private func showForLink(tries: Int) {
        guard let statusItem else { return }
        guard statusItem.isPlaced || tries <= 0 else {
            linkLog.debug("status button not placed yet; trying again")
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { [weak self] in self?.showForLink(tries: tries - 1) }
            return
        }
        // A link may have launched the app, which is then not active: make
        // it active, as a click on the menu bar icon does, so the panel
        // keeps the keyboard.
        NSApp.activate()
        statusItem.panel.show(holding: 1.5)
        linkLog.debug("panel shown for a link; visible: \(statusItem.panel.isVisible), app active: \(NSApp.isActive)")
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { [weak self] in
            guard let panel = self?.statusItem?.panel else { return }
            // Closed by you meanwhile: it stays closed.
            guard !panel.closedOnPurpose else {
                linkLog.debug("panel closed meanwhile; left closed")
                return
            }
            // By now the icon is laid out: under it, if it's somewhere real;
            // shown again only if something else took it off screen.
            if panel.isVisible {
                panel.reanchor()
            } else if panel.isShown {
                panel.showAgain(holding: 1.5)
            }
        }
    }

    /// A menu bar app lives on with no window open. SwiftUI otherwise answers
    /// yes here (Settings is its only window scene), so Mo hiding for a moment
    /// after a click, with Settings closed, quit the whole app.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }

    func applicationWillTerminate(_ notification: Notification) {
        WelcomeWindow.appIsTerminating = true
        dndWakeTimer?.invalidate()
        dndWakeTimer = nil
        events?.stop()
        workspaceObservers.forEach { NSWorkspace.shared.notificationCenter.removeObserver($0) }
        workspaceObservers.removeAll()
        if let defaultsObserver {
            NotificationCenter.default.removeObserver(defaultsObserver)
            self.defaultsObserver = nil
        }
        if let singleInstanceObserver {
            DistributedNotificationCenter.default().removeObserver(singleInstanceObserver)
            self.singleInstanceObserver = nil
        }
        if !duplicateInstance {
            SlackPresenceMonitor.shared.stop()
        }
    }

    /// True whenever notifications or desktop pet Mo can surface background events while the panel is closed.
    private func backgroundAlertsActive() -> Bool {
        guard !PetController.doNotDisturb() else { return false }
        if PetController.enabled() { return true }
        let toggles = AlertToggles(defaults: .standard)
        return AlertKind.allCases.contains { toggles.isOn($0) }
    }

    /// Syncs `EventFeed`'s background-alert gate and arms a one-shot timer when
    /// Do Not Disturb is active so streaming resumes automatically on expiry.
    private func syncBackgroundAlerts() {
        events?.setBackgroundAlertsActive(backgroundAlertsActive())
        scheduleDNDWakeIfNeeded()
    }

    private func scheduleDNDWakeIfNeeded() {
        dndWakeTimer?.invalidate()
        dndWakeTimer = nil
        let until = UserDefaults.standard.double(forKey: PetController.doNotDisturbKey)
        let remaining = until - Date().timeIntervalSince1970
        guard remaining > 0, remaining.isFinite else { return }
        let timer = Timer(timeInterval: remaining + 0.25, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.dndWakeTimer = nil
                self.syncBackgroundAlerts()
            }
        }
        timer.tolerance = min(0.5, max(0.05, remaining * 0.01))
        RunLoop.main.add(timer, forMode: .common)
        dndWakeTimer = timer
    }

    /// Where an alert would go right now (A23).
    private func alertContext() -> AlertContext {
        AlertContext(
            mode: AlertMode(defaults: .standard),
            petEnabled: PetController.enabled(),
            petVisible: pet?.isVisibleToYou ?? false,
            panelOpen: panel?.isShown ?? false,
            doNotDisturb: PetController.doNotDisturb()
        )
    }

    /// A newer cc-moss turned up (F38): Mo says so once per version, by the
    /// rules every bubble follows. When Mo can't tell now, a later check
    /// tries again; the panel's bar says it meanwhile.
    private func tellUpdate(_ info: UpdateInfo) {
        guard let pet,
              let version = UpdateTips.bubble(app: model.version, info: info, checksOn: model.updateChecksOn,
                                              bubbled: model.tipsMemory.bubbled),
              UpdateTips.moTells(in: alertContext()) else { return }
        model.tipsMemory.bubbled = version
        // Ids far below every event's, the questions' and Moss's replies'.
        pet.take(UpdateTips.alert(version: version, id: Int.min / 2 + Int(Date().timeIntervalSince1970), at: Date()))
    }

    private func startAlerts() {
        let notifier = SystemNotifier.available ? SystemNotifier() : nil
        notifier?.onAction = { [weak self] action, slot in
            guard let self else { return }
            AlertCenter.perform(action, slot: slot, model: self.model) { self.panel?.show() }
        }
        notifier?.onAsk = { [weak self] id in
            guard let self else { return }
            self.model.focusAsk(id)
            self.panel?.show()
        }
        let alerts = AlertCenter(model: model, notifier: notifier, context: { [weak self] in
            self?.alertContext() ?? AlertContext()
        }, toPet: { [weak self] alert in self?.pet?.take(alert) })
        model.onUpdateFound = { [weak self] info in self?.tellUpdate(info) }
        model.startUpdateChecks()
        let feed = EventFeed(model: model)
        feed.listen { [weak self] events in
            self?.model.providerBanner.take(events)
            self?.pet?.received(events)
            alerts.handle(events)
        }
        self.events = feed
        feed.setPanelShown(panel?.isShown ?? false)
        syncBackgroundAlerts()
        feed.start()
        model.onAsks = { alerts.handleAsks($0) }
        model.onMossReplies = { alerts.handleMossReplies($0) }
        let highlight = panel?.onVisibilityChange
        panel?.onVisibilityChange = { [weak self] shown in
            highlight?(shown)
            self?.model.panelShown = shown
            if shown {
                // Non-activating panel opens without `didBecomeActiveNotification`: recheck Accessibility here.
                HotKeyCenter.shared.recheckTrust()
            } else {
                alerts.panelClosed()
            }
            if let self {
                self.syncBackgroundAlerts()
                self.events?.setPanelShown(shown)
            }
        }
        let wsCenter = NSWorkspace.shared.notificationCenter
        workspaceObservers.append(wsCenter.addObserver(forName: NSWorkspace.willSleepNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.events?.pause() }
        })
        workspaceObservers.append(wsCenter.addObserver(forName: NSWorkspace.didWakeNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.syncBackgroundAlerts()
                self.events?.resume()
                SlackPresenceMonitor.shared.evaluateNow(forceWrite: true)
            }
        })
        defaultsObserver = NotificationCenter.default.addObserver(forName: UserDefaults.didChangeNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.syncBackgroundAlerts()
            }
        }
        self.alerts = alerts
        let startup = StartupReminder(model: model) { alerts.remindMissed($0) }
        startup.start()
        self.startup = startup
    }
}
