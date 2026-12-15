import AppKit
import MossKit
import SwiftUI

/// The first-run welcome (A22, T4.2), after Raycast's: words and choices on
/// the left, a small animated stage on the right. Eight short steps, each
/// doing its job on the spot, in plain words. Every step change plays: the
/// stage cross-fades and scales in, the words rise in one after another from
/// the side you're going. Soft system sounds mark progress (silent when
/// interface sounds are off).
struct WelcomeView: View {
    @Bindable var model: AppModel
    /// False for screenshots: nothing is asked of the CLI or the system.
    var live = true
    /// Optional overrides used only for deterministic off-screen screenshots.
    var accessibilityAllowedOverride: Bool? = nil
    var accessibilityDragOverride: PermissionDragTarget? = nil
    var fdaDragOverride: PermissionDragTarget? = nil
    /// Automatically reopens `HostModeSetupWindow` once appeared (used when
    /// resuming after macOS System Settings' "Quit & Reopen" for Full Disk Access).
    var openHostSetupOnAppear = false
    /// True during a first-time install or restart preflight gate when background
    /// services stay paused until onboarding finishes and every prerequisite is met.
    var firstRunLocked = false
    /// True when the startup self-check intercepted a relaunch/restart because
    /// permissions, dependencies, or Claude/AGY login are not Ready.
    var isRestartRepair = false
    var finish: (_ openPanel: Bool) -> Void = { _ in }

    @State private var flow: WelcomeFlow
    @State private var forward = true
    /// In-place single-window subflow stack so Welcome, Host Mode setup, and
    /// Slack setup never spawn nested floating windows on top of each other.
    private enum Subflow: Equatable {
        case none
        case hostSetup
        case slackSetup(initialOwnerId: String?, returnToHost: Bool)
    }
    @State private var subflow: Subflow
    @State private var subflowForward = true
    @State private var celebratedDone = false
    @State private var hostRefreshTick = 0
    /// Drives the staggered entrance and clean non-overlapping exit on step changes.
    fileprivate enum StepPhase: Equatable {
        case entering
        case visible
        case exiting
    }
    @State private var stepPhase: StepPhase
    @State private var moveGeneration: UInt64 = 0
    @State private var appeared = false
    @State private var plan: InstallPlan?
    @State private var slackStatus: SlackStatus?
    @State private var slackOwnerId: String?
    @State private var connecting = false
    @State private var connectProblem: String?
    @State private var selectedAgent: AgentKind
    @State private var userPickedAgent = false
    @State private var selectedEffort: SessionEffort = .medium
    @State private var userPickedEffort = false
    @State private var selectedMode: MossMode
    @State private var userPickedMode = false
    @State private var preventSleep = false
    @State private var autoRestoreOnBoot = false
    @State private var fullDiskAccess: Grant = .unknown
    @State private var copiedCommand: String?
    @State private var recheckingPlan = false
    /// Double Control pressed while on the shortcut step.
    @State private var shortcutHits = 0
    @State private var shortcut: PanelShortcut
    @State private var asking = false
    /// Tri-state Host readiness: `nil` while loading so ready Host setups never flash an amber warning.
    @State private var hostGateReady: Bool? = nil
    @State private var checkingLaunch = false
    @State private var launching = false
    @State private var launchProblem: String?
    @AppStorage(PetController.enabledKey) private var moEnabled = false
    @State private var moWasAlreadyEnabled = false
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    static let size = CGSize(width: 960, height: 640)
    static let leftWidth: CGFloat = 432

    init(model: AppModel, start: WelcomeFlow.Step = .welcome, plan: InstallPlan? = nil,
         agent: AgentKind? = nil, mode: MossMode? = nil, fullDiskAccess: Grant = .unknown,
         accessibilityAllowedOverride: Bool? = nil,
         accessibilityDragOverride: PermissionDragTarget? = nil,
         fdaDragOverride: PermissionDragTarget? = nil,
         openHostSetupOnAppear: Bool = false,
         firstRunLocked: Bool = false,
         isRestartRepair: Bool = false,
         live: Bool = true,
         finish: @escaping (_ openPanel: Bool) -> Void = { _ in }) {
        self.model = model
        self.live = live
        self.accessibilityAllowedOverride = accessibilityAllowedOverride
        self.accessibilityDragOverride = accessibilityDragOverride
        self.fdaDragOverride = fdaDragOverride
        self.openHostSetupOnAppear = openHostSetupOnAppear
        self.firstRunLocked = firstRunLocked
        self.isRestartRepair = isRestartRepair
        self.finish = finish
        var flow = WelcomeFlow()
        while flow.step != start { flow.next() }
        _flow = State(initialValue: flow)
        _subflow = State(initialValue: openHostSetupOnAppear ? .hostSetup : .none)
        _plan = State(initialValue: plan)
        _selectedAgent = State(initialValue: agent ?? plan?.preferredAgent ?? model.defaultAgent)
        _selectedMode = State(initialValue: mode ?? model.mossDesk.status?.mode ?? .steward)
        _fullDiskAccess = State(initialValue: fullDiskAccess)
        _shortcut = State(initialValue: live ? PanelShortcut.load(.standard) : .default)
        _stepPhase = State(initialValue: live ? .entering : .visible)
        _appeared = State(initialValue: !live)
        _moWasAlreadyEnabled = State(initialValue: live && start == .mo && UserDefaults.standard.bool(forKey: PetController.enabledKey))
    }

    private var toolsReady: Bool {
        guard let plan else { return false }
        return isRestartRepair ? plan.coreToolsReady : plan.isReady
    }

    private var fdaPollKey: String {
        "\(flow.step.rawValue)-\(selectedMode.rawValue)"
    }

    private var isStepVisible: Bool {
        stepPhase == .visible
    }

    private func refreshFullDiskAccess() async {
        guard let resolved = await FullDiskAccess.probeEffective(client: model.client),
              !Task.isCancelled else { return }
        fullDiskAccess = resolved.grant
        PermissionCenter.shared.syncFullDiskAccess(resolved.grant)
    }

    private var subflowTransition: AnyTransition {
        .calmPageSlide(forward: subflowForward, distance: 18, reduceMotion: reduceMotion)
    }

    private var activeMood: WelcomeMood {
        switch subflow {
        case .none:
            WelcomeMood.forStep(flow.step, mode: selectedMode)
        case .hostSetup:
            .hostSubflow
        case .slackSetup:
            .slackSubflow
        }
    }

    private var isCenteredHeroStep: Bool {
        flow.step == .welcome || flow.step == .done
    }

    private var stepShortName: String {
        switch flow.step {
        case .welcome: L.t("Overview", "概览")
        case .tools: L.t("Connect Terminal", "连接终端")
        case .assistant: L.t("Assistant & Mode", "助手与模式")
        case .workspace: L.t("Workspace", "工作区")
        case .shortcut: L.t("Global Shortcut", "全局快捷键")
        case .startup: L.t("Alerts & Startup", "提醒与自启")
        case .mo: L.t("Desktop Companion", "桌面小莫")
        case .done: L.t("Ready", "一切就绪")
        }
    }

    var body: some View {
        ZStack {
            WelcomeAtmosphericBackdrop(mood: activeMood, live: live)

            switch subflow {
            case .none:
                welcomeMainCanvas
                    .frame(width: Self.size.width, height: Self.size.height)
                    .transition(subflowTransition)

            case .hostSetup:
                HostModeSetupSheet(
                    model: model,
                    initialPreventSleep: preventSleep,
                    initialAutoRestore: autoRestoreOnBoot,
                    standalone: true,
                    deferBackgroundService: firstRunLocked,
                    embeddedBreadcrumbTitle: L.t("Welcome", "欢迎引导"),
                    wideCanvas: true,
                    refreshToken: hostRefreshTick,
                    hostWindowProvider: { WelcomeWindow.currentWindow },
                    onOpenSlack: { ownerId in
                        enterSubflow(.slackSetup(initialOwnerId: ownerId, returnToHost: true), forward: true)
                    },
                    onCancel: {
                        exitToWelcome()
                    },
                    onEnabled: { sleepOn, restoreOn in
                        userPickedMode = true
                        selectedMode = .host
                        hostGateReady = true
                        preventSleep = sleepOn
                        autoRestoreOnBoot = restoreOn
                        fullDiskAccess = .allowed
                        PermissionCenter.shared.syncFullDiskAccess(.allowed)
                        exitToWelcome()
                    }
                )
                .frame(width: Self.size.width, height: Self.size.height)
                .transition(subflowTransition)

            case let .slackSetup(initialOwnerId, returnToHost):
                SlackSetupWizardView(
                    model: model,
                    initialOwnerId: initialOwnerId,
                    embeddedBreadcrumbTitle: returnToHost
                        ? L.t("Host Mode", "开启主人模式")
                        : L.t("Welcome", "欢迎引导"),
                    wideCanvas: true,
                    hostWindowProvider: { WelcomeWindow.currentWindow },
                    onCancel: {
                        if returnToHost {
                            returnToHostFromSlack(refresh: false)
                        } else {
                            exitToWelcome()
                        }
                    },
                    onReady: {
                        if returnToHost {
                            returnToHostFromSlack(refresh: true)
                        } else {
                            exitToWelcome()
                        }
                    }
                )
                .frame(width: Self.size.width, height: Self.size.height)
                .transition(subflowTransition)
            }
        }
        .clipped()
        // A language switch redraws every word in place: the step and what
        // you chose stay (the window doesn't rebuild the whole view).
        .id(LanguageState.shared.lang)
        .frame(width: Self.size.width, height: Self.size.height)
        .focusEffectDisabled()
        .scaleEffect(appeared ? 1 : 0.96)
        .opacity(appeared ? 1 : 0)
        .tooltipLayer()
        .task {
            guard live else { return }
            WelcomeWindow.currentStep = flow.step
            persistWelcomeCheckpoint(withHostSetup: subflow != .none)
            withAnimation(.spring(response: 0.45, dampingFraction: 0.85)) { appeared = true }
            enter()
            // Phase 1: Eagerly refresh independent checks in parallel FIRST so
            // Startup notifications/login, Slack identity, and `plan` are ready
            // before Host readiness evaluates `installedAgents`.
            async let planTask: Void = refreshPlan()
            async let slackTask: Void = refreshSlackState()
            async let fdaTask: Void = refreshFullDiskAccess()
            async let notifyTask: Void = NotificationStatus.shared.refresh()
            async let loginTask: Bool = LoginItem.refresh()
            _ = await (planTask, slackTask, fdaTask, notifyTask, loginTask)
            tick()
            // Phase 2: Load assistant/mode defaults & Host gate AFTER `plan`
            // so `refreshHostGate()` always sees the real `plan`.
            await loadAssistantDefaults()
            tick()
        }
        .task(id: flow.step) {
            guard live else { return }
            if flow.step == .mo {
                moWasAlreadyEnabled = moEnabled
            }
            if flow.step == .shortcut {
                // Lazily enable global shortcut detection only when testing it.
                HotKeyCenter.shared.start()
            } else if flow.step == .done {
                if firstRunLocked {
                    await refreshLaunchReadiness()
                } else if slackStatus == nil {
                    await refreshSlackState()
                }
                maybeTriggerDoneCelebration()
            } else {
                celebratedDone = false
            }
        }
        .onChange(of: launchPrerequisites.isSatisfied) { _, satisfied in
            if satisfied, flow.step == .done {
                maybeTriggerDoneCelebration()
            }
        }
        .task(id: fdaPollKey) {
            guard live, flow.step == .startup, selectedMode == .host else { return }
            while !Task.isCancelled {
                if subflow == .none, !HostModeSetupWindow.isShown {
                    await refreshFullDiskAccess()
                }
                do {
                    try await Task.sleep(for: .seconds(2))
                } catch {
                    break
                }
            }
        }
        .onChange(of: NotificationStatus.shared.auth) { _, new in
            if new == .allowed { WelcomeSound.success() }
            tick()
        }
        .onChange(of: HotKeyCenter.shared.trust.allowed) { _, allowed in
            guard allowed else { return }
            WelcomeSound.success()
            // Back from System Settings: bring the welcome forward again.
            WelcomeWindow.bringForward()
        }
        .onAppear { if live { WelcomeWindow.onShortcut = { triedIt() } } }
    }

