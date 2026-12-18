import AppKit
import MossKit
import SwiftUI

/// Dedicated standalone window for the Host-mode setup wizard (`560 × 656`,
/// unified with `SlackSetupWindow.size` so transitioning into Slack setup never
/// resizes or shifts the window).
@MainActor
enum HostModeSetupWindow {
    nonisolated static let size = CGSize(width: 560, height: 656)

    private static var window: NSWindow?
    private static var closeObserver: NSObjectProtocol?
    private static var onEnabledHandler: (@MainActor (_ preventSleep: Bool, _ autoRestoreOnBoot: Bool) -> Void)?

    static var currentWindow: NSWindow? { window }
    static var isShown: Bool { window != nil }

    static func show(
        model: AppModel,
        initialPreventSleep: Bool? = nil,
        initialAutoRestore: Bool? = nil,
        deferBackgroundService: Bool = false,
        onEnabled: @escaping @MainActor (_ preventSleep: Bool, _ autoRestoreOnBoot: Bool) -> Void = { _, _ in }
    ) {
        onEnabledHandler = onEnabled
        if window != nil {
            bringForward()
            return
        }

        PermissionWindowArranger.resetDockState()
        OnboardingResume(
            destination: WelcomeWindow.isShown ? .welcomeWithHostSetup : .hostSetupOnly,
            welcomeStep: WelcomeWindow.currentStep
        ).save(to: .standard)

        let targetScreen = NSScreen.screens.first(where: { $0.frame.contains(NSEvent.mouseLocation) }) ?? NSScreen.main
        let clampedHeight: CGFloat = targetScreen.map {
            CGFloat(PanelHeightSpec.clampedWindowHeight(
                nominal: Double(size.height),
                visibleHeight: Double($0.visibleFrame.height),
                margin: 48
            ))
        } ?? size.height
        let initialSize = CGSize(width: size.width, height: clampedHeight)
        let w = NSWindow(
            contentRect: NSRect(origin: .zero, size: initialSize),
            styleMask: [.titled, .closable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        w.titlebarAppearsTransparent = true
        w.titleVisibility = .hidden
        w.isReleasedWhenClosed = false
        w.isRestorable = false
        w.title = L.t("Turn On Host Mode", "开启主人模式")
        w.standardWindowButton(.miniaturizeButton)?.isHidden = true
        w.standardWindowButton(.zoomButton)?.isHidden = true

        let host = NSHostingView(
            rootView: HostModeSetupWindowContainer(
                model: model,
                initialPreventSleep: initialPreventSleep,
                initialAutoRestore: initialAutoRestore,
                deferBackgroundService: deferBackgroundService,
                windowHeight: clampedHeight,
                onCancel: { close() },
                onEnabled: { sleepOn, restoreOn in
                    let callback = onEnabledHandler
                    onEnabledHandler = nil
                    callback?(sleepOn, restoreOn)
                    close()
                }
            )
            .followsLanguage()
        )
        host.safeAreaRegions = []
        host.sizingOptions = []
        w.contentView = host
        w.center()

        closeObserver = NotificationCenter.default.addObserver(
            forName: NSWindow.willCloseNotification,
            object: w,
            queue: .main
        ) { _ in
            MainActor.assumeIsolated {
                w.level = .normal
                if let observer = closeObserver {
                    NotificationCenter.default.removeObserver(observer)
                    closeObserver = nil
                }
                PermissionWindowArranger.resetDockState()
                if !WelcomeWindow.appIsTerminating {
                    if WelcomeWindow.isShown {
                        OnboardingResume(
                            destination: .welcome,
                            welcomeStep: WelcomeWindow.currentStep
                        ).save(to: .standard)
                    } else if !FirstRunLaunchGate.isLocked(.standard) {
                        OnboardingResume.clear(from: .standard)
                    }
                }
                window = nil
                onEnabledHandler = nil
            }
        }

        window = w
        bringForward()
    }

    static func bringForward() {
        guard let window else { return }
        NSApp.activate(ignoringOtherApps: true)
        window.makeKeyAndOrderFront(nil)
        window.orderFrontRegardless()
    }

    static func close() {
        window?.close()
    }
}

/// Hosts `HostModeSetupSheet` and transitions in-place to `SlackSetupWizardView`
/// inside the same single window when opened standalone from Settings › Moss.
private struct HostModeSetupWindowContainer: View {
    let model: AppModel
    var initialPreventSleep: Bool?
    var initialAutoRestore: Bool?
    var deferBackgroundService: Bool
    var windowHeight: CGFloat = HostModeSetupWindow.size.height
    var onCancel: () -> Void
    var onEnabled: (_ preventSleep: Bool, _ autoRestoreOnBoot: Bool) -> Void

    @State private var showingSlack = false
    @State private var slackInitialOwnerId: String?
    @State private var hostRefreshTick = 0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var pushTransition: AnyTransition {
        .calmPageSlide(forward: showingSlack, distance: 18, reduceMotion: reduceMotion)
    }

    var body: some View {
        ZStack {
            if showingSlack {
                SlackSetupWizardView(
                    model: model,
                    initialOwnerId: slackInitialOwnerId,
                    embeddedBreadcrumbTitle: L.t("Host Mode", "开启主人模式"),
                    canvasHeight: windowHeight,
                    hostWindowProvider: { HostModeSetupWindow.currentWindow },
                    onCancel: { returnToHostSetup() },
                    onReady: {
                        hostRefreshTick += 1
                        returnToHostSetup()
                    }
                )
                .frame(width: HostModeSetupWindow.size.width, height: windowHeight)
                .transition(pushTransition)
            } else {
                HostModeSetupSheet(
                    model: model,
                    initialPreventSleep: initialPreventSleep,
                    initialAutoRestore: initialAutoRestore,
                    standalone: true,
                    deferBackgroundService: deferBackgroundService,
                    refreshToken: hostRefreshTick,
                    hostWindowProvider: { HostModeSetupWindow.currentWindow },
                    onOpenSlack: { ownerId in
                        slackInitialOwnerId = ownerId
                        if reduceMotion {
                            showingSlack = true
                        } else {
                            withAnimation(.easeOut(duration: 0.24)) {
                                showingSlack = true
                            }
                        }
                    },
                    onCancel: onCancel,
                    onEnabled: onEnabled
                )
                .frame(width: HostModeSetupWindow.size.width, height: windowHeight)
                .transition(pushTransition)
            }
        }
        .clipped()
        .frame(width: HostModeSetupWindow.size.width, height: windowHeight)
    }

    private func returnToHostSetup() {
        HostModeSetupWindow.currentWindow?.level = .normal
        if reduceMotion {
            showingSlack = false
        } else {
            withAnimation(.easeOut(duration: 0.24)) {
                showingSlack = false
            }
        }
    }
}

/// Focused Host-mode readiness view: a calm 4-item readiness summary paired with
/// a single progressive Active Stage card (Full Disk Access drag theatre → Slack
/// setup → Always-On confirmation), eliminating visual clutter and competing CTAs.
struct HostModeSetupSheet: View {
    let model: AppModel
    var initialPreventSleep: Bool? = nil
    var initialAutoRestore: Bool? = nil
    var standalone: Bool = false
    /// True during first-run onboarding when the background daemon stays stopped
    /// until onboarding finishes.
    var deferBackgroundService: Bool = false
    /// When embedded inside `WelcomeWindow`, shows a Raycast-style top back
    /// breadcrumb (`← Welcome › Turn On Host Mode`).
    var embeddedBreadcrumbTitle: String? = nil
    /// When true (embedded inside the 960×640 Welcome canvas), renders a
    /// balanced 2-column Raycast split (left artwork + readiness rail, right
    /// active action workspace) instead of a narrow centered single column.
    var wideCanvas: Bool = false
    /// External tick bumped when returning from an in-place Slack subflow.
    var refreshToken: Int = 0
    /// Resolves the hosting window so Full Disk Access snapping aligns the
    /// single active window beside System Settings.
    var hostWindowProvider: @MainActor () -> NSWindow? = { HostModeSetupWindow.currentWindow }
    /// In-place Slack subflow trigger (avoids stacking a separate window).
    var onOpenSlack: ((_ initialOwnerId: String?) -> Void)? = nil
    /// Canned readiness, Full Disk Access, and Slack state for off-screen screenshots.
    var demoReadiness: HostReadiness? = nil
    var demoFullDiskAccess: Grant? = nil
    var demoSlackStatus: SlackStatus? = nil
    var demoSlackOwnerUserId: String? = nil
    var fdaDragOverride: PermissionDragTarget? = nil
    var onCancel: (() -> Void)? = nil
    /// Called once Host mode and optional always-on toggles have been saved successfully.
    var onEnabled: (_ preventSleep: Bool, _ autoRestoreOnBoot: Bool) -> Void = { _, _ in }

    @State private var readiness: HostReadiness?
    @State private var liveFullDiskAccess: Grant = .unknown
    @State private var slackStatus: SlackStatus?
    @State private var slackOwnerUserId: String?
    @State private var daemonRunningFallback: Bool?
    @State private var installedAgentsFallback: [AgentKind]?
    @State private var hasLoaded = false
    @State private var refreshGeneration: UInt64 = 0
    @State private var appActive = NSApp.isActive
    @State private var pollTrigger = 0
    @State private var legacyFallbackLoaded = false

    @State private var preventSleep = false
    @State private var autoRestoreOnBoot = false
    @State private var flagsInitialized = false
    @State private var showAlwaysOnOptions = false

    @State private var startingDaemon = false
    @State private var applying = false
    @State private var copiedPower = false
    @State private var copyResetTask: Task<Void, Never>?
    @State private var problem: String?

    @Environment(\.colorScheme) private var scheme
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.demoPermissionDragTargets) private var demoDragTargets

    private var dockState: PermissionDockState { PermissionDockState.shared }

    init(
        model: AppModel,
        initialPreventSleep: Bool? = nil,
        initialAutoRestore: Bool? = nil,
        standalone: Bool = false,
        deferBackgroundService: Bool = false,
        embeddedBreadcrumbTitle: String? = nil,
        wideCanvas: Bool = false,
        refreshToken: Int = 0,
        hostWindowProvider: @escaping @MainActor () -> NSWindow? = { HostModeSetupWindow.currentWindow },
        onOpenSlack: ((_ initialOwnerId: String?) -> Void)? = nil,
        demoReadiness: HostReadiness? = nil,
        demoFullDiskAccess: Grant? = nil,
        demoSlackStatus: SlackStatus? = nil,
        demoSlackOwnerUserId: String? = nil,
        fdaDragOverride: PermissionDragTarget? = nil,
        onCancel: (() -> Void)? = nil,
        onEnabled: @escaping (_ preventSleep: Bool, _ autoRestoreOnBoot: Bool) -> Void = { _, _ in }
    ) {
        self.model = model
        self.initialPreventSleep = initialPreventSleep
        self.initialAutoRestore = initialAutoRestore
        self.standalone = standalone
        self.deferBackgroundService = deferBackgroundService
        self.embeddedBreadcrumbTitle = embeddedBreadcrumbTitle
        self.wideCanvas = wideCanvas
        self.refreshToken = refreshToken
        self.hostWindowProvider = hostWindowProvider
        self.onOpenSlack = onOpenSlack
        self.demoReadiness = demoReadiness
        self.demoFullDiskAccess = demoFullDiskAccess
        self.demoSlackStatus = demoSlackStatus
        self.demoSlackOwnerUserId = demoSlackOwnerUserId
        self.fdaDragOverride = fdaDragOverride
        self.onCancel = onCancel
        self.onEnabled = onEnabled
        let isDemo = demoReadiness != nil || demoFullDiskAccess != nil || demoSlackStatus != nil
        _readiness = State(initialValue: demoReadiness)
        _liveFullDiskAccess = State(initialValue: demoFullDiskAccess ?? .unknown)
        _slackStatus = State(initialValue: demoSlackStatus)
        _slackOwnerUserId = State(initialValue: demoSlackOwnerUserId)
        _hasLoaded = State(initialValue: isDemo)
        if let initialPreventSleep { _preventSleep = State(initialValue: initialPreventSleep) }
        if let initialAutoRestore { _autoRestoreOnBoot = State(initialValue: initialAutoRestore) }
        if isDemo { _flagsInitialized = State(initialValue: true) }
    }

    private var isDemo: Bool {
        demoReadiness != nil || demoFullDiskAccess != nil || demoSlackStatus != nil
    }

    private var fdaDragTarget: PermissionDragTarget? {
        let target = fdaDragOverride
            ?? demoDragTargets[.fullDiskAccess]
            ?? PermissionDragCache.resolve(
                for: .fullDiskAccess,
                bundleURL: Bundle.main.bundleURL,
                cliPath: model.cliPath ?? model.client?.executable
            )
        return target.isDraggable ? target : nil
    }

    private var gate: HostModeGate {
        HostModeGate.evaluate(
            readiness: readiness,
            liveFullDiskAccess: liveFullDiskAccess,
            daemonRunning: daemonRunningFallback,
            installedAgents: installedAgentsFallback,
            slackStatus: slackStatus,
            slackOwnerUserId: slackOwnerUserId,
            deferBackgroundService: deferBackgroundService
        )
    }

    private var satisfiedCount: Int {
        gate.requirements.filter(\.satisfied).count
    }

    /// The single highest-priority unfinished prerequisite shown in the focused Active Stage.
    private var activeRequirement: HostModeGate.Requirement? {
        guard hasLoaded else { return nil }
        let priority: [HostModeGate.RequirementID] = [
            .codingAssistant,
            .backgroundService,
            .fullDiskAccess,
            .slackConnected,
        ]
        for id in priority {
            if let req = gate.requirements.first(where: { $0.id == id && !$0.satisfied }) {
                return req
            }
        }
        return nil
    }

    private var canEnable: Bool {
        hasLoaded && gate.isReady
    }

    var body: some View {
        Group {
            if wideCanvas {
                wideBody
            } else {
                compactBody
            }
        }
        .focusEffectDisabled()
        .tooltipLayer()
        .onAppear {
            if !flagsInitialized {
                if let initialPreventSleep { preventSleep = initialPreventSleep }
                if let initialAutoRestore { autoRestoreOnBoot = initialAutoRestore }
            }
        }
        .task(id: pollTrigger) {
            guard !isDemo else { return }
            while !Task.isCancelled {
                await refresh()
                guard !Task.isCancelled else { break }
                guard let interval = HostSetupPollPolicy.interval(
                    hasLoaded: hasLoaded,
                    gateReady: gate.isReady,
                    appActive: appActive
                ) else {
                    break
                }
                do {
                    try await Task.sleep(for: .seconds(interval))
                } catch {
                    break
                }
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            appActive = true
            guard !isDemo else { return }
            pollTrigger += 1
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didResignActiveNotification)) { _ in
            appActive = false
        }
        .onChange(of: refreshToken) { _, _ in
            guard !isDemo else { return }
            pollTrigger += 1
        }
        .onDisappear {
            copyResetTask?.cancel()
        }
    }

    private var compactBody: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let breadcrumb = embeddedBreadcrumbTitle {
                embeddedNavBar(parentTitle: breadcrumb)
                    .padding(.top, 30)
                    .padding(.horizontal, 20)
                    .padding(.bottom, 10)
            }

            header
                .padding(.top, embeddedBreadcrumbTitle == nil ? (standalone ? 30 : 20) : 2)
                .padding(.horizontal, 20)
                .padding(.bottom, 12)

            readinessProgressRail
                .padding(.horizontal, 20)
                .padding(.bottom, 12)

            Rectangle()
                .fill(Theme.hairline(scheme))
                .frame(height: 1)

            Group {
                if isDemo && !standalone {
                    contentStack
                } else {
                    ScrollView(.vertical) {
                        contentStack
                    }
                    .scrollIndicators(.automatic)
                    .scrollBounceBehavior(.basedOnSize)
                }
            }

            Rectangle()
                .fill(Theme.hairline(scheme))
                .frame(height: 1)

            footer
                .padding(.horizontal, 20)
                .padding(.vertical, 14)
        }
        .frame(width: HostModeSetupWindow.size.width)
        .frame(maxHeight: standalone ? .infinity : nil)
        .background(standalone ? Theme.surface(scheme).opacity(1) : Color.clear)
    }

    /// Balanced 2-column Raycast split for the 960×640 Welcome canvas:
    /// Left 344px visual showcase rail (3D workstation + readiness checklist),
    /// Right ~568px elevated glass action workspace + docked footer.
    private var wideBody: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 10) {
                if let breadcrumb = embeddedBreadcrumbTitle {
                    embeddedNavBar(parentTitle: breadcrumb)
                }
                Spacer(minLength: 8)
                progressPill
            }
            .padding(.leading, 76)
            .padding(.trailing, 18)
            .frame(height: 44)

            HStack(spacing: 16) {
                WelcomeEmbeddedShowcaseRail(
                    artwork: .hostMac,
                    glowColor: Theme.brand,
                    badge: L.t("24/7 Host Mode", "24/7 主人模式"),
                    title: L.t("Turn On Host Mode", "开启主人模式"),
                    subtitle: L.t(
                        "Finish each prerequisite so this Mac stays reachable and runs tasks remotely via Slack.",
                        "完成以下必要检查，让这台 Mac 通过 Slack 全天候待命。"
                    )
                ) {
                    VStack(alignment: .leading, spacing: 10) {
                        readinessProgressRail
                        readinessSummaryCard
                    }
                }
                .frame(width: 344)
                .frame(maxHeight: .infinity)

                WelcomeGlassStageCard(accent: gate.isReady ? Color.green : Theme.brand, cornerRadius: 20) {
                    VStack(alignment: .leading, spacing: 0) {
                        ScrollView(.vertical) {
                            VStack(alignment: .leading, spacing: 14) {
                                if !hasLoaded {
                                    loadingStageCard
                                } else if let current = activeRequirement {
                                    activeStageCard(for: current)
                                        .compositingGroup()
                                        .transition(.opacity)
                                    if current.id != .slackConnected, let connectedSlackIdentityStrip {
                                        connectedSlackIdentityStrip
                                    }
                                } else {
                                    readyStageCard
                                        .compositingGroup()
                                        .transition(.opacity)
                                }

                                if !hasLoaded || activeRequirement != nil {
                                    alwaysOnDisclosure
                                } else {
                                    alwaysOnSection
                                }

                                if let problem {
                                    Text(problem)
                                        .font(.system(size: Theme.FontSize.caption))
                                        .foregroundStyle(Theme.amberText(scheme))
                                        .fixedSize(horizontal: false, vertical: true)
                                }
                            }
                            .padding(20)
                            .frame(width: WelcomeView.size.width - 32 - 344 - 16, alignment: .leading)
                            .animation(reduceMotion ? nil : .easeOut(duration: 0.2), value: activeRequirement?.id)
                        }
                        .scrollIndicators(.automatic)
                        .scrollBounceBehavior(.basedOnSize)

                        Rectangle()
                            .fill(Theme.hairline(scheme))
                            .frame(height: 1)

                        footer
                            .padding(.horizontal, 20)
                            .padding(.vertical, 14)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 14)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    // MARK: - Content Stack (Explicit Width Prevents Right-Edge Clipping in ScrollView)

    private var contentStack: some View {
        VStack(alignment: .leading, spacing: 14) {
            readinessSummaryCard

            if !hasLoaded {
                loadingStageCard
            } else if let current = activeRequirement {
                activeStageCard(for: current)
                    .compositingGroup()
                    .transition(.opacity)
                if current.id != .slackConnected, let connectedSlackIdentityStrip {
                    connectedSlackIdentityStrip
                }
            } else {
                readyStageCard
                    .compositingGroup()
                    .transition(.opacity)
            }

            if !hasLoaded || activeRequirement != nil {
                alwaysOnDisclosure
            } else {
                alwaysOnSection
            }

            if let problem {
                Text(problem)
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(Theme.amberText(scheme))
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 16)
        // Explicit width equal to the compact window width guarantees ScrollView
        // never widens contentStack past the viewport and clips trailing text.
        .frame(width: HostModeSetupWindow.size.width, alignment: .leading)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.2), value: activeRequirement?.id)
    }

    // MARK: - Embedded Raycast Breadcrumb & Progress Rail

    private func embeddedNavBar(parentTitle: String) -> some View {
        HStack(spacing: 6) {
            Button {
                closeSelf()
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "chevron.left")
                        .font(.system(size: 10.5, weight: .semibold))
                    Text(parentTitle)
                        .font(.system(size: 12, weight: .medium))
                }
                .foregroundStyle(.secondary)
                .padding(.horizontal, 7)
                .padding(.vertical, 4)
                .background(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .fill(Color.primary.opacity(scheme == .dark ? 0.06 : 0.045))
                )
                .contentShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            }
            .buttonStyle(PressStyle())
            .focusable(false)
            .handCursor()

            Image(systemName: "chevron.right")
                .font(.system(size: 9.5, weight: .semibold))
                .foregroundStyle(.tertiary)

            Text(L.t("Turn On Host Mode", "开启主人模式"))
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(.primary)

            Spacer(minLength: 0)
        }
    }

    private var readinessProgressRail: some View {
        let items = gate.requirements
        let currentID = activeRequirement?.id
        return HStack(spacing: 5) {
            ForEach(items) { req in
                let fill: Color = if !hasLoaded {
                    Color.primary.opacity(scheme == .dark ? 0.12 : 0.09)
                } else if req.satisfied {
                    Theme.okText(scheme)
                } else if req.id == currentID {
                    Theme.brand
                } else {
                    Color.primary.opacity(scheme == .dark ? 0.12 : 0.09)
                }
                Capsule()
                    .fill(fill)
                    .frame(height: 3.5)
            }
        }
        .animation(reduceMotion ? nil : .spring(response: 0.35, dampingFraction: 0.85), value: satisfiedCount)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.2), value: currentID)
    }

    // MARK: - Header

    private var header: some View {
        HStack(alignment: .center, spacing: 12) {
            ZStack {
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .fill(MossModeTone.hostFill(scheme))
                Image(systemName: "macmini.fill")
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(MossModeTone.hostInk(scheme))
            }
            .frame(width: 32, height: 32)
            .overlay(
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .strokeBorder(MossModeTone.hostBorder(scheme), lineWidth: 0.5)
            )
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 2) {
                Text(L.t("Turn On Host Mode", "开启主人模式"))
                    .font(.system(size: 15, weight: .semibold))
                Text(L.t("Complete each check below so this Mac is ready.",
                         "按步骤完成检查，确认这台 Mac 已就绪。"))
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }

            Spacer(minLength: 8)

            progressPill
        }
    }

    private var progressPill: some View {
        let total = gate.requirements.count
        let text: String = if !hasLoaded {
            L.t("Checking…", "检查中…")
        } else if gate.isReady {
            L.t("All ready", "全部就绪")
        } else {
            "\(satisfiedCount)/\(total)"
        }
        let pillColor: Color = (!hasLoaded)
            ? .secondary
            : (gate.isReady ? Theme.okText(scheme) : Theme.brand)

        return HStack(spacing: 5) {
            if !hasLoaded {
                ProgressView().controlSize(.mini)
            } else {
                Circle()
                    .fill(pillColor)
                    .frame(width: 6, height: 6)
            }
            Text(text)
                .font(.system(size: Theme.FontSize.caption, weight: .semibold))
                .monospacedDigit()
                .foregroundStyle(pillColor)
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 4)
        .background(Capsule().fill(pillColor.opacity(scheme == .dark ? 0.16 : 0.10)))
        .fixedSize()
    }

    // MARK: - 1. Quiet Compact Readiness Strip (4 Crisp 1-Line Rows)

    private var readinessSummaryCard: some View {
        let items = gate.requirements
        let currentID = activeRequirement?.id

        return VStack(spacing: 0) {
            ForEach(Array(items.enumerated()), id: \.element.id) { index, req in
                let isCurrent = req.id == currentID
                HStack(spacing: 10) {
                    statusIcon(for: req, isCurrent: isCurrent)
                        .frame(width: 16, height: 16)

                    Text(req.title)
                        .font(.system(size: 12.5, weight: isCurrent ? .semibold : .medium))
                        .foregroundStyle(req.satisfied ? AnyShapeStyle(.secondary) : AnyShapeStyle(.primary))
                        .lineLimit(1)

                    Spacer(minLength: 8)

                    if hasLoaded, req.id == .slackConnected, let status = slackStatus, status.connected {
                        HStack(spacing: 5) {
                            SlackAvatarImage(
                                path: status.botAvatarPath,
                                name: status.botDisplayName ?? status.botName ?? status.workspaceName ?? "Slack",
                                size: 16,
                                showSlackBadge: false
                            )
                            Text(req.statusText)
                                .font(.system(size: Theme.FontSize.caption, weight: isCurrent ? .medium : .regular))
                                .foregroundStyle(statusTextColor(for: req, isCurrent: isCurrent))
                                .lineLimit(1)
                                .truncationMode(.tail)
                        }
                    } else {
                        Text(hasLoaded ? req.statusText : L.t("Checking…", "检查中…"))
                            .font(.system(size: Theme.FontSize.caption, weight: isCurrent ? .medium : .regular))
                            .foregroundStyle(statusTextColor(for: req, isCurrent: isCurrent))
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .frame(minHeight: 42)
                .background(isCurrent ? Theme.brand.opacity(scheme == .dark ? 0.08 : 0.05) : .clear)

                if index < items.count - 1 {
                    Rectangle()
                        .fill(Color.primary.opacity(0.05))
                        .frame(height: 1)
                        .padding(.horizontal, 12)
                }
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 11, style: .continuous))
        .background(
            RoundedRectangle(cornerRadius: 11, style: .continuous)
                .fill(Color.primary.opacity(scheme == .dark ? 0.045 : 0.028))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 11, style: .continuous)
                .strokeBorder(Theme.hairline(scheme), lineWidth: 0.75)
        )
    }

    @ViewBuilder
    private func statusIcon(for req: HostModeGate.Requirement, isCurrent: Bool) -> some View {
        if !hasLoaded {
            ProgressView().controlSize(.mini)
        } else if req.satisfied {
            Image(systemName: "checkmark.circle.fill")
                .font(.system(size: 13.5, weight: .semibold))
                .foregroundStyle(Theme.okText(scheme))
        } else if isCurrent {
            Circle()
                .fill(Theme.brand)
                .frame(width: 8, height: 8)
                .overlay(
                    Circle()
                        .strokeBorder(Theme.brand.opacity(0.32), lineWidth: 3)
                        .frame(width: 14, height: 14)
                )
        } else {
            Image(systemName: "circle")
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(.tertiary)
        }
    }

    private func statusTextColor(for req: HostModeGate.Requirement, isCurrent: Bool) -> Color {
        if !hasLoaded { return .secondary }
        if req.satisfied { return .secondary }
        if isCurrent { return Theme.brand }
        return .secondary
    }

    // MARK: - 2. Single Focused Active Stage Card

    private var loadingStageCard: some View {
        HStack(spacing: 10) {
            ProgressView().controlSize(.small)
            Text(L.t("Checking this Mac's readiness…", "正在检查这台 Mac 的就绪状态…"))
                .font(.system(size: 12.5))
                .foregroundStyle(.secondary)
            Spacer(minLength: 0)
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(stageCardBackground)
        .overlay(stageCardBorder)
    }

    @ViewBuilder
    private func activeStageCard(for req: HostModeGate.Requirement) -> some View {
        switch req.id {
        case .fullDiskAccess:
            fdaActiveStage(req)
        case .slackConnected:
            slackActiveStage(req)
        case .backgroundService:
            daemonActiveStage(req)
        case .codingAssistant:
            assistantActiveStage(req)
        }
    }

    private func fdaActiveStage(_ req: HostModeGate.Requirement) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .top, spacing: 8) {
                VStack(alignment: .leading, spacing: 3) {
                    Text(L.t("Allow Full Disk Access", "授权完全磁盘访问权限"))
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(.primary)
                    Text(req.reason ?? L.t(
                        "Lets Moss reach Documents and Desktop without system popups.",
                        "让 Moss 顺畅访问文稿和桌面，不卡系统弹窗。"
                    ))
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
            }

            if let target = fdaDragTarget {
                DraggablePermissionTargetView(
                    target: target,
                    style: .hero,
                    dockSide: dockState.side,
                    settingsAdjacent: dockState.settingsAdjacent
                )
            }

            HStack(spacing: 10) {
                if dockState.settingsAdjacent {
                    HStack(spacing: 6) {
                        ProgressView().controlSize(.mini)
                        Text(L.t("Waiting for switch…", "等待打开开关，允许后自动继续…"))
                            .font(.system(size: Theme.FontSize.caption, weight: .medium))
                            .foregroundStyle(Theme.brand)
                            .lineLimit(1)
                    }
                    Spacer(minLength: 6)
                    SoftButton(title: L.t("Align Again", "重新并排"), icon: Icons.open) {
                        openFullDiskAccessBeside()
                    }
                } else {
                    SoftButton(
                        title: L.t("Open System Settings", "打开系统设置"),
                        icon: Icons.open,
                        prominent: true
                    ) {
                        openFullDiskAccessBeside()
                    }
                    Text(L.t("Snaps right beside System Settings.", "会自动贴边并排，拖入更顺手。"))
                        .font(.system(size: Theme.FontSize.caption))
                        .foregroundStyle(Theme.caption)
                        .lineLimit(1)
                    Spacer(minLength: 0)
                }
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(stageCardBackground)
        .overlay(stageCardBorder)
    }

    private func slackActiveStage(_ req: HostModeGate.Requirement) -> some View {
        let locked = slackStatus?.keychainLocked == true
        let needsOwnerOnly = slackStatus?.connected == true && !locked

        return VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .center, spacing: 12) {
                if needsOwnerOnly, let status = slackStatus {
                    SlackAvatarImage(
                        path: status.botAvatarPath,
                        name: status.botDisplayName ?? status.botName ?? status.workspaceName ?? "Slack",
                        size: 36,
                        showSlackBadge: true
                    )
                } else {
                    BrandTile(.slack, size: 36)
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text(
                        locked
                            ? L.t("Unlock Login Keychain", "解锁登录钥匙串")
                            : (needsOwnerOnly
                                ? L.t("Bind Your Slack Owner ID", "绑定你的 Slack Owner")
                                : L.t("Connect Slack", "连接 Slack"))
                    )
                    .font(.system(size: 13.5, weight: .semibold))
                    .foregroundStyle(.primary)

                    if needsOwnerOnly, let status = slackStatus {
                        Text(slackBotSummary(status))
                            .font(.system(size: Theme.FontSize.caption, weight: .medium))
                            .foregroundStyle(Theme.okText(scheme))
                            .lineLimit(1)
                    }

                    Text(req.reason ?? L.t(
                        "Host mode talks to you and asks for approvals in Slack.",
                        "主人模式通过 Slack 与你沟通和审批，3 步就能完成连接。"
                    ))
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
            }

            HStack(spacing: 10) {
                if locked {
                    SoftButton(title: L.t("Refresh", "刷新状态"), icon: Icons.refresh, prominent: true) {
                        if !isDemo { pollTrigger += 1 }
                    }
                } else {
                    SoftButton(
                        title: needsOwnerOnly
                            ? L.t("Open Slack Setup", "去绑定 Owner")
                            : L.t("Open Slack Setup Wizard", "打开 Slack 连接向导"),
                        icon: "link",
                        prominent: true
                    ) {
                        guard !isDemo else { return }
                        let initialOwner = slackOwnerUserId ?? slackStatus?.ownerUserId
                        if let onOpenSlack {
                            onOpenSlack(initialOwner)
                        } else {
                            SlackSetupWindow.show(
                                model: model,
                                initialOwnerId: initialOwner
                            ) {
                                pollTrigger += 1
                                bringHostWindowForward()
                            }
                        }
                    }
                    .disabled(model.client == nil && !isDemo)
                }
                Spacer(minLength: 0)
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(stageCardBackground)
        .overlay(stageCardBorder)
    }

    private func daemonActiveStage(_ req: HostModeGate.Requirement) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
                Text(L.t("Start Background Service", "启动后台服务"))
                    .font(.system(size: 13.5, weight: .semibold))
                Text(req.reason ?? L.t(
                    "Keeps Moss and your sessions alive in the background.",
                    "在后台替你守着 Moss 和会话。"
                ))
                .font(.system(size: Theme.FontSize.caption))
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            }

            HStack {
                if startingDaemon {
                    ProgressView().controlSize(.small)
                } else {
                    SoftButton(title: L.t("Start Service", "启动后台服务"), icon: "play.fill", prominent: true) {
                        startDaemon()
                    }
                    .disabled(model.client == nil)
                }
                Spacer(minLength: 0)
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(stageCardBackground)
        .overlay(stageCardBorder)
    }

    private func assistantActiveStage(_ req: HostModeGate.Requirement) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(L.t("Install a Coding Assistant", "安装编码助手"))
                .font(.system(size: 13.5, weight: .semibold))
            Text(req.reason ?? L.t(
                "Install Claude Code or Antigravity first.",
                "先安装 Claude Code 或 Antigravity。"
            ))
            .font(.system(size: Theme.FontSize.caption))
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(stageCardBackground)
        .overlay(stageCardBorder)
    }

    private var readyStageCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 11) {
                Image(systemName: "checkmark.seal.fill")
                    .font(.system(size: 18, weight: .semibold))
                    .foregroundStyle(Theme.okText(scheme))
                VStack(alignment: .leading, spacing: 2) {
                    Text(L.t("Ready for Host Mode", "这台 Mac 已就绪"))
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(Theme.okText(scheme))
                    Text(deferBackgroundService && readiness?.check("daemon_launchd")?.status != .ok
                         ? L.t("All checks passed. The background service will start once onboarding finishes.",
                               "检查全部通过，后台服务将在完成引导后自动启动。")
                         : L.t("All four checks passed. Review always-on options below and turn it on.",
                               "四项检查全部通过。确认下方常开建议后即可开启。"))
                        .font(.system(size: Theme.FontSize.caption))
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
            }

            if let status = slackStatus, status.connected {
                Rectangle()
                    .fill(Color.green.opacity(scheme == .dark ? 0.22 : 0.16))
                    .frame(height: 1)
                    .padding(.vertical, 2)
                slackIdentityRow(status)
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: Theme.Radius.lg, style: .continuous)
                .fill(Color.green.opacity(scheme == .dark ? 0.14 : 0.08))
        )
        .overlay(
            RoundedRectangle(cornerRadius: Theme.Radius.lg, style: .continuous)
                .strokeBorder(wideCanvas ? Color.clear : Color.green.opacity(scheme == .dark ? 0.30 : 0.24), lineWidth: 1)
        )
    }

    private var connectedSlackIdentityStrip: AnyView? {
        guard let status = slackStatus, status.connected else { return nil }
        return AnyView(
            slackIdentityRow(status)
                .padding(.horizontal, 12)
                .padding(.vertical, 9)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(stageCardBackground)
                .overlay(stageCardBorder)
        )
    }

    private func slackIdentityRow(_ status: SlackStatus) -> some View {
        let botName = status.botDisplayName ?? status.botName ?? "Moss"
        let effectiveOwnerId = cleanedOwnerId(slackOwnerUserId) ?? status.ownerUserId
        let ownerLabel = friendlyOwnerLabel(status, fallbackId: effectiveOwnerId)

        return HStack(spacing: 10) {
            HStack(spacing: 7) {
                SlackAvatarImage(
                    path: status.botAvatarPath,
                    name: botName,
                    size: 22,
                    showSlackBadge: true
                )
                VStack(alignment: .leading, spacing: 1) {
                    Text(slackBotSummary(status))
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    Text(L.t("Slack connected", "Slack 已连接"))
                        .font(.system(size: Theme.FontSize.caption))
                        .foregroundStyle(Theme.okText(scheme))
                        .lineLimit(1)
                }
            }

            if let ownerLabel {
                Spacer(minLength: 6)
                HStack(spacing: 5) {
                    SlackAvatarImage(
                        path: status.ownerAvatarPath,
                        name: status.ownerDisplayName ?? status.ownerUsername ?? ownerLabel,
                        size: 18,
                        showSlackBadge: false
                    )
                    Text(ownerLabel)
                        .font(.system(size: Theme.FontSize.caption, weight: .medium))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
                .background(
                    Capsule().fill(Color.primary.opacity(scheme == .dark ? 0.08 : 0.05))
                )
            } else {
                Spacer(minLength: 0)
            }
        }
    }

    private func slackBotSummary(_ status: SlackStatus) -> String {
        let ws = status.workspaceName
        let bot = status.botDisplayName ?? status.botName.map { "@\($0)" }
        if let ws, let bot, !ws.isEmpty, !bot.isEmpty {
            return "\(ws) · \(bot)"
        }
        return ws ?? bot ?? "Slack"
    }

    private func cleanedOwnerId(_ raw: String?) -> String? {
        guard let trimmed = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else {
            return nil
        }
        return trimmed
    }

    private func friendlyOwnerLabel(_ status: SlackStatus, fallbackId: String?) -> String? {
        guard let effectiveId = fallbackId ?? status.ownerUserId else { return nil }
        let matchesStatus = effectiveId == status.ownerUserId
        if matchesStatus, let display = status.ownerDisplayName, !display.isEmpty {
            return display
        }
        if matchesStatus, let user = status.ownerUsername, !user.isEmpty {
            return user.hasPrefix("@") ? user : "@\(user)"
        }
        return effectiveId
    }

    // MARK: - 3. Optional Always-On Mac Section (Collapsed While Fixing Blockers)

    private var alwaysOnDisclosure: some View {
        VStack(alignment: .leading, spacing: 8) {
            Button {
                if reduceMotion {
                    showAlwaysOnOptions.toggle()
                } else {
                    withAnimation(.easeOut(duration: 0.16)) {
                        showAlwaysOnOptions.toggle()
                    }
                }
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 10, weight: .semibold))
                        .rotationEffect(.degrees(showAlwaysOnOptions ? 90 : 0))
                    Text(L.t("Always-on Mac options", "常开 Mac 可选项"))
                        .font(.system(size: Theme.FontSize.caption, weight: .medium))
                    Spacer(minLength: 0)
                }
                .foregroundStyle(.secondary)
                .padding(.horizontal, 4)
                .contentShape(Rectangle())
            }
            .buttonStyle(RowPressStyle())

            if showAlwaysOnOptions {
                alwaysOnSection
                    .compositingGroup()
                    .transition(.opacity)
            }
        }
    }

    private var alwaysOnSection: some View {
        VStack(spacing: 0) {
            optionalToggleRow(
                title: L.t("Keep Mac awake", "防止 Mac 休眠"),
                detail: L.t("Keeps this Mac awake while cc-moss runs.", "运行时不让电脑自动休眠。"),
                isOn: $preventSleep
            )
            Rectangle()
                .fill(Color.primary.opacity(0.06))
                .frame(height: 1)
                .padding(.horizontal, 12)
            optionalToggleRow(
                title: L.t("Auto-restore after restart", "重启后自动恢复会话"),
                detail: L.t("Great for always-on Mac minis; brings sessions back after restart.",
                            "适合常开 Mac mini，重启登录后自动找回会话。"),
                isOn: $autoRestoreOnBoot
            )
            if hasLoaded, !gate.advisories.isEmpty {
                ForEach(gate.advisories) { advisory in
                    Rectangle()
                        .fill(Color.primary.opacity(0.06))
                        .frame(height: 1)
                        .padding(.horizontal, 12)
                    advisoryRow(advisory)
                }
            }
        }
        .background(
            RoundedRectangle(cornerRadius: Theme.Radius.lg, style: .continuous)
                .fill(Color.primary.opacity(scheme == .dark ? 0.045 : 0.028))
        )
        .overlay(
            RoundedRectangle(cornerRadius: Theme.Radius.lg, style: .continuous)
                .strokeBorder(wideCanvas ? Color.clear : Theme.hairline(scheme), lineWidth: 0.75)
        )
    }

    private func optionalToggleRow(title: String, detail: String, isOn: Binding<Bool>) -> some View {
        HStack(alignment: .center, spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.system(size: 12.5, weight: .medium))
                Text(detail)
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(Theme.caption)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 8)
            Toggle("", isOn: isOn)
                .toggleStyle(.switch)
                .cursor(.pointingHand)
                .labelsHidden()
                .controlSize(.small)
                .disabled(applying)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .frame(minHeight: 44)
    }

    private func advisoryRow(_ advisory: HostModeGate.Advisory) -> some View {
        HStack(alignment: .center, spacing: 10) {
            Circle()
                .fill(Theme.amber.opacity(0.85))
                .frame(width: 6, height: 6)
            Text(advisory.text)
                .font(.system(size: Theme.FontSize.caption))
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            if let cmd = advisory.powerCommand, !cmd.isEmpty {
                SoftButton(
                    title: copiedPower ? L.t("Copied", "已复制") : L.t("Copy Command", "复制命令"),
                    icon: copiedPower ? Icons.copied : Icons.copy
                ) {
                    copyPowerCommand(cmd)
                }
                .tip(cmd)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .frame(minHeight: 42)
    }

    // MARK: - Footer

    private var footer: some View {
        HStack(spacing: 10) {
            HStack(spacing: 6) {
                if !hasLoaded {
                    ProgressView().controlSize(.mini)
                    Text(L.t("Checking…", "检查中…"))
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                } else {
                    Circle()
                        .fill(gate.isReady ? Theme.okText(scheme) : Theme.amber)
                        .frame(width: 7, height: 7)
                    Text(gate.footerSummary())
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(gate.isReady ? Theme.okText(scheme) : Theme.amberText(scheme))
                }
            }
            .lineLimit(1)

            Spacer(minLength: 8)

            SoftButton(
                title: embeddedBreadcrumbTitle != nil ? L.t("Back", "返回") : L.t("Cancel", "取消"),
                icon: embeddedBreadcrumbTitle != nil ? "chevron.left" : "xmark"
            ) {
                closeSelf()
            }
            .disabled(applying)

            if applying {
                ProgressView().controlSize(.small).padding(.horizontal, 14)
            } else {
                SoftButton(title: L.t("Turn On Host Mode", "开启主人模式"), icon: "checkmark", prominent: true) {
                    enableHostMode()
                }
                .disabled(!canEnable || applying)
            }
        }
    }

    private var stageCardBackground: some View {
        RoundedRectangle(cornerRadius: Theme.Radius.lg, style: .continuous)
            .fill(Color.primary.opacity(scheme == .dark ? 0.05 : 0.03))
    }

    private var stageCardBorder: some View {
        RoundedRectangle(cornerRadius: Theme.Radius.lg, style: .continuous)
            .strokeBorder(wideCanvas ? Color.clear : Theme.hairline(scheme), lineWidth: 0.75)
    }

    // MARK: - Live Probing & Actions

    private func openFullDiskAccessBeside() {
        guard !isDemo else { return }
        // Refresh checkpoint right before opening Full Disk Access so macOS's
        // "Quit & Reopen" dialog reliably resumes this exact setup view.
        OnboardingResume(
            destination: WelcomeWindow.isShown ? .welcomeWithHostSetup : .hostSetupOnly,
            welcomeStep: WelcomeWindow.currentStep
        ).save(to: .standard)
        PermissionWindowArranger.openSettingsBesideCurrentWindow(
            url: Opener.fullDiskAccessSettings,
            preferredWindow: hostWindowProvider()
        )
    }

    private func bringHostWindowForward() {
        guard let win = hostWindowProvider() else { return }
        NSApp.activate(ignoringOtherApps: true)
        win.makeKeyAndOrderFront(nil)
        win.orderFrontRegardless()
    }

    private func refresh() async {
        refreshGeneration &+= 1
        let gen = refreshGeneration

        let client = model.client

        var freshReadiness: HostReadiness?
        var freshSlackStatus: SlackStatus?
        var freshSlackOwner: String?
        if let client {
            async let slackStatusTask: SlackStatus? = try? client.slackStatus()
            async let slackOwnerTask: String? = try? client.config(SlackConfigSnapshot.ownerUserIdKey)
            do {
                freshReadiness = try await client.hostCheck()
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled, gen == refreshGeneration else { return }
                freshReadiness = nil
            }
            freshSlackStatus = await slackStatusTask
            freshSlackOwner = await slackOwnerTask
        }
        guard !Task.isCancelled, gen == refreshGeneration else { return }

        guard let fda = await FullDiskAccess.probeEffective(readiness: freshReadiness),
              !Task.isCancelled, gen == refreshGeneration else { return }
        let previouslyDenied = liveFullDiskAccess != .allowed
        liveFullDiskAccess = fda.grant
        PermissionCenter.shared.syncFullDiskAccess(fda.grant)
        if previouslyDenied && fda.grant == .allowed {
            PermissionWindowArranger.resetDockState()
            bringHostWindowForward()
        }
        readiness = freshReadiness
        slackStatus = freshSlackStatus
        slackOwnerUserId = freshSlackOwner

        if let freshReadiness {
            if !flagsInitialized {
                preventSleep = initialPreventSleep ?? freshReadiness.preventSleep
                autoRestoreOnBoot = initialAutoRestore ?? freshReadiness.autoRestoreOnBoot
                flagsInitialized = true
            }
        } else if let client {
            if !legacyFallbackLoaded {
                async let daemon = try? client.daemonStatus()
                async let install = try? client.installPlan()
                async let sleepRaw = try? client.config(HostReadiness.preventSleepKey)
                async let restoreRaw = try? client.config(HostReadiness.autoRestoreOnBootKey)

                let daemonVal = await daemon
                let installVal = await install
                let sleepVal = await sleepRaw
                let restoreVal = await restoreRaw
                guard !Task.isCancelled, gen == refreshGeneration else { return }

                daemonRunningFallback = daemonVal?.running
                if let plan = installVal {
                    var found: [AgentKind] = []
                    if plan.hasClaude { found.append(.claude) }
                    if plan.hasAgy { found.append(.agy) }
                    installedAgentsFallback = found
                    legacyFallbackLoaded = true
                }
                if !flagsInitialized,
                   installVal != nil || sleepVal != nil || restoreVal != nil
                    || initialPreventSleep != nil || initialAutoRestore != nil {
                    preventSleep = initialPreventSleep ?? HostReadiness.boolValue(sleepVal, default: false)
                    autoRestoreOnBoot = initialAutoRestore ?? HostReadiness.boolValue(restoreVal, default: false)
                    flagsInitialized = true
                }
            } else {
                let daemonVal = try? await client.daemonStatus()
                guard !Task.isCancelled, gen == refreshGeneration else { return }
                daemonRunningFallback = daemonVal?.running
            }
        }

        hasLoaded = true
    }

    private func startDaemon() {
        guard let client = model.client, !startingDaemon else { return }
        startingDaemon = true
        problem = nil
        Task {
            do {
                try await client.startDaemon()
                problem = nil
            } catch {
                problem = L.t("Couldn't start the background service: \(AppModel.describe(error))",
                              "没能启动后台服务：\(AppModel.describe(error))")
            }
            startingDaemon = false
            await refresh()
        }
    }

    private func enableHostMode() {
        guard canEnable, !applying, let client = model.client else { return }
        applying = true
        problem = nil
        let saveSleep = preventSleep
        let saveRestore = autoRestoreOnBoot
        Task {
            do {
                try await client.setConfig(HostReadiness.preventSleepKey, saveSleep ? "true" : "false")
                try await client.setConfig(HostReadiness.autoRestoreOnBootKey, saveRestore ? "true" : "false")
                try await client.setMossMode(.host)
                let appModel = model
                SlackPresenceMonitor.shared.refresh(using: client) { [weak appModel] in appModel?.stateDir }
                if model.runtimeStarted {
                    await model.refreshMossStatus()
                }
                onEnabled(saveSleep, saveRestore)
                if !standalone {
                    dismiss()
                }
            } catch {
                problem = L.t("Couldn't turn on Host mode: \(AppModel.describe(error))",
                              "没能开启主人模式：\(AppModel.describe(error))")
                applying = false
            }
        }
    }

    private func closeSelf() {
        if let onCancel {
            onCancel()
        } else {
            dismiss()
        }
    }

    private func copyPowerCommand(_ command: String) {
        copyResetTask?.cancel()
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(command, forType: .string)
        copiedPower = true
        copyResetTask = Task {
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled else { return }
            copiedPower = false
        }
    }
}