    // MARK: - Raycast-Craft Full-Canvas Main Welcome Shell

    private var welcomeMainCanvas: some View {
        VStack(spacing: 0) {
            topUtilityBar

            Group {
                if isCenteredHeroStep {
                    centeredHeroContent
                        .transition(.identity)
                } else {
                    splitStepContent
                        .transition(.identity)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)

            WelcomeFloatingDock(
                flow: flow,
                stepSubtitle: L.t(
                    "Step \(flow.progress.0) of \(flow.progress.1) · \(stepShortName)",
                    "第 \(flow.progress.0) / \(flow.progress.1) 步 · \(stepShortName)"
                ),
                onJumpToStep: { target in
                    move(forward: target.rawValue > flow.step.rawValue) { f in
                        while f.step != target {
                            if target.rawValue < f.step.rawValue, f.canGoBack {
                                f.back()
                            } else if target.rawValue > f.step.rawValue {
                                f.next()
                            } else {
                                break
                            }
                        }
                    }
                }
            ) {
                dockActions
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 12)
        }
    }

    private var topUtilityBar: some View {
        HStack(spacing: 8) {
            HStack(spacing: 6) {
                Continuum(phase: 0.25)
                    .stroke(style: StrokeStyle(lineWidth: 2.2, lineCap: .round, lineJoin: .round))
                    .foregroundStyle(Theme.brand)
                    .frame(width: 18, height: 18)
                Text("cc-moss")
                    .font(.system(size: 13, weight: .semibold))
            }

            if isRestartRepair {
                HStack(spacing: 5) {
                    Circle()
                        .fill(Theme.amber)
                        .frame(width: 6, height: 6)
                    Text(L.t("Startup check · finish setup to continue",
                             "启动自检未通过 · 完成以下配置后即可进入"))
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(Theme.amberText(scheme))
                        .lineLimit(1)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 4)
                .background(Capsule().fill(Theme.amber.opacity(scheme == .dark ? 0.16 : 0.11)))
                .padding(.leading, 8)
            }

            Spacer(minLength: 8)

            LanguageSwitch(client: model.client)

            if flow.step != .done, !firstRunLocked {
                Button(L.t("Skip", "跳过")) { close(openPanel: false) }
                    .buttonStyle(.plain)
                    .focusable(false)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(.secondary)
                    .padding(.leading, 6)
                    .handCursor()
            }
        }
        .padding(.leading, 76)
        .padding(.trailing, 20)
        .frame(height: 44)
    }

    /// Full-bleed centered hero layout for `.welcome` (grand entry) and `.done` (celebration finale).
    private var centeredHeroContent: some View {
        VStack(spacing: 0) {
            Spacer(minLength: 8)

            WelcomeStage(
                step: flow.step,
                dark: scheme == .dark,
                hits: shortcutHits,
                shortcut: shortcut,
                ready: toolsReady,
                agent: selectedAgent,
                mode: selectedMode,
                still: live ? nil : 2.0
            )
            .id(flow.step)
            .transition(.identity)
            .frame(maxWidth: 680)
            .frame(height: flow.step == .welcome ? 254 : 244)
            .compositingGroup()
            .scaleEffect(isStepVisible ? 1 : (reduceMotion ? 1 : 0.96))
            .opacity(isStepVisible ? 1 : 0)
            .contentShape(Rectangle())
            .onTapGesture {
                if live, flow.step == .done, !primaryStepBlocked {
                    WelcomeSound.finish()
                    FullScreenCelebrationOverlay.fire(from: WelcomeWindow.currentWindow)
                }
            }

            VStack(spacing: 10) {
                Text(copy.eyebrow)
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(Theme.brand)
                    .padding(.horizontal, 11)
                    .padding(.vertical, 4)
                    .background(Capsule().fill(Theme.brand.opacity(scheme == .dark ? 0.16 : 0.10)))
                    .overlay(Capsule().strokeBorder(Theme.brand.opacity(0.28), lineWidth: 0.6))
                    .rise(stepPhase, order: 0, forward: forward, reduceMotion: reduceMotion)

                Text(copy.title)
                    .font(.system(size: 31, weight: .bold))
                    .tracking(-0.4)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .rise(stepPhase, order: 1, forward: forward, reduceMotion: reduceMotion)

                Text(copy.body)
                    .font(.system(size: 14))
                    .foregroundStyle(.secondary)
                    .lineSpacing(4)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 540)
                    .fixedSize(horizontal: false, vertical: true)
                    .rise(stepPhase, order: 2, forward: forward, reduceMotion: reduceMotion)

                if flow.step == .welcome {
                    welcomeCapabilityStrip
                        .padding(.top, 8)
                        .rise(stepPhase, order: 3, forward: forward, reduceMotion: reduceMotion)
                } else {
                    doneSummary
                        .frame(maxWidth: 500)
                        .padding(.top, 6)
                        .rise(stepPhase, order: 3, forward: forward, reduceMotion: reduceMotion)
                }
            }
            .id(flow.step)
            .transition(.identity)
            .padding(.horizontal, 36)

            Spacer(minLength: 14)
        }
    }

    private var welcomeCapabilityStrip: some View {
        let dark = scheme == .dark
        return HStack(spacing: 10) {
            HStack(spacing: 5) {
                BrandGlyphMark(glyph: .claude, size: 12)
                Text("Claude Code")
            }
            Text("·").opacity(0.35)
            HStack(spacing: 5) {
                BrandGlyphMark(glyph: .agy, size: 12)
                Text("Antigravity")
            }
            Text("·").opacity(0.35)
            HStack(spacing: 5) {
                Image(systemName: "arrow.counterclockwise")
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(Theme.brand)
                Text(L.t("Reboot-proof", "断电自恢复"))
            }
            Text("·").opacity(0.35)
            HStack(spacing: 5) {
                Image(systemName: "sparkles")
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(Theme.brand)
                Text(L.t("24/7 Moss Host", "24/7 Moss 主人"))
            }
        }
        .font(.system(size: 11.5, weight: .medium))
        .foregroundStyle(.secondary)
        .padding(.horizontal, 16)
        .frame(height: 32)
        .background(Capsule().fill(.ultraThinMaterial))
        .background(Capsule().fill(Theme.raised(scheme).opacity(dark ? 0.50 : 0.78)))
        .overlay(
            Capsule().strokeBorder(
                LinearGradient(
                    colors: dark
                        ? [Color.white.opacity(0.18), Color.white.opacity(0.05)]
                        : [Color.white, Color.black.opacity(0.07)],
                    startPoint: .top,
                    endPoint: .bottom
                ),
                lineWidth: 0.8
            )
        )
        .shadow(color: .black.opacity(dark ? 0.22 : 0.06), radius: 10, y: 3)
    }

    /// Balanced 2-column split layout for interactive configuration steps (2–7):
    /// Left 432px narrative + glass controls, Right ~476px elevated visual stage card.
    private var splitStepContent: some View {
        HStack(spacing: 18) {
            ScrollView(.vertical) {
                VStack(alignment: .leading, spacing: 14) {
                    Text(copy.eyebrow)
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(Theme.brand)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 3.5)
                        .background(Capsule().fill(Theme.brand.opacity(scheme == .dark ? 0.16 : 0.10)))
                        .overlay(Capsule().strokeBorder(Theme.brand.opacity(0.26), lineWidth: 0.5))
                        .rise(stepPhase, order: 0, forward: forward, reduceMotion: reduceMotion)

                    Text(copy.title)
                        .font(.system(size: 25, weight: .bold))
                        .tracking(-0.3)
                        .fixedSize(horizontal: false, vertical: true)
                        .rise(stepPhase, order: 1, forward: forward, reduceMotion: reduceMotion)

                    Text(copy.body)
                        .font(.system(size: 13.5))
                        .foregroundStyle(.secondary)
                        .lineSpacing(3.5)
                        .fixedSize(horizontal: false, vertical: true)
                        .rise(stepPhase, order: 2, forward: forward, reduceMotion: reduceMotion)

                    controls
                        .padding(.top, 6)
                        .rise(stepPhase, order: 3, forward: forward, reduceMotion: reduceMotion)
                }
                .id(flow.step)
                .transition(.identity)
                .padding(.vertical, 16)
                .padding(.leading, 12)
                .padding(.trailing, 8)
                .frame(width: Self.leftWidth, alignment: .leading)
                .frame(minHeight: 494, alignment: .center)
            }
            .scrollIndicators(.never)
            .frame(width: Self.leftWidth)

            stage
                .frame(minWidth: 0, maxWidth: .infinity, maxHeight: .infinity)
        }
        .frame(width: Self.size.width - 36)
        .padding(.horizontal, 18)
        .padding(.top, 4)
        .padding(.bottom, 12)
    }

    private struct Copy {
        var eyebrow: String
        var title: String
        var body: String
    }

    private var copy: Copy {
        let n = "\(flow.progress.0)/\(flow.progress.1)"
        switch flow.step {
        case .welcome:
            return Copy(eyebrow: L.t("Welcome", "欢迎"),
                        title: L.t("Every coding session, looked after", "每个编码会话，都有人照看"),
                        body: L.t("Who's busy, who's waiting for you, who got cut off: you'll know at a glance. And if your Mac restarts, everything comes right back.",
                                  "谁在忙、谁在等你、谁断了，一眼就知道。电脑重启了也不怕，点一下全都回来。"))
        case .tools:
            return Copy(eyebrow: n, title: L.t("Connect your terminal", "连上你的终端"),
                        body: L.t("One click, and cc-moss can hear what each session is up to.",
                                  "点一下，cc-moss 就能听见每个会话的动静。"))
        case .assistant:
            return Copy(eyebrow: n, title: L.t("Pick your assistant & mode", "选好助手与模式"),
                        body: L.t("Choose what new sessions start with, and how much autonomy Moss has.",
                                  "定好新会话默认用哪个助手，以及 Moss 能帮你管到什么程度。"))
        case .workspace:
            return Copy(eyebrow: n, title: L.t("Where do you work?", "你平时在哪儿干活？"),
                        body: L.t("Your assistant works inside a folder. Pick yours and new sessions start right there.",
                                  "助手在目录里干活。选好工作区，新会话就从那儿开始。"))
        case .shortcut:
            return Copy(eyebrow: n, title: L.t("There when you call", "随叫随到"),
                        body: L.t("In any app, \(shortcut.spoken) and your sessions are right there. Prefer other keys? Change it below.",
                                  "在任何 App 里\(shortcut.spoken)，会话就在眼前。想换别的键，下面点一下就行。"))
        case .startup:
            return Copy(eyebrow: n, title: L.t("We'll tap you on the shoulder", "有事，我们叫你"),
                        body: L.t("When a session needs you or stops, you'll hear about it, even right after a restart.",
                                  "会话需要你、或者断了的时候，第一时间告诉你，重启之后也一样。"))
        case .mo:
            if moWasAlreadyEnabled {
                return Copy(eyebrow: n, title: L.t("Mo is already on your desktop", "小莫已在你的桌面上"),
                            body: L.t("It stays quietly in a corner and perks up when something needs you. Adjust how it speaks up below.",
                                      "它就在你屏幕一角，平时安安静静，有事才冒个泡。可以在下方调整提醒方式。"))
            }
            return Copy(eyebrow: n, title: L.t("Shall Mo move in?", "请小莫搬到你桌面上？"),
                        body: L.t("It lives in a corner of your screen, stays quiet, and only perks up when something needs you.",
                                  "它住在屏幕一角，平时安安静静，有事才冒个泡。"))
        case .done:
            let modeLabel = selectedMode.shortLabel()
            return Copy(eyebrow: L.t("All set", "就绪"), title: L.t("You're good to go", "一切就绪"),
                        body: L.t("\(selectedAgent.displayName) in \(modeLabel) mode. \(shortcutText) opens your sessions.",
                                  "已选 \(selectedAgent.displayName)（\(modeLabel)模式）。\(shortcutText) 打开会话面板。"))
        }
    }

    private var shortcutText: String {
        let spoken = shortcut.spoken
        return spoken.prefix(1).uppercased() + spoken.dropFirst()
    }

    @ViewBuilder private var controls: some View {
        switch flow.step {
        case .welcome:
            EmptyView()
        case .tools:
            connectControls
        case .assistant:
            assistantControls
        case .workspace:
            VStack(spacing: 10) {
                ChoiceCard { WorkspaceChoice(model: model, live: live) }
                ChoiceCard { TerminalChoice(prefs: model.terminals) }
            }
        case .shortcut:
            ShortcutChoice(
                tried: shortcutHits > 0,
                shortcut: $shortcut,
                accessibilityAllowedOverride: accessibilityAllowedOverride,
                dragTargetOverride: accessibilityDragOverride
            )
        case .startup:
            StartupChoice(
                live: live,
                autoEnableLoginOnAppear: firstRunLocked && !isRestartRepair,
                isHostMode: selectedMode == .host,
                fullDiskAccess: fullDiskAccess,
                cliPath: model.cliPath ?? model.client?.executable,
                fdaDragOverride: fdaDragOverride,
                preventSleep: $preventSleep,
                autoRestoreOnBoot: $autoRestoreOnBoot,
                onPreventSleep: { saveHostFlag(HostReadiness.preventSleepKey, $0) },
                onAutoRestore: { saveHostFlag(HostReadiness.autoRestoreOnBootKey, $0) }
            )
        case .mo:
            MoChoice(alreadyEnabledOnEntry: moWasAlreadyEnabled)
        case .done:
            doneSummary
        }
    }

    // MARK: Connect

    private static let parts: [(id: String, icon: String, en: String, zh: String)] = [
        ("hooks", "waveform", "Hear what sessions are doing", "听见会话的动静"),
        ("skills", "sparkles", ToolkitSkillStatus.welcomePartLabel(lang: .en), ToolkitSkillStatus.welcomePartLabel(lang: .zh)),
        ("tmux", "arrow.counterclockwise", "Bring stopped sessions back", "断了也能找回来"),
        ("starship", "tag", "Name each session in the terminal", "终端里认出每个会话"),
        ("shell", "command", "Type t to pick a session", "敲 t 就能挑会话"),
    ]

    /// Hides the skills row on older CLIs whose install plan predates it, so it never shows a false tick.
    private var visibleParts: [(id: String, icon: String, en: String, zh: String)] {
        guard let plan else { return Self.parts }
        let present = Set(plan.parts.map(\.part))
        return Self.parts.filter { $0.id != "skills" || present.contains($0.id) }
    }

    private var connectControls: some View {
        VStack(alignment: .leading, spacing: 9) {
            detectedAgentsStrip
            ForEach(Array(visibleParts.enumerated()), id: \.element.id) { i, part in
                let ready = plan?.parts.first { $0.part == part.id }.map { $0.state != .changes } ?? false
                HStack(spacing: 10) {
                    ZStack {
                        Circle().fill(ready ? Color.green.opacity(0.15) : Color.primary.opacity(0.06))
                        if connecting, !ready {
                            ProgressView().controlSize(.mini)
                        } else {
                            Image(systemName: ready ? "checkmark" : part.icon)
                                .font(.system(size: 11, weight: .bold))
                                .foregroundStyle(ready ? Theme.okText(scheme) : Color.secondary)
                        }
                    }
                    .frame(width: 22, height: 22)
                    .animation(.spring(response: 0.35, dampingFraction: 0.6).delay(Double(i) * 0.08), value: ready)
                    Text(L.t(part.en, part.zh)).font(.system(size: 13))
                }
            }
            if live, plan == nil {
                HStack(spacing: 7) {
                    ProgressView().controlSize(.mini)
                    Text(L.t("Checking terminal setup…", "正在检查终端配置…"))
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                }
                .padding(.top, 2)
            } else if plan != nil, toolsReady, dependencyGuidance == nil {
                HStack(spacing: 7) {
                    Image(systemName: "checkmark.circle.fill")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Theme.okText(scheme))
                    Text(L.t("Connected & ready", "已连接并就绪"))
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(Theme.okText(scheme))
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 11)
                .padding(.vertical, 8)
                .background(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill(Color.green.opacity(scheme == .dark ? 0.14 : 0.08))
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .strokeBorder(Color.green.opacity(scheme == .dark ? 0.28 : 0.22), lineWidth: 1)
                )
                .padding(.top, 2)
            }
            if let guidance = dependencyGuidance {
                dependencyBanner(
                    message: guidance.message,
                    command: guidance.command,
                    canOpenTerminal: guidance.canOpenTerminal
                )
            }
            if let connectProblem {
                Text(connectProblem)
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.amberText(scheme))
            }
        }
    }

    private var detectedAgentsStrip: some View {
        HStack(spacing: 8) {
            agentChip(.claude, status: plan?.agents != nil ? plan?.agentStatus(for: .claude) : nil)
            agentChip(.agy, status: plan?.agents != nil ? plan?.agentStatus(for: .agy) : nil)
        }
        .padding(.bottom, 2)
    }

    private func agentChip(_ agent: AgentKind, status: InstallPlan.AgentStatus?) -> some View {
        let isReady = status?.isReady == true
        let needsLogin = status?.needsLogin == true
        return HStack(spacing: 5) {
            BrandGlyphMark(glyph: agent.brandGlyph, size: 12)
                .foregroundStyle((isReady || needsLogin) ? AnyShapeStyle(.primary) : AnyShapeStyle(.tertiary))
            Text(agent.displayName)
                .font(.system(size: 11.5, weight: (isReady || needsLogin) ? .semibold : .medium))
                .foregroundStyle((isReady || needsLogin) ? AnyShapeStyle(.primary) : AnyShapeStyle(.secondary))
            if needsLogin {
                Text(L.t("Sign in", "未登录"))
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(Theme.amberText(scheme))
            }
            if let status {
                Image(systemName: status.isReady ? "checkmark.circle.fill"
                      : (status.needsLogin ? "exclamationmark.circle.fill" : "circle.dashed"))
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(status.isReady ? AnyShapeStyle(Theme.okText(scheme))
                                     : (status.needsLogin ? AnyShapeStyle(Theme.amberText(scheme)) : AnyShapeStyle(.tertiary)))
            }
        }
        .padding(.horizontal, 9)
        .frame(height: 26)
        .background(
            Capsule().fill(isReady
                ? Color.green.opacity(scheme == .dark ? 0.14 : 0.09)
                : (needsLogin
                    ? Theme.amber.opacity(scheme == .dark ? 0.16 : 0.10)
                    : Color.primary.opacity(scheme == .dark ? 0.06 : 0.04)))
        )
        .overlay(
            Capsule().strokeBorder(isReady
                ? Color.green.opacity(scheme == .dark ? 0.28 : 0.22)
                : (needsLogin
                    ? Theme.amber.opacity(scheme == .dark ? 0.34 : 0.28)
                    : Theme.hairline(scheme)), lineWidth: 0.5)
        )
        .fixedSize()
        .accessibilityElement(children: .combine)
    }

    private var dependencyGuidance: (message: String, command: String, canOpenTerminal: Bool)? {
        guard let plan else { return nil }
        let missingTmux = plan.missingTmux
        let missingAllAgents = plan.agents != nil && !plan.hasAnyAgent
        let noReadyAgent = plan.agents != nil && plan.hasAnyAgent && !plan.hasAnyReadyAgent
        guard missingTmux || missingAllAgents || noReadyAgent else { return nil }
        if missingTmux && missingAllAgents {
            return (
                L.t("Install tmux and a coding assistant (Claude Code or Antigravity) to track sessions.",
                    "先装上 tmux 和编码助手（Claude Code 或 Antigravity），就能开始追踪会话。"),
                "brew install tmux",
                false
            )
        }
        if missingTmux {
            return (
                L.t("tmux isn't installed yet. Install it so sessions survive disconnects.",
                    "还没安装 tmux，装上后会话断了才能找回来。"),
                "brew install tmux",
                false
            )
        }
        if missingAllAgents {
            return (
                L.t("No coding assistant found yet. Install Claude Code or Antigravity to get started.",
                    "还没检测到编码助手，装上 Claude Code 或 Antigravity 就能开始。"),
                "brew install --cask antigravity-cli",
                false
            )
        }
        let target: AgentKind = plan.hasAgy ? .agy : .claude
        return (
            L.t("\(target.displayName) is installed but not signed in yet. Sign in to continue.",
                "\(target.displayName) 已安装但尚未登录，请先完成登录再继续。"),
            Self.loginCommand(for: target),
            true
        )
    }

    private static func loginCommand(for agent: AgentKind) -> String {
        switch agent {
        case .claude: "claude auth login"
        case .agy: "agy login"
        }
    }

    private static func installCommand(for agent: AgentKind) -> String {
        switch agent {
        case .claude: "npm install -g @anthropic-ai/claude-code"
        case .agy: "brew install --cask antigravity-cli"
        }
    }

    private func openCommandInTerminal(_ command: String) {
        let terminal = model.terminals.current
        Task {
            if let failure = await Opener.run(command: command, in: terminal) {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(failure.command, forType: .string)
                copiedCommand = command
            }
        }
    }

    private func dependencyBanner(message: String, command: String, canOpenTerminal: Bool = false) -> some View {
        let isCopied = copiedCommand == command
        return VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .center, spacing: 10) {
                Text(message)
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.amberText(scheme))
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 6)
                if live {
                    Button {
                        guard !recheckingPlan else { return }
                        recheckingPlan = true
                        Task {
                            await refreshPlan()
                            recheckingPlan = false
                        }
                    } label: {
                        HStack(spacing: 4) {
                            if recheckingPlan {
                                ProgressView().controlSize(.mini)
                            }
                            Text(recheckingPlan
                                 ? L.t("Checking…", "检测中…")
                                 : L.t("Re-check", "重新检测"))
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundStyle(Theme.amberText(scheme))
                                .fixedSize()
                        }
                    }
                    .buttonStyle(.plain)
                    .focusable(false)
                    .disabled(recheckingPlan)
                    .handCursor()
                }
            }
            HStack(spacing: 8) {
                Button {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(command, forType: .string)
                    copiedCommand = command
                    DispatchQueue.main.asyncAfter(deadline: .now() + 2) {
                        if copiedCommand == command { copiedCommand = nil }
                    }
                } label: {
                    HStack(spacing: 6) {
                        Text(command)
                            .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                            .foregroundStyle(.primary)
                            .lineLimit(1)
                        Spacer(minLength: 4)
                        Image(systemName: isCopied ? Icons.copied : Icons.copy)
                            .font(.system(size: 10.5, weight: .semibold))
                            .foregroundStyle(isCopied ? Theme.okText(scheme) : Color.secondary)
                        Text(isCopied ? L.t("Copied", "已复制") : L.t("Copy", "复制"))
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(isCopied ? Theme.okText(scheme) : Color.secondary)
                    }
                    .padding(.horizontal, 10)
                    .frame(height: 28)
                    .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Theme.raised(scheme).opacity(0.85)))
                    .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Theme.hairline(scheme), lineWidth: 0.5))
                    .contentShape(Rectangle())
                }
                .buttonStyle(PressStyle())
                .focusable(false)
                .handCursor()

                if live, canOpenTerminal {
                    Button {
                        openCommandInTerminal(command)
                    } label: {
                        Text(L.t("Sign In", "去登录"))
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(.white)
                            .padding(.horizontal, 12)
                            .frame(height: 28)
                            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Theme.brand))
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(PressStyle())
                    .focusable(false)
                    .handCursor()
                }
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 11, style: .continuous)
            .fill(Theme.amber.opacity(scheme == .dark ? 0.14 : 0.08)))
        .overlay(RoundedRectangle(cornerRadius: 11, style: .continuous)
            .strokeBorder(Theme.amber.opacity(scheme == .dark ? 0.28 : 0.22), lineWidth: 1))
    }

    // MARK: Assistant & Mode

    private var assistantControls: some View {
        VStack(spacing: 10) {
            ChoiceCard(padding: 0) {
                VStack(alignment: .leading, spacing: 0) {
                    VStack(alignment: .leading, spacing: 6) {
                        HStack(spacing: 8) {
                            Text(L.t("Assistant", "默认助手"))
                                .font(.system(size: 13, weight: .semibold))
                                .lineLimit(1)
                                .fixedSize()
                            Spacer(minLength: 6)
                            AgentSlidingSwitch(
                                selection: Binding(
                                    get: { selectedAgent },
                                    set: { chooseAgent($0) }
                                ),
                                style: .compact
                            )
                        }
                        HStack(alignment: .center, spacing: 6) {
                            Text(assistantCaption)
                                .font(.system(size: 11.5))
                                .foregroundStyle(Theme.caption)
                                .fixedSize(horizontal: false, vertical: true)
                            if selectedAssistantStatus?.isReady == true {
                                Spacer(minLength: 4)
                                HStack(spacing: 3) {
                                    Image(systemName: "checkmark.circle.fill")
                                        .font(.system(size: 10.5, weight: .semibold))
                                    Text(L.t("Ready", "已就绪"))
                                        .font(.system(size: 10.5, weight: .semibold))
                                }
                                .foregroundStyle(Theme.okText(scheme))
                                .fixedSize()
                            }
                        }
                    }
                    .padding(.horizontal, 13)
                    .padding(.vertical, 11)
                    .frame(minHeight: 44)

                    Rectangle()
                        .fill(Color.primary.opacity(0.06))
                        .frame(height: 1)
                        .padding(.horizontal, 13)

                    HStack(spacing: 8) {
                        Text(L.t("Effort", "推理强度"))
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(.primary)
                            .lineLimit(1)
                            .fixedSize()
                        Spacer(minLength: 6)
                        SlidingPicker(
                            selection: Binding(
                                get: { selectedEffort.rawValue },
                                set: { chooseEffort(SessionEffort(rawValue: $0) ?? .medium) }
                            ),
                            options: SessionEffort.allCases.map { ($0.rawValue, $0.label()) }
                        )
                    }
                    .padding(.horizontal, 13)
                    .padding(.vertical, 11)
                    .frame(minHeight: 44)
                }
            }
            ChoiceCard {
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 8) {
                        Text(L.t("Moss mode", "Moss 模式"))
                            .font(.system(size: 13, weight: .semibold))
                        Spacer(minLength: 6)
                        MossModeSlidingSwitch(
                            selection: Binding(
                                get: { selectedMode },
                                set: { chooseMode($0) }
                            )
                        )
                    }
                    Text(selectedMode == .steward
                         ? L.t("Watches sessions and asks before acting.",
                               "照看会话，动手前先问你。")
                         : L.t("Remote control for always-on Macs.",
                               "可远程管理，适合常开 Mac。"))
                        .font(.system(size: 11.5))
                        .foregroundStyle(selectedMode == .host ? AnyShapeStyle(MossModeTone.hostInk(scheme)) : AnyShapeStyle(Theme.caption))
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if live, let guidance = selectedAssistantGuidance {
                dependencyBanner(
                    message: guidance.message,
                    command: guidance.command,
                    canOpenTerminal: guidance.canOpenTerminal
                )
            } else if live, selectedMode == .host, hostGateReady == true {
                hostModeReadyBanner
            } else if live, selectedMode == .host, hostGateReady == false {
                HStack(spacing: 8) {
                    Image(systemName: "exclamationmark.circle.fill")
                        .font(.system(size: 12))
                        .foregroundStyle(Theme.amberText(scheme))
                    Text(L.t("Host mode checks need attention before continuing.",
                             "主人模式还有未就绪项（完全磁盘访问权限或 Slack）。"))
                        .font(.system(size: 11.5))
                        .foregroundStyle(Theme.amberText(scheme))
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 4)
                    Button(L.t("Fix", "去检查")) {
                        openHostSetupWindow()
                    }
                    .buttonStyle(.plain)
                    .focusable(false)
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(Theme.brand)
                    .handCursor()
                }
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .fill(Theme.amber.opacity(scheme == .dark ? 0.14 : 0.08)))
                .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .strokeBorder(Theme.amber.opacity(scheme == .dark ? 0.28 : 0.22), lineWidth: 1))
            }
        }
    }

    private var hostModeReadyBanner: some View {
        let status = slackStatus
        let botName = status?.botDisplayName ?? status?.botName ?? "Moss"
        let wsLabel = connectedSlackTitle(status)
        let ownerLabel = friendlySlackOwnerLabel(status)

        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 7) {
                Image(systemName: "checkmark.seal.fill")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(Theme.okText(scheme))
                Text(L.t("Host mode is ready", "主人模式已就绪"))
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(Theme.okText(scheme))
                Spacer(minLength: 4)
                Button(L.t("Review", "查看/调整")) {
                    openHostSetupWindow()
                }
                .buttonStyle(.plain)
                .focusable(false)
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundStyle(Theme.okText(scheme))
                .handCursor()
            }

            if let status, status.connected {
                HStack(spacing: 8) {
                    SlackAvatarImage(
                        path: status.botAvatarPath,
                        name: botName,
                        size: 20,
                        showSlackBadge: true
                    )
                    Text(wsLabel)
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                        .truncationMode(.tail)

                    if let ownerLabel {
                        Text("·")
                            .font(.system(size: 11))
                            .foregroundStyle(.tertiary)
                        SlackAvatarImage(
                            path: status.ownerAvatarPath,
                            name: status.ownerDisplayName ?? status.ownerUsername ?? ownerLabel,
                            size: 16,
                            showSlackBadge: false
                        )
                        Text(ownerLabel)
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    Spacer(minLength: 0)
                }
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(Color.green.opacity(scheme == .dark ? 0.14 : 0.08))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(Color.green.opacity(scheme == .dark ? 0.28 : 0.22), lineWidth: 1)
        )
    }

    private func connectedSlackTitle(_ status: SlackStatus?) -> String {
        guard let status else { return "Slack" }
        if let ws = status.workspaceName, !ws.isEmpty {
            return "Slack · \(ws)"
        }
        if let bot = status.botDisplayName ?? status.botName, !bot.isEmpty {
            return "Slack · \(bot)"
        }
        return "Slack"
    }

    private func friendlySlackOwnerLabel(_ status: SlackStatus?) -> String? {
        let configured = slackOwnerId?.trimmingCharacters(in: .whitespacesAndNewlines)
        let effectiveId = (configured?.isEmpty == false) ? configured : status?.ownerUserId
        guard let effectiveId, !effectiveId.isEmpty else { return nil }
        let matchesStatus = effectiveId == status?.ownerUserId
        if matchesStatus, let display = status?.ownerDisplayName, !display.isEmpty {
            return display
        }
        if matchesStatus, let user = status?.ownerUsername, !user.isEmpty {
            return user.hasPrefix("@") ? user : "@\(user)"
        }
        return effectiveId
    }

    private var selectedAssistantStatus: InstallPlan.AgentStatus? {
        guard let plan, plan.agents != nil else { return nil }
        return plan.agentStatus(for: selectedAgent)
    }

    private var selectedAssistantBlocked: Bool {
        guard live, firstRunLocked, let status = selectedAssistantStatus else { return false }
        return !status.isReady
    }

    private var selectedAssistantGuidance: (message: String, command: String, canOpenTerminal: Bool)? {
        guard let status = selectedAssistantStatus, !status.isReady else { return nil }
        if !status.installed {
            return (
                L.t("\(selectedAgent.displayName) isn't installed yet. Install it or switch assistant above.",
                    "尚未安装 \(selectedAgent.displayName)，请先安装或在上方切换助手。"),
                Self.installCommand(for: selectedAgent),
                false
            )
        }
        let message: String = switch selectedAgent {
        case .claude:
            L.t("Claude Code isn't signed in or configured with an API key yet.",
                "Claude Code 尚未登录或未配置 API Key，请先完成后再继续。")
        case .agy:
            L.t("Antigravity isn't signed in yet. Sign in to continue.",
                "Antigravity 尚未登录，请先完成登录再继续。")
        }
        return (
            message,
            Self.loginCommand(for: selectedAgent),
            true
        )
    }

    private var assistantCaption: String {
        if let plan, plan.agents != nil {
            if plan.hasAgy && !plan.hasClaude {
                return L.t("Antigravity is installed — preselected for new sessions and Moss.",
                           "已检测到 Antigravity，默认用于新会话和 Moss。")
            }
            if plan.hasClaude && !plan.hasAgy {
                return L.t("Claude Code is installed — preselected for new sessions and Moss.",
                           "已检测到 Claude Code，默认用于新会话和 Moss。")
            }
        }
        return L.t("Used for new sessions and Moss.", "用于新会话和 Moss。")
    }

    private var launchPrerequisites: FirstRunLaunchGate.Prerequisites {
        FirstRunLaunchGate.Prerequisites.evaluate(
            cliAvailable: model.client != nil,
            plan: plan,
            selectedAgent: selectedAgent,
            mode: selectedMode,
            hostGateReady: hostGateReady == true,
            requireAllParts: !isRestartRepair
        )
    }

    private var doneSummary: some View {
        VStack(alignment: .center, spacing: 10) {
            HStack(spacing: 8) {
                MossIdentityPill(backend: selectedAgent, mode: selectedMode)
                if shortcut != .none {
                    Text(shortcut.display)
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(RoundedRectangle(cornerRadius: 6, style: .continuous)
                            .fill(scheme == .dark ? Color.white.opacity(0.08) : Color.black.opacity(0.055)))
                        .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous)
                            .strokeBorder(Color.primary.opacity(scheme == .dark ? 0.10 : 0.06), lineWidth: 0.5))
                }
            }
            if let status = slackStatus, status.connected {
                connectedSlackDonePill(status)
            }
            if live, firstRunLocked {
                if checkingLaunch {
                    HStack(spacing: 7) {
                        ProgressView().controlSize(.mini)
                        Text(L.t("Checking launch readiness…", "正在核对启动条件…"))
                            .font(.system(size: 12))
                            .foregroundStyle(.secondary)
                    }
                } else if !launchPrerequisites.isSatisfied {
                    let missing = launchPrerequisites.missingItems()
                    VStack(alignment: .leading, spacing: 7) {
                        ForEach(missing) { item in
                            HStack(alignment: .center, spacing: 8) {
                                Image(systemName: "exclamationmark.circle.fill")
                                    .font(.system(size: 12))
                                    .foregroundStyle(Theme.amberText(scheme))
                                Text(item.title)
                                    .font(.system(size: 11.5))
                                    .foregroundStyle(Theme.amberText(scheme))
                                    .fixedSize(horizontal: false, vertical: true)
                                Spacer(minLength: 4)
                                Button(L.t("Fix", "去完成")) {
                                    jumpToFix(item)
                                }
                                .buttonStyle(.plain)
                                .focusable(false)
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundStyle(Theme.brand)
                                .handCursor()
                            }
                        }
                    }
                    .padding(10)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill(Theme.amber.opacity(scheme == .dark ? 0.14 : 0.08)))
                    .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .strokeBorder(Theme.amber.opacity(scheme == .dark ? 0.28 : 0.22), lineWidth: 1))
                }
                if let launchProblem {
                    Text(launchProblem)
                        .font(.system(size: 12))
                        .foregroundStyle(Theme.amberText(scheme))
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }

    private func connectedSlackDonePill(_ status: SlackStatus) -> some View {
        let dark = scheme == .dark
        let botName = status.botDisplayName ?? status.botName ?? "Slack"
        let ownerLabel = friendlySlackOwnerLabel(status)

        return HStack(spacing: 7) {
            SlackAvatarImage(
                path: status.botAvatarPath,
                name: botName,
                size: 18,
                showSlackBadge: true
            )
            Circle()
                .fill(Theme.okText(scheme))
                .frame(width: 6, height: 6)
            Text(connectedSlackTitle(status))
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundStyle(.primary)
                .lineLimit(1)
                .truncationMode(.tail)

            if let ownerLabel {
                Text("·")
                    .font(.system(size: 11))
                    .foregroundStyle(.tertiary)
                SlackAvatarImage(
                    path: status.ownerAvatarPath,
                    name: status.ownerDisplayName ?? status.ownerUsername ?? ownerLabel,
                    size: 16,
                    showSlackBadge: false
                )
                Text(ownerLabel)
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
        }
        .padding(.horizontal, 12)
        .frame(height: 30)
        .background(Capsule().fill(.ultraThinMaterial))
        .background(Capsule().fill(Color.green.opacity(dark ? 0.12 : 0.08)))
        .overlay(
            Capsule().strokeBorder(Color.green.opacity(dark ? 0.28 : 0.22), lineWidth: 0.7)
        )
        .shadow(color: .black.opacity(dark ? 0.18 : 0.05), radius: 8, y: 2)
    }

    private func chooseAgent(_ next: AgentKind) {
        userPickedAgent = true
        selectedAgent = next
        model.defaultAgent = next
        guard live, let client = model.client else { return }
        Task {
            try? await client.setDefaultAgent(next)
            try? await client.setConfig(AgentKind.mossBackendConfigKey, next.rawValue)
        }
    }

    private func chooseEffort(_ next: SessionEffort) {
        userPickedEffort = true
        selectedEffort = next
        model.defaultEffort = next
        guard live, let client = model.client else { return }
        Task {
            try? await client.setDefaultEffort(next)
        }
    }

    private func chooseMode(_ next: MossMode) {
        if next == .host, selectedMode != .host, live {
            openHostSetupWindow()
            return
        }
        userPickedMode = true
        selectedMode = next
        guard live, let client = model.client else { return }
        Task {
            try? await client.setMossMode(next)
            if model.runtimeStarted {
                await model.refreshMossStatus()
            }
        }
    }

    private func maybeTriggerDoneCelebration() {
        guard live, flow.step == .done, subflow == .none, !celebratedDone else { return }
        if firstRunLocked, !launchPrerequisites.isSatisfied { return }
        celebratedDone = true
        WelcomeSound.finish()
        FullScreenCelebrationOverlay.fire(from: WelcomeWindow.currentWindow)
    }

    private func openHostSetupWindow() {
        enterSubflow(.hostSetup, forward: true)
    }

    private func enterSubflow(_ next: Subflow, forward: Bool) {
        if case .none = next {
            PermissionWindowArranger.resetDockState()
            WelcomeWindow.currentWindow?.level = .normal
        } else if case .hostSetup = next {
            WelcomeWindow.currentWindow?.level = .normal
        } else if case .slackSetup = next {
            PermissionWindowArranger.resetDockState()
        }
        persistWelcomeCheckpoint(withHostSetup: next != .none)
        subflowForward = forward
        // Single fixed window size (Raycast standard): calm 18pt glide + crossfade
        // in-place without resizing the NSWindow or sweeping a 960px frame at high speed.
        withAnimation(.easeOut(duration: 0.24)) {
            subflow = next
        }
    }

    private func exitToWelcome() {
        enterSubflow(.none, forward: false)
        WelcomeWindow.bringForward()
        guard live else { return }
        Task {
            await refreshSlackState()
            if selectedMode == .host {
                await refreshHostGate()
            }
        }
    }

    private func returnToHostFromSlack(refresh: Bool) {
        if refresh {
            hostRefreshTick += 1
        }
        enterSubflow(.hostSetup, forward: false)
    }

    private func persistWelcomeCheckpoint(withHostSetup: Bool) {
        guard live else { return }
        OnboardingResume(
            destination: withHostSetup ? .welcomeWithHostSetup : .welcome,
            welcomeStep: flow.step
        ).save(to: .standard)
    }

    private func saveHostFlag(_ key: String, _ on: Bool) {
        guard live, let client = model.client else { return }
        Task {
            try? await client.setConfig(key, on ? "true" : "false")
        }
    }

    private func loadAssistantDefaults() async {
        guard live, let client = model.client else { return }
        if !userPickedAgent,
           let rawAgent = try? await client.config("sessions.default_agent"),
           let saved = AgentKind(rawValue: rawAgent.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()) {
            selectedAgent = saved
            model.defaultAgent = saved
            userPickedAgent = true
        }
        if !userPickedEffort {
            let loadedEffort = await client.defaultEffort()
            selectedEffort = loadedEffort
            model.defaultEffort = loadedEffort
        }
        if !userPickedMode {
            let loadedMode = await client.mossMode()
            selectedMode = loadedMode
        }
        if let rawSleep = try? await client.config(HostReadiness.preventSleepKey) {
            preventSleep = HostReadiness.boolValue(rawSleep, default: false)
        }
        if let rawRestore = try? await client.config(HostReadiness.autoRestoreOnBootKey) {
            autoRestoreOnBoot = HostReadiness.boolValue(rawRestore, default: false)
        }
        if selectedMode == .host {
            await refreshHostGate()
        } else {
            hostGateReady = true
        }
    }

    private func refreshSlackState() async {
        guard live, let client = model.client else { return }
        async let slackStatusTask: SlackStatus? = try? client.slackStatus()
        async let slackOwnerTask: String? = try? client.config(SlackConfigSnapshot.ownerUserIdKey)
        let freshStatus = await slackStatusTask
        let freshOwner = await slackOwnerTask
        if let freshStatus {
            slackStatus = freshStatus
        }
        if let freshOwner {
            let trimmed = freshOwner.trimmingCharacters(in: .whitespacesAndNewlines)
            slackOwnerId = trimmed.isEmpty ? nil : trimmed
        }
    }

    private func refreshHostGate() async {
        guard live, let client = model.client else { return }
        async let readinessTask: HostReadiness? = try? client.hostCheck()
        async let slackStatusTask: SlackStatus? = try? client.slackStatus()
        async let slackOwnerTask: String? = try? client.config(SlackConfigSnapshot.ownerUserIdKey)
        let freshReadiness = await readinessTask
        let freshSlackStatus = await slackStatusTask
        let freshSlackOwner = await slackOwnerTask
        if let freshSlackStatus {
            slackStatus = freshSlackStatus
        }
        if let freshSlackOwner {
            let trimmed = freshSlackOwner.trimmingCharacters(in: .whitespacesAndNewlines)
            slackOwnerId = trimmed.isEmpty ? nil : trimmed
        }
        let fda = await FullDiskAccess.probeEffective(readiness: freshReadiness)
        if let fda {
            fullDiskAccess = fda.grant
            PermissionCenter.shared.syncFullDiskAccess(fda.grant)
        }
        var installedAgents: [AgentKind] = []
        if plan?.hasClaude == true { installedAgents.append(.claude) }
        if plan?.hasAgy == true { installedAgents.append(.agy) }
        let gate = HostModeGate.evaluate(
            readiness: freshReadiness,
            liveFullDiskAccess: fda?.grant ?? fullDiskAccess,
            installedAgents: installedAgents,
            slackStatus: freshSlackStatus ?? slackStatus,
            slackOwnerUserId: freshSlackOwner ?? slackOwnerId,
            deferBackgroundService: firstRunLocked
        )
        hostGateReady = gate.isReady
    }

    private func refreshPlan() async {
        guard live, let client = model.client else { return }
        if let fresh = try? await client.installPlan() {
            withAnimation(.spring(response: 0.35, dampingFraction: 0.8)) {
                plan = fresh
                if !userPickedAgent, fresh.agents != nil {
                    let preferred = fresh.preferredAgent
                    selectedAgent = preferred
                    model.defaultAgent = preferred
                }
            }
        }
        tick()
    }

    /// Connect, and on success move on by itself.
    private func connect() {
        guard let client = model.client else { return }
        connecting = true
        connectProblem = nil
        Task {
            do {
                try await client.installTools(deferDaemon: firstRunLocked)
                WelcomeSound.success()
            } catch {
                connectProblem = L.t("That didn't finish. Try again in a moment.", "没连上，稍等再试一次。")
            }
            await refreshPlan()
            connecting = false
            if toolsReady, !(firstRunLocked && (plan?.missingTmux == true || plan?.hasAnyReadyAgent == false)) {
                try? await Task.sleep(for: .milliseconds(650)) // let the ticks land
                if flow.step == .tools { move(forward: true) { $0.next() } }
            }
        }
    }

    /// The step's recommended thing, still to do: the main button does it.
    private enum Pending { case connect, notify, accessibility }

    private var pending: Pending? {
        guard live else { return nil }
        switch flow.step {
        case .tools:
            guard let plan, model.client != nil else { return nil }
            let ready = isRestartRepair ? plan.coreToolsReady : plan.isReady
            return ready ? nil : .connect
        case .startup:
            return [.allowed, .denied, .unavailable].contains(NotificationStatus.shared.auth) ? nil : .notify
        case .shortcut:
            return shortcut.tapKey != nil && !HotKeyCenter.shared.trust.allowed ? .accessibility : nil
        default:
            return nil
        }
    }

    private func doPending(_ p: Pending) {
        switch p {
        case .connect:
            connect()
        case .notify:
            asking = true
            Task {
                await NotificationStatus.shared.request()
                asking = false
                if flow.step == .startup { move(forward: true) { $0.next() } }
            }
        case .accessibility:
            asking = true
            let anchorWindow = WelcomeWindow.currentWindow
            Task { @MainActor in
                defer { asking = false }
                guard await HotKeyCenter.shared.askForAccessibility() else { return }
                PermissionWindowArranger.openSettingsBesideCurrentWindow(
                    url: Opener.accessibilitySettings,
                    preferredWindow: anchorWindow
                )
            }
        }
    }

    private var primaryStepBlocked: Bool {
        guard live, firstRunLocked else { return false }
        switch flow.step {
        case .tools:
            guard let plan else { return true }
            return pending == nil && (plan.missingTmux || !plan.hasAnyReadyAgent)
        case .assistant:
            return selectedAssistantBlocked || (selectedMode == .host && hostGateReady != true)
        case .done:
            return checkingLaunch || !launchPrerequisites.isSatisfied
        default:
            return false
        }
    }

    private func tick() {
        var done: Set<WelcomeFlow.Step> = []
        if toolsReady { done.insert(.tools) }
        if LoginItem.isEnabled, NotificationStatus.shared.auth == .allowed { done.insert(.startup) }
        flow.satisfied(done)
    }

    private func triedIt() {
        guard flow.step == .shortcut else { return }
        WelcomeSound.success()
        withAnimation(.spring(response: 0.3, dampingFraction: 0.55)) { shortcutHits += 1 }
    }

    // MARK: - Floating Dock Actions

    private var dockActions: some View {
        HStack(spacing: 10) {
            if flow.canGoBack, flow.step != .done {
                Button {
                    move(forward: false) { $0.back() }
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "chevron.left")
                            .font(.system(size: 10.5, weight: .semibold))
                        Text(L.t("Back", "上一步"))
                            .font(.system(size: 12.5, weight: .medium))
                    }
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 12)
                    .frame(height: 34)
                    .background(Capsule().fill(Color.primary.opacity(scheme == .dark ? 0.07 : 0.05)))
                    .contentShape(Capsule())
                }
                .buttonStyle(PressStyle())
                .focusable(false)
                .handCursor()
            }

            if flow.step == .done, !primaryStepBlocked {
                Button {
                    if live {
                        WelcomeSound.finish()
                        FullScreenCelebrationOverlay.fire(from: WelcomeWindow.currentWindow)
                    }
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "sparkles")
                            .font(.system(size: 11, weight: .semibold))
                        Text(L.t("Celebrate", "再放烟花"))
                            .font(.system(size: 12, weight: .medium))
                    }
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 11)
                    .frame(height: 34)
                    .background(Capsule().fill(Color.primary.opacity(scheme == .dark ? 0.07 : 0.05)))
                    .contentShape(Capsule())
                }
                .buttonStyle(PressStyle())
                .focusable(false)
                .handCursor()
            }

            if flow.step == .done, selectedMode == .host, !firstRunLocked, slackStatus?.connected != true {
                SoftButton(title: L.t("Connect Slack…", "连接 Slack…"),
                           icon: "bubble.left.and.bubble.right") {
                    WelcomeSound.finish()
                    openSlackWizard()
                }
            } else if pending != nil, !connecting, !asking, !(firstRunLocked && flow.step == .tools) {
                Button(L.t("Later", "以后再说")) { move(forward: true) { $0.skipStep() } }
                    .buttonStyle(.plain)
                    .focusable(false)
                    .font(.system(size: 12.5, weight: .medium))
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 6)
                    .fixedSize()
                    .handCursor()
                    .transition(.opacity)
            }

            WelcomeStandoutButton(title: primaryTitle, icon: primaryIcon, busy: connecting || asking || launching) {
                if let p = pending {
                    doPending(p)
                } else if flow.step == .done {
                    if firstRunLocked {
                        completeFirstRunLaunch()
                    } else {
                        WelcomeSound.finish()
                        close(openPanel: true)
                    }
                } else {
                    if flow.step == .assistant, !userPickedAgent {
                        chooseAgent(selectedAgent)
                    }
                    // Always advance strictly step-by-step so users can review every step's
                    // live configured state instead of silently skipping ahead to Done.
                    move(forward: true) { $0.next() }
                }
            }
            .disabled(connecting || asking || launching || primaryStepBlocked)
            .keyboardShortcut(.defaultAction)
        }
    }

    private func openSlackWizard() {
        enterSubflow(.slackSetup(initialOwnerId: slackOwnerId, returnToHost: false), forward: true)
    }

    private var primaryTitle: String {
        if connecting { return L.t("Connecting…", "正在连接…") }
        if launching { return L.t("Starting…", "正在启动…") }
        switch pending {
        case .connect: return L.t("Connect", "连接并继续")
        case .notify: return L.t("Allow", "允许提醒并继续")
        case .accessibility: return L.t("Allow", "去允许")
        case nil: break
        }
        return switch flow.step {
        case .welcome: L.t("Let's Go", "开始吧")
        case .done: firstRunLocked
            ? L.t("Start & Open Sessions", "启动并打开会话")
            : L.t("Open My Sessions", "打开我的会话")
        default: L.t("Continue", "继续")
        }
    }

    private var primaryIcon: String {
        switch pending {
        case .connect: "link"
        case .notify: "bell"
        case .accessibility: "arrow.up.forward.app"
        case nil: flow.step == .done ? "checkmark" : "arrow.right"
        }
    }

    private func move(forward: Bool, _ change: @escaping (inout WelcomeFlow) -> Void) {
        self.forward = forward
        moveGeneration &+= 1
        let generation = moveGeneration
        if forward { WelcomeSound.step() }
        // Exit swiftly as a single composited layer, swap with zero animation so
        // the old step is 100% gone, then rise the new step in cleanly.
        let exitDuration = reduceMotion ? 0.08 : 0.11
        withAnimation(.easeOut(duration: exitDuration)) { stepPhase = .exiting }
        DispatchQueue.main.asyncAfter(deadline: .now() + exitDuration + 0.01) {
            guard moveGeneration == generation else { return }
            var tx = Transaction(animation: nil)
            tx.disablesAnimations = true
            withTransaction(tx) {
                change(&flow)
                stepPhase = .entering
            }
            WelcomeWindow.currentStep = flow.step
            persistWelcomeCheckpoint(withHostSetup: subflow != .none)
            DispatchQueue.main.async {
                guard moveGeneration == generation else { return }
                enter()
            }
        }
    }

    private func enter() {
        let animation: Animation = reduceMotion ? .easeOut(duration: 0.12) : .spring(response: 0.34, dampingFraction: 0.88)
        withAnimation(animation) { stepPhase = .visible }
    }

    private func refreshLaunchReadiness() async {
        guard live, firstRunLocked else { return }
        checkingLaunch = true
        launchProblem = nil
        defer { checkingLaunch = false }
        await refreshPlan()
        if selectedMode == .host {
            await refreshHostGate()
        } else {
            hostGateReady = true
        }
    }

    private func jumpToFix(_ item: FirstRunLaunchGate.MissingItem) {
        let target = item.targetStep
        move(forward: false) { f in
            while f.step != target, f.canGoBack {
                f.back()
            }
        }
        if item.id == .hostSetup {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) {
                openHostSetupWindow()
            }
        }
    }

    private func completeFirstRunLaunch() {
        guard live, !launching, launchPrerequisites.isSatisfied, let client = model.client else { return }
        launching = true
        launchProblem = nil
        Task {
            do {
                try await client.finalizeFirstRunDaemon()
                WelcomeSound.finish()
                launching = false
                close(openPanel: true)
            } catch {
                launching = false
                launchProblem = L.t(
                    "Couldn't start the background service: \(AppModel.describe(error))",
                    "后台服务启动失败：\(AppModel.describe(error))"
                )
            }
        }
    }

    private func close(openPanel: Bool) {
        HostModeSetupWindow.close()
        SlackSetupWindow.close()
        OnboardingResume.clear(from: .standard)
        WelcomeFlow.markSeen(.standard)
        withAnimation(.easeIn(duration: 0.2)) { appeared = false }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) { finish(openPanel) }
    }

    // MARK: - Right: Glass Showcase Stage

    private var stage: some View {
        WelcomeGlassStageCard(accent: activeMood.primary, cornerRadius: 20) {
            WelcomeStage(
                step: flow.step,
                dark: scheme == .dark,
                hits: shortcutHits,
                shortcut: shortcut,
                ready: toolsReady,
                agent: selectedAgent,
                mode: selectedMode,
                still: live ? nil : 2.0
            )
            .id(flow.step)
            .transition(.identity)
            .compositingGroup()
            .scaleEffect(isStepVisible ? 1 : (reduceMotion ? 1 : 0.96))
            .opacity(isStepVisible ? 1 : 0)
        }
    }
}

// MARK: - Motion

private struct CalmPageSlideModifier: ViewModifier {
    let xOffset: CGFloat
    let opacity: Double

    func body(content: Content) -> some View {
        content
            .compositingGroup()
            .offset(x: xOffset)
            .opacity(opacity)
    }
}

extension AnyTransition {
    /// Calm Raycast-grade page transition: short directional glide (18pt default)
    /// + opacity crossfade inside a single compositing group (no scaling blur or
    /// border ghosting). Avoids full-width `.move(edge:)` which sweeps a 960pt
    /// window across the screen at high speed.
    static func calmPageSlide(forward: Bool, distance: CGFloat = 18, reduceMotion: Bool = false) -> AnyTransition {
        if reduceMotion { return .opacity }
        let enterOffset: CGFloat = forward ? distance : -distance
        let exitOffset: CGFloat = forward ? -distance * 0.65 : distance * 0.65
        return .asymmetric(
            insertion: .modifier(
                active: CalmPageSlideModifier(xOffset: enterOffset, opacity: 0),
                identity: CalmPageSlideModifier(xOffset: 0, opacity: 1)
            ),
            removal: .modifier(
                active: CalmPageSlideModifier(xOffset: exitOffset, opacity: 0),
                identity: CalmPageSlideModifier(xOffset: 0, opacity: 1)
            )
        )
    }
}

private extension View {
    /// Rises in from below and the side you're going, after `order` beats;
    /// exits rapidly in one composited group with zero delay so old/new steps never overlap.
    func rise(_ phase: WelcomeView.StepPhase, order: Int, forward: Bool, reduceMotion: Bool = false) -> some View {
        let isVisible = phase == .visible
        let xOffset: CGFloat = {
            if isVisible || reduceMotion { return 0 }
            switch phase {
            case .entering: return forward ? 14 : -14
            case .exiting: return forward ? -10 : 10
            case .visible: return 0
            }
        }()
        let yOffset: CGFloat = (!isVisible && !reduceMotion && phase == .entering) ? 5 : 0
        let animation: Animation? = {
            switch phase {
            case .entering:
                return nil
            case .exiting:
                return .easeOut(duration: reduceMotion ? 0.08 : 0.11)
            case .visible:
                return reduceMotion
                    ? .easeOut(duration: 0.12)
                    : .spring(response: 0.34, dampingFraction: 0.88).delay(Double(order) * 0.035)
            }
        }()
        return self
            .compositingGroup()
            .opacity(isVisible ? 1 : 0)
            .offset(x: xOffset, y: yOffset)
            .animation(animation, value: phase)
    }
}

/// Soft system sounds for the welcome, like Raycast's: a pop forward, a
/// chime when something got done, a flourish at the end. Silent when
/// "Play user interface sound effects" is off.
@MainActor
enum WelcomeSound {
    private static var enabled: Bool {
        (UserDefaults(suiteName: ".GlobalPreferences")?.object(forKey: "com.apple.sound.uiaudio.enabled") as? Int) != 0
    }

    private static func play(_ name: String, volume: Float) {
        guard enabled, let s = NSSound(named: NSSound.Name(name))?.copy() as? NSSound else { return }
        s.volume = volume
        s.play()
    }

    static func step() { play("Pop", volume: 0.18) }
    static func success() { play("Glass", volume: 0.25) }
    static func finish() { play("Hero", volume: 0.22) }
}

// MARK: - Pieces

/// The main button: tall, in the brand colour, with a gentle press.
private struct BigButton: View {
    let title: String
    let icon: String
    var busy = false
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 7) {
                if busy { ProgressView().controlSize(.small) }
                Text(title).font(.system(size: 14, weight: .semibold)).lineLimit(1).fixedSize()
                if !busy { Image(systemName: icon).font(.system(size: 12, weight: .bold)) }
            }
            .foregroundStyle(.white)
            .padding(.horizontal, 18)
            .frame(height: 38)
            .background(Capsule().fill(Theme.brand.opacity(hovering ? 0.9 : 1)))
            .shadow(color: Theme.brand.opacity(0.35), radius: hovering ? 10 : 6, y: 3)
            .contentShape(Capsule())
        }
        .buttonStyle(PressStyle())
        .focusable(false)
        .handCursor()
        .delayedHover { inside in withAnimation(.easeOut(duration: 0.15)) { hovering = inside } }
    }
}

/// A tactile glass choice card adapted for the atmospheric Welcome canvas.
private struct ChoiceCard<Content: View>: View {
    var padding: CGFloat = 13
    @ViewBuilder let content: () -> Content
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let dark = scheme == .dark
        content()
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .fill(dark ? Color.white.opacity(0.055) : Color.white.opacity(0.76))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .strokeBorder(
                        LinearGradient(
                            colors: dark
                                ? [Color.white.opacity(0.14), Color.white.opacity(0.05)]
                                : [Color.white, Color.black.opacity(0.07)],
                            startPoint: .top,
                            endPoint: .bottom
                        ),
                        lineWidth: 0.8
                    )
            )
            .shadow(color: .black.opacity(dark ? 0.16 : 0.04), radius: 8, y: 2)
    }
}

/// The workspace: a folder, or the last one used, validated via `client.checkDirectories`.
private struct WorkspaceChoice: View {
    let model: AppModel
    var live: Bool = true
    @AppStorage(NewSession.workspaceKey) private var workspace = ""
    @State private var request = UUID()
    @State private var checking = false
    @State private var validationError: String?
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                Image(systemName: workspace.isEmpty ? "folder" : "folder.fill")
                    .font(.system(size: 18))
                    .foregroundStyle(Theme.brand)
                    .frame(width: 22)
                Text(workspace.isEmpty ? L.t("The folder I used last", "上次用的目录") : (workspace as NSString).lastPathComponent)
                    .font(.system(size: 13, weight: .semibold))
                    .lineLimit(1)
                if !workspace.isEmpty {
                    HStack(spacing: 3) {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.system(size: 10, weight: .semibold))
                        Text(L.t("Configured", "已配置"))
                            .font(.system(size: 10, weight: .semibold))
                    }
                    .foregroundStyle(Theme.okText(scheme))
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Capsule().fill(Color.green.opacity(scheme == .dark ? 0.16 : 0.10)))
                    .fixedSize()
                }
                Spacer(minLength: 6)
                SoftButton(title: workspace.isEmpty ? L.t("Choose…", "选择…") : L.t("Change…", "换一个…"),
                           icon: Icons.chooseFolder) { choose() }
                    .disabled(checking)
            }
            if checking {
                HStack(spacing: 6) {
                    ProgressView().controlSize(.mini)
                    Text(L.t("Checking working folder…", "正在检查工作目录…"))
                        .font(.system(size: 11))
                        .foregroundStyle(.secondary)
                }
                .padding(.leading, 32)
            } else {
                // The whole path on its own line: long ones wrap once, then
                // lose their middle, never their ends.
                Text(workspace.isEmpty ? L.t("Or pick a workspace to always start in.", "也可以选一个固定的工作区。")
                                       : Grouping.tilde(workspace, home: NSHomeDirectory()))
                    .font(.system(size: 11, design: workspace.isEmpty ? .default : .monospaced))
                    .foregroundStyle(Theme.caption)
                    .lineLimit(2)
                    .truncationMode(.middle)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 32)
            }

            if let validationError {
                HStack(alignment: .top, spacing: 6) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(Theme.amberText(scheme))
                        .padding(.top, 1)
                    Text(validationError)
                        .font(.system(size: 11))
                        .foregroundStyle(Theme.amberText(scheme))
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(.leading, 32)
                .transition(.opacity)
            }
        }
        .onDisappear { request = UUID() }
    }

    private func choose() {
        let token = UUID()
        request = token
        FilePicker.choose(.folder, from: NSApp.keyWindow, startingAt: workspace.isEmpty ? nil : workspace,
                          message: L.t("New sessions will start here.", "以后新会话都从这里开始。"),
                          prompt: L.t("Use This Folder", "用这个目录")) { path in
            guard request == token else { return }
            guard live, let client = model.client else {
                validationError = nil
                withAnimation(.spring(response: 0.35, dampingFraction: 0.8)) { workspace = path }
                return
            }
            // During first-run onboarding before `model.refresh()` has populated
            // snapshot capabilities, probe the CLI with `workingDirectory: 1`.
            let hadKnownCap = model.cliCapabilities.checksWorkingDirectory
            let capabilities = hadKnownCap ? model.cliCapabilities : CLICapabilities(workingDirectory: 1)
            checking = true
            validationError = nil
            Task { @MainActor in
                do {
                    let checks = try await client.checkDirectories([path], capabilities: capabilities)
                    guard request == token else { return }
                    checking = false
                    guard let check = checks.first, check.approvedForNewSession, let canonical = check.canonical else {
                        validationError = checks.first?.explanation ?? WorkingDirectoryReason.unavailable.explanation
                        return
                    }
                    validationError = nil
                    withAnimation(.spring(response: 0.35, dampingFraction: 0.8)) { workspace = canonical }
                } catch {
                    guard request == token else { return }
                    checking = false
                    let desc = AppModel.describe(error)
                    if !hadKnownCap && desc.localizedCaseInsensitiveContains("unrecognized") {
                        validationError = nil
                        withAnimation(.spring(response: 0.35, dampingFraction: 0.8)) { workspace = path }
                    } else {
                        validationError = desc
                    }
                }
            }
        }
    }
}

/// Which terminal sessions open in.
private struct TerminalChoice: View {
    let prefs: TerminalPrefs

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "macwindow").font(.system(size: 16)).foregroundStyle(Theme.brand).frame(width: 22)
            Text(L.t("Open sessions in", "会话在这里打开")).font(.system(size: 13, weight: .semibold))
            Spacer(minLength: 6)
            TerminalPicker(prefs: prefs)
        }
    }
}

/// The shortcut, already set to double Control; change it right here, and
/// try it: the stage plays along.
private struct ShortcutChoice: View {
    let tried: Bool
    @Binding var shortcut: PanelShortcut
    var accessibilityAllowedOverride: Bool? = nil
    var dragTargetOverride: PermissionDragTarget? = nil
    @Environment(\.demoPermissionDragTargets) private var demoDragTargets

    private var trustAllowed: Bool {
        accessibilityAllowedOverride ?? HotKeyCenter.shared.trust.allowed
    }

    private var dragTarget: PermissionDragTarget {
        dragTargetOverride
            ?? demoDragTargets[.accessibility]
            ?? PermissionDragCache.resolve(
                for: .accessibility,
                bundleURL: Bundle.main.bundleURL,
                cliPath: nil
            )
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HotKeyRecorder(onSave: { shortcut = $0 }, large: true)
            if shortcut.tapKey != nil, !trustAllowed {
                if dragTarget.isDraggable {
                    DraggablePermissionTargetView(
                        target: dragTarget,
                        style: .compact,
                        dockSide: PermissionDockState.shared.side,
                        settingsAdjacent: PermissionDockState.shared.settingsAdjacent
                    )
                        .compositingGroup()
                        .transition(.opacity)
                } else {
                    Label(L.t("macOS asks you to allow this once.", "macOS 需要你允许一次，点下面的按钮就好。"),
                          systemImage: "hand.raised.fill")
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                        .transition(.opacity)
                }
            } else if shortcut != .none {
                Label(tried ? L.t("Nice, that's it. Again?", "成功！再按一次试试？")
                            : L.t("Try it now: \(shortcut.spoken).", "现在就试试：\(shortcut.spoken)。"),
                      systemImage: tried ? "checkmark.circle.fill" : "hand.point.up.left")
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(tried ? Color.green : Color.secondary)
                    .transition(.opacity)
            }
        }
        .animation(.spring(response: 0.35, dampingFraction: 0.85), value: trustAllowed)
        .animation(.spring(response: 0.35, dampingFraction: 0.85), value: shortcut)
    }
}

/// Open at login (default-enabled only on brand-new first-run installs, A8),
/// notifications, and compact Host Mac readiness when Host mode was chosen.
private struct StartupChoice: View {
    let live: Bool
    var autoEnableLoginOnAppear: Bool
    var isHostMode: Bool
    var fullDiskAccess: Grant
    var cliPath: String?
    var fdaDragOverride: PermissionDragTarget?
    @Binding var preventSleep: Bool
    @Binding var autoRestoreOnBoot: Bool
    var onPreventSleep: (Bool) -> Void
    var onAutoRestore: (Bool) -> Void

    @State private var openAtLogin: Bool
    /// A change is on its way to the system: the switch waits for it.
    @State private var loginBusy = false
    @Environment(\.colorScheme) private var scheme
    @Environment(\.demoPermissionDragTargets) private var demoDragTargets
    private var status: NotificationStatus { NotificationStatus.shared }

    init(
        live: Bool,
        autoEnableLoginOnAppear: Bool = false,
        isHostMode: Bool = false,
        fullDiskAccess: Grant = .unknown,
        cliPath: String? = nil,
        fdaDragOverride: PermissionDragTarget? = nil,
        preventSleep: Binding<Bool>,
        autoRestoreOnBoot: Binding<Bool>,
        onPreventSleep: @escaping (Bool) -> Void = { _ in },
        onAutoRestore: @escaping (Bool) -> Void = { _ in }
    ) {
        self.live = live
        self.autoEnableLoginOnAppear = autoEnableLoginOnAppear
        self.isHostMode = isHostMode
        self.fullDiskAccess = fullDiskAccess
        self.cliPath = cliPath
        self.fdaDragOverride = fdaDragOverride
        self._preventSleep = preventSleep
        self._autoRestoreOnBoot = autoRestoreOnBoot
        self.onPreventSleep = onPreventSleep
        self.onAutoRestore = onAutoRestore
        self._openAtLogin = State(initialValue: live ? LoginItem.isEnabled : true)
    }

    private var fdaDragTarget: PermissionDragTarget? {
        guard isHostMode, fullDiskAccess != .allowed else { return nil }
        let target = fdaDragOverride
            ?? demoDragTargets[.fullDiskAccess]
            ?? PermissionDragCache.resolve(
                for: .fullDiskAccess,
                bundleURL: Bundle.main.bundleURL,
                cliPath: cliPath
            )
        return target.isDraggable ? target : nil
    }

    var body: some View {
        VStack(spacing: 10) {
            ChoiceCard(padding: 12) {
                HStack(spacing: 10) {
                    Image(systemName: "power").foregroundStyle(Theme.brand).frame(width: 22)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(L.t("Open at login", "开机自动打开")).font(.system(size: 13, weight: .semibold))
                        Text(L.t("Waits quietly in the menu bar", "静静待在菜单栏里")).font(.system(size: 11)).foregroundStyle(Theme.caption)
                    }
                    Spacer()
                    Toggle("", isOn: $openAtLogin)
                        .toggleStyle(.switch).labelsHidden().controlSize(.small).cursor(.pointingHand)
                        .disabled(loginBusy)
                        .onChange(of: openAtLogin) { _, on in apply(on) }
                }
            }
            ChoiceCard(padding: 12) {
                HStack(spacing: 10) {
                    Image(systemName: "bell.badge").foregroundStyle(Theme.brand).frame(width: 22)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(L.t("Allow notifications", "允许系统通知")).font(.system(size: 13, weight: .semibold))
                        Text(L.t("When a session needs you or stops", "会话等你或断了时提醒")).font(.system(size: 11)).foregroundStyle(Theme.caption)
                    }
                    Spacer()
                    switch status.auth {
                    case .allowed:
                        HStack(spacing: 4) {
                            Image(systemName: "checkmark.circle.fill")
                                .font(.system(size: 14, weight: .semibold))
                                .foregroundStyle(Theme.okText(scheme))
                            Text(L.t("Allowed", "已允许"))
                                .font(.system(size: 11.5, weight: .medium))
                                .foregroundStyle(Theme.okText(scheme))
                        }
                        .transition(.scale.combined(with: .opacity))
                    case .denied:
                        SoftButton(title: L.t("Settings", "去设置"), icon: "gearshape") { NotificationStatus.openSystemSettings() }
                    default:
                        Text(L.t("Not yet", "还没允许")).font(.system(size: 12)).foregroundStyle(.tertiary)
                    }
                }
                .animation(.spring(response: 0.35, dampingFraction: 0.6), value: status.auth)
            }
            if isHostMode {
                ChoiceCard(padding: 0) {
                    VStack(alignment: .leading, spacing: 0) {
                        HStack(spacing: 10) {
                            Image(systemName: "internaldrive").foregroundStyle(Theme.brand).frame(width: 22)
                            Text(L.t("Full Disk Access", "完全磁盘访问权限"))
                                .font(.system(size: 13, weight: .semibold))
                            Spacer(minLength: 4)
                            if fullDiskAccess == .allowed {
                                HStack(spacing: 4) {
                                    Image(systemName: "checkmark.circle.fill")
                                        .font(.system(size: 14, weight: .semibold))
                                        .foregroundStyle(Theme.okText(scheme))
                                    Text(L.t("Allowed", "已允许"))
                                        .font(.system(size: 11.5, weight: .medium))
                                        .foregroundStyle(Theme.okText(scheme))
                                }
                            } else {
                                SoftButton(title: L.t("Allow", "去允许"), icon: "lock.open", prominent: true) {
                                    if live {
                                        PermissionWindowArranger.openSettingsBesideCurrentWindow(
                                            url: Opener.fullDiskAccessSettings,
                                            preferredWindow: WelcomeWindow.currentWindow
                                        )
                                    }
                                }
                                .tip(L.t("Privacy & Security › Full Disk Access", "隐私与安全性 › 完全磁盘访问权限"))
                            }
                        }
                        .padding(.horizontal, 12)
                        .padding(.vertical, 10)
                        .frame(minHeight: 44)
                        if let fdaDragTarget {
                            DraggablePermissionTargetView(
                                target: fdaDragTarget,
                                style: .compact,
                                dockSide: PermissionDockState.shared.side,
                                settingsAdjacent: PermissionDockState.shared.settingsAdjacent
                            )
                            .padding(.horizontal, 12)
                            .padding(.bottom, 10)
                        }
                        Rectangle().fill(Color.primary.opacity(0.06)).frame(height: 1).padding(.horizontal, 12)
                        HStack(spacing: 10) {
                            Image(systemName: "cup.and.saucer").foregroundStyle(.secondary).frame(width: 22)
                            Text(L.t("Keep Mac awake", "防止 Mac 休眠"))
                                .font(.system(size: 13, weight: .semibold))
                            Spacer(minLength: 4)
                            Toggle("", isOn: $preventSleep)
                                .toggleStyle(.switch).labelsHidden().controlSize(.small).cursor(.pointingHand)
                                .onChange(of: preventSleep) { _, on in onPreventSleep(on) }
                        }
                        .padding(.horizontal, 12)
                        .padding(.vertical, 10)
                        .frame(minHeight: 44)
                        Rectangle().fill(Color.primary.opacity(0.06)).frame(height: 1).padding(.horizontal, 12)
                        HStack(spacing: 10) {
                            Image(systemName: "arrow.triangle.2.circlepath").foregroundStyle(.secondary).frame(width: 22)
                            Text(L.t("Auto-restore after restart", "重启后自动恢复会话"))
                                .font(.system(size: 13, weight: .semibold))
                            Spacer(minLength: 4)
                            Toggle("", isOn: $autoRestoreOnBoot)
                                .toggleStyle(.switch).labelsHidden().controlSize(.small).cursor(.pointingHand)
                                .onChange(of: autoRestoreOnBoot) { _, on in onAutoRestore(on) }
                        }
                        .padding(.horizontal, 12)
                        .padding(.vertical, 10)
                        .frame(minHeight: 44)
                    }
                }
                .compositingGroup()
                .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
        .animation(.easeOut(duration: 0.2), value: isHostMode)
        .onAppear {
            guard live else { return }
            openAtLogin = LoginItem.isEnabled
            Task {
                let current = await LoginItem.refresh()
                if !current && autoEnableLoginOnAppear {
                    try? await LoginItem.set(true)
                }
                openAtLogin = LoginItem.isEnabled
            }
            Task { await status.refresh() }
        }
    }

    private func apply(_ on: Bool) {
        guard live, on != LoginItem.isEnabled, !loginBusy else { return }
        loginBusy = true
        Task {
            try? await LoginItem.set(on)
            openAtLogin = LoginItem.isEnabled
            loginBusy = false
        }
    }
}

/// Mo: in or not, and whether it speaks up.
private struct MoChoice: View {
    var alreadyEnabledOnEntry: Bool = false
    @AppStorage(PetController.enabledKey) private var enabled = false
    @AppStorage(VoiceMode.key) private var voice = VoiceMode.off.rawValue

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                pill(
                    alreadyEnabledOnEntry ? L.t("Keep on", "保持开启") : L.t("Yes, invite it", "好呀，请它来"),
                    on: enabled
                ) { set(true) }
                pill(
                    alreadyEnabledOnEntry ? L.t("Turn off for now", "暂时关闭") : L.t("Not now", "先不用"),
                    on: !enabled
                ) { set(false) }
            }
            if enabled {
                ChoiceCard {
                    VStack(alignment: .leading, spacing: 10) {
                        Label(L.t("When something needs you, it…", "有事的时候，它会…"), systemImage: "speaker.wave.2")
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(.primary)
                        SlidingPicker(selection: $voice, options: [
                            (VoiceMode.off.rawValue, L.t("Stay quiet", "安静示意")),
                            (VoiceMode.chime.rawValue, L.t("Chime", "叮一声")),
                            (VoiceMode.speak.rawValue, L.t("Say it", "说出来")),
                        ])
                        .frame(maxWidth: .infinity)
                        .onChange(of: voice) { _, _ in changed() }
                    }
                }
                .compositingGroup()
                .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
        .animation(.spring(response: 0.35, dampingFraction: 0.85), value: enabled)
    }

    private func pill(_ title: String, on: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.system(size: 13, weight: on ? .semibold : .regular))
                .foregroundStyle(on ? Color.white : Color.primary)
                .padding(.horizontal, 14)
                .frame(height: 32)
                .background(Capsule().fill(on ? Theme.brand : Color.primary.opacity(0.06)))
                .contentShape(Capsule())
        }
        .buttonStyle(PressStyle())
        .focusable(false)
        .handCursor()
    }

    private func set(_ on: Bool) {
        enabled = on
        changed()
    }

    private func changed() {
        NotificationCenter.default.post(name: PetController.settingsChanged, object: nil)
    }
}

/// Raycast-grade segmented step progress bar across the top of Welcome's left pane.
/// Each step is a clean slim capsule: completed steps softly filled, the active step
/// lit in brand coral, and upcoming steps quiet hairlines.
private struct WelcomeSegmentedProgress: View {
    let flow: WelcomeFlow
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 4) {
            ForEach(WelcomeFlow.Step.allCases, id: \.self) { s in
                Capsule()
                    .fill(fill(s))
                    .frame(height: s == flow.step ? 4 : 3)
            }
        }
        .animation(.spring(response: 0.32, dampingFraction: 0.84), value: flow.step)
        .accessibilityLabel(L.t("Step \(flow.progress.0) of \(flow.progress.1)", "第 \(flow.progress.0) 步，共 \(flow.progress.1) 步"))
    }

    private func fill(_ s: WelcomeFlow.Step) -> Color {
        if s == flow.step { return Theme.brand }
        if s.rawValue < flow.step.rawValue {
            return Theme.brand.opacity(scheme == .dark ? 0.45 : 0.38)
        }
        return Color.primary.opacity(scheme == .dark ? 0.12 : 0.10)
    }
}

// MARK: - The window

/// The welcome's window: shown once at first launch (fading in), or from
/// Settings › About. It fades out when you're done, then the panel opens.
@MainActor
enum WelcomeWindow {
    private static var window: NSWindow?
    private static var closeObserver: NSObjectProtocol?
    /// What "Open My Sessions" opens; set by the app delegate.
    static var openPanel: () -> Void = {}
    /// Invoked once first-run onboarding completes and all prerequisites + daemon
    /// launch succeeded, unlocking the app's background runtime.
    static var onOnboardingComplete: ((_ openPanel: Bool) -> Void)?
    /// While the welcome is up, the shortcut proves itself here instead of opening the panel.
    static var onShortcut: (() -> Void)?
    /// Set to `true` during app termination (e.g. macOS "Quit & Reopen" after
    /// granting Full Disk Access) so closing windows preserves the onboarding
    /// resume checkpoint instead of marking Welcome as finished.
    static var appIsTerminating = false
    static var currentStep: WelcomeFlow.Step = .welcome
    static var isShown: Bool { window != nil }
    static var currentWindow: NSWindow? { window }
    private static var activeFirstRunLocked = false
    private static var completedOnboarding = false

    static func show(
        model: AppModel,
        start: WelcomeFlow.Step = .welcome,
        openHostSetupOnAppear: Bool = false,
        firstRunLocked: Bool = false,
        isRestartRepair: Bool = false
    ) {
        if let window {
            bring(window)
            return
        }
        currentStep = start
        activeFirstRunLocked = firstRunLocked
        completedOnboarding = false
        let initialSize = WelcomeView.size
        let w = NSWindow(contentRect: NSRect(origin: .zero, size: initialSize),
                         styleMask: [.titled, .closable, .fullSizeContentView], backing: .buffered, defer: false)
        w.titlebarAppearsTransparent = true
        w.titleVisibility = .hidden
        w.isReleasedWhenClosed = false
        w.animationBehavior = .none
        w.title = L.t("Welcome to cc-moss", "欢迎使用 cc-moss")
        w.standardWindowButton(.miniaturizeButton)?.isHidden = true
        w.standardWindowButton(.zoomButton)?.isHidden = true
        let host = NSHostingView(rootView: WelcomeView(
            model: model,
            start: start,
            openHostSetupOnAppear: openHostSetupOnAppear,
            firstRunLocked: firstRunLocked,
            isRestartRepair: isRestartRepair
        ) { open in
            let wasLocked = activeFirstRunLocked
            completedOnboarding = true
            close()
            if wasLocked {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) {
                    onOnboardingComplete?(open)
                }
            } else if open {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { openPanel() }
            }
        })
        // No title-bar inset: the view fills the window to its edge.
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
                PermissionWindowArranger.resetDockState()
                if let observer = closeObserver {
                    NotificationCenter.default.removeObserver(observer)
                    closeObserver = nil
                }
                if FirstRunLaunchGate.shouldMarkSeenOnWindowClose(
                    firstRunLocked: activeFirstRunLocked,
                    completedOnboarding: completedOnboarding,
                    appIsTerminating: appIsTerminating
                ) {
                    WelcomeFlow.markSeen(.standard)
                    OnboardingResume.clear(from: .standard)
                }
                activeFirstRunLocked = false
                completedOnboarding = false
                window = nil
                onShortcut = nil
            }
        }
        window = w
        bring(w)
    }

    static func resize(to targetSize: CGSize, animated: Bool = true) {
        PermissionWindowArranger.resizeCentered(window, to: targetSize, animated: animated)
    }

    /// Back in front, e.g. after allowing something in System Settings.
    static func bringForward() {
        if let window { bring(window) }
    }

    private static func bring(_ w: NSWindow) {
        NSApp.activate(ignoringOtherApps: true)
        w.makeKeyAndOrderFront(nil)
    }

    static func close() {
        window?.close()
    }
}

/// 中 / EN at the top of the welcome: switches the whole app (and the
/// terminal's cc-moss, which shares the setting) right away.
private struct LanguageSwitch: View {
    let client: MossClient?
    @Environment(\.colorScheme) private var scheme
    private var lang: Lang { LanguageState.shared.lang }

    var body: some View {
        HStack(spacing: 0) {
            item("中", .zh)
            item("EN", .en)
        }
        .padding(2)
        .background(Capsule().fill(Color.primary.opacity(0.06)))
        .accessibilityLabel(L.t("Language", "语言"))
    }

    private func item(_ title: String, _ target: Lang) -> some View {
        let on = lang == target
        return Button {
            guard !on else { return }
            Task { try? await LanguageState.shared.choose(target == .zh ? .zh : .en, client: client) }
        } label: {
            Text(title)
                .font(.system(size: 11, weight: on ? .semibold : .regular))
                .foregroundStyle(on ? Color.primary : Color.secondary)
                .frame(width: 30, height: 20)
                .background(Capsule().fill(on ? Theme.raised(scheme) : .clear))
                .shadow(color: .black.opacity(on ? 0.08 : 0), radius: 1, y: 0.5)
                .contentShape(Capsule())
        }
        .buttonStyle(PressStyle())
        .focusable(false)
        .handCursor()
        .animation(.easeOut(duration: 0.15), value: on)
    }
}
