import AppKit
import MossKit
import SwiftUI

/// Dedicated standalone 3-step Slack setup window (`Create App` → `Credentials` → `Verify & Ready`).
/// Keeps setup calm, side-by-side with the browser, and verified until online.
@MainActor
enum SlackSetupWindow {
    nonisolated static let size = CGSize(width: 560, height: 656)

    private static var window: NSWindow?
    private static var closeObserver: NSObjectProtocol?
    private static var onReadyHandler: (@MainActor () -> Void)?

    static var currentWindow: NSWindow? { window }
    static var isShown: Bool { window != nil }

    static func show(
        model: AppModel,
        initialOwnerId: String? = nil,
        onReady: @escaping @MainActor () -> Void = {}
    ) {
        onReadyHandler = onReady
        if let existing = window {
            bringForward()
            _ = existing
            return
        }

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
        w.title = L.t("Connect Slack", "连接 Slack")
        w.standardWindowButton(.miniaturizeButton)?.isHidden = true
        w.standardWindowButton(.zoomButton)?.isHidden = true

        let host = NSHostingView(
            rootView: SlackSetupWizardView(
                model: model,
                initialOwnerId: initialOwnerId,
                canvasHeight: clampedHeight,
                onCancel: { close() },
                onReady: {
                    let appModel = model
                    SlackPresenceMonitor.shared.refresh(using: appModel.client) { [weak appModel] in appModel?.stateDir }
                    let callback = onReadyHandler
                    onReadyHandler = nil
                    callback?()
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
                window = nil
                onReadyHandler = nil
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

/// 3-step guided Slack setup view hosted inside `SlackSetupWindow`, inside
/// `WelcomeWindow`'s single-window subflow stack, or in off-screen renders.
struct SlackSetupWizardView: View {
    let model: AppModel
    var initialOwnerId: String? = nil
    /// When embedded inside Welcome or Host Setup, shows a Raycast-style top
    /// back breadcrumb (`← <title> › Connect Slack`) instead of a second window.
    var embeddedBreadcrumbTitle: String? = nil
    /// When true (embedded inside the 960×640 Welcome canvas), renders a
    /// balanced 2-column Raycast split (left Slack bridge artwork + vertical
    /// 3-step rail, right focused workspace) instead of a centered single column.
    var wideCanvas: Bool = false
    /// Effective window height when shown in compact standalone/host-setup mode.
    var canvasHeight: CGFloat = SlackSetupWindow.size.height
    /// Resolves the hosting NSWindow so the optional Pin-on-top toggle works in
    /// both standalone and embedded single-window flows.
    var hostWindowProvider: @MainActor () -> NSWindow? = { SlackSetupWindow.currentWindow }
    var demoStep: SlackSetupStep? = nil
    var demoDraft: SlackSetupDraft? = nil
    var demoChecklist: SlackVerifyChecklist? = nil
    var demoStatus: SlackStatus? = nil
    var onCancel: () -> Void = {}
    var onReady: () -> Void = {}

    private static let slackAppsURL = URL(string: "https://api.slack.com/apps?new_app=1")!

    @State private var step: SlackSetupStep
    @State private var stepForward = true
    @State private var draft: SlackSetupDraft
    @State private var submittedOwnerId: String
    @State private var step2Error: String?
    @State private var pinnedOnTop = false

    @State private var copiedTemplate = false
    @State private var copyTask: Task<Void, Never>?

    @State private var checklist: SlackVerifyChecklist
    @State private var verifiedStatus: SlackStatus?
    @State private var credentialsSavedInRun = false
    @State private var verifyRunID = 0
    @State private var verifyNeedsSave = true
    @State private var recheckingScopes = false
    @State private var celebratedReady = false

    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var stepTransition: AnyTransition {
        .calmPageSlide(forward: stepForward, distance: 18, reduceMotion: reduceMotion)
    }

    private func transitionStep(to next: SlackSetupStep) {
        stepForward = next.rawValue >= step.rawValue
        if reduceMotion {
            step = next
        } else {
            withAnimation(.easeOut(duration: 0.24)) {
                step = next
            }
        }
    }

    init(
        model: AppModel,
        initialOwnerId: String? = nil,
        embeddedBreadcrumbTitle: String? = nil,
        wideCanvas: Bool = false,
        canvasHeight: CGFloat = SlackSetupWindow.size.height,
        hostWindowProvider: @escaping @MainActor () -> NSWindow? = { SlackSetupWindow.currentWindow },
        demoStep: SlackSetupStep? = nil,
        demoDraft: SlackSetupDraft? = nil,
        demoChecklist: SlackVerifyChecklist? = nil,
        demoStatus: SlackStatus? = nil,
        onCancel: @escaping () -> Void = {},
        onReady: @escaping () -> Void = {}
    ) {
        self.model = model
        self.initialOwnerId = initialOwnerId
        self.embeddedBreadcrumbTitle = embeddedBreadcrumbTitle
        self.wideCanvas = wideCanvas
        self.canvasHeight = canvasHeight
        self.hostWindowProvider = hostWindowProvider
        self.demoStep = demoStep
        self.demoDraft = demoDraft
        self.demoChecklist = demoChecklist
        self.demoStatus = demoStatus
        self.onCancel = onCancel
        self.onReady = onReady
        let cleanOwner = initialOwnerId?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        _step = State(initialValue: demoStep ?? .createApp)
        _draft = State(initialValue: demoDraft ?? SlackSetupDraft(ownerUserId: cleanOwner))
        _submittedOwnerId = State(initialValue: demoDraft?.trimmedOwnerUserId ?? cleanOwner)
        _checklist = State(initialValue: demoChecklist ?? .initial())
        _verifiedStatus = State(initialValue: demoStatus)
    }

    private var isDemo: Bool {
        demoStep != nil || demoDraft != nil || demoChecklist != nil || demoStatus != nil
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
        .task(id: verifyRunID) {
            guard !isDemo, step == .verify, verifyRunID > 0 else { return }
            await runVerification(saveCredentials: verifyNeedsSave)
        }
        .onChange(of: checklist.isReady) { _, ready in
            if ready, !isDemo, !celebratedReady {
                celebratedReady = true
                WelcomeSound.success()
                FullScreenCelebrationOverlay.fire(from: hostWindowProvider() ?? SlackSetupWindow.currentWindow)
                let appModel = model
                SlackPresenceMonitor.shared.refresh(using: appModel.client) { [weak appModel] in appModel?.stateDir }
            } else if !ready {
                celebratedReady = false
            }
        }
        .onDisappear {
            copyTask?.cancel()
            draft.clearTokens()
            setPinnedOnTop(false)
        }
    }

    private var compactBody: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let breadcrumb = embeddedBreadcrumbTitle {
                embeddedNavBar(parentTitle: breadcrumb)
                    .padding(.top, 30)
                    .padding(.horizontal, 24)
                    .padding(.bottom, 10)
            }

            header
                .padding(.top, embeddedBreadcrumbTitle == nil ? 30 : 2)
                .padding(.horizontal, 24)
                .padding(.bottom, 16)

            stepperBar
                .padding(.horizontal, 24)
                .padding(.bottom, 16)

            Rectangle()
                .fill(Theme.hairline(scheme))
                .frame(height: 1)

            ZStack(alignment: .top) {
                ScrollView(.vertical) {
                    VStack(alignment: .leading, spacing: 14) {
                        switch step {
                        case .createApp:
                            step1CreateApp
                        case .credentials:
                            step2Credentials
                        case .verify:
                            step3Verify
                        }
                    }
                    .padding(.horizontal, 24)
                    .padding(.vertical, 16)
                    .frame(width: SlackSetupWindow.size.width, alignment: .leading)
                }
                .scrollIndicators(.automatic)
                .scrollBounceBehavior(.basedOnSize)
                .id(step)
                .transition(stepTransition)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .clipped()

            Rectangle()
                .fill(Theme.hairline(scheme))
                .frame(height: 1)

            footer
                .padding(.horizontal, 24)
                .padding(.vertical, 14)
        }
        .frame(width: SlackSetupWindow.size.width, height: canvasHeight)
        .background(Theme.surface(scheme).opacity(1))
    }

    /// Balanced 2-column Raycast split for the 960×640 Welcome canvas:
    /// Left 344px Slack Bridge visual rail + vertical 3-step tracker,
    /// Right ~568px glass workspace card + docked footer.
    private var wideBody: some View {
        let accent: Color = checklist.isReady ? Color.green : Color(red: 0.58, green: 0.28, blue: 0.92)
        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 10) {
                if let breadcrumb = embeddedBreadcrumbTitle {
                    embeddedNavBar(parentTitle: breadcrumb)
                } else {
                    Spacer(minLength: 8)
                    pinToggleButton
                }
            }
            .padding(.leading, 76)
            .padding(.trailing, 18)
            .frame(height: 44)

            HStack(spacing: 16) {
                WelcomeEmbeddedShowcaseRail(
                    artwork: .slackBridge,
                    glowColor: accent,
                    badge: L.t("Slack Agent Bridge", "Slack 远程协同"),
                    title: L.t("Connect Slack", "连接 Slack"),
                    subtitle: L.t(
                        "Three short steps to link your workspace, pair your bot, and verify it's live.",
                        "三步连上你的 Slack 工作区，自动校验权限与实时在线状态。"
                    )
                ) {
                    verticalStepperRail
                }
                .frame(width: 344)
                .frame(maxHeight: .infinity)

                WelcomeGlassStageCard(accent: accent, cornerRadius: 20) {
                    VStack(alignment: .leading, spacing: 0) {
                        ZStack(alignment: .top) {
                            ScrollView(.vertical) {
                                VStack(alignment: .leading, spacing: 14) {
                                    switch step {
                                    case .createApp:
                                        step1CreateApp
                                    case .credentials:
                                        step2Credentials
                                    case .verify:
                                        step3Verify
                                    }
                                }
                                .padding(22)
                                .frame(width: WelcomeView.size.width - 32 - 344 - 16, alignment: .leading)
                            }
                            .scrollIndicators(.automatic)
                            .scrollBounceBehavior(.basedOnSize)
                            .id(step)
                            .transition(stepTransition)
                        }
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                        .clipped()

                        Rectangle()
                            .fill(Theme.hairline(scheme))
                            .frame(height: 1)

                        footer
                            .padding(.horizontal, 22)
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

    private var verticalStepperRail: some View {
        VStack(spacing: 6) {
            ForEach(SlackSetupStep.allCases, id: \.self) { item in
                let isCurrent = item == step
                let isDone = item.rawValue < step.rawValue || (item == .verify && checklist.isReady)
                let canJumpBack = !isDemo && item.rawValue < step.rawValue && !checklist.isRunning

                Button {
                    guard canJumpBack else { return }
                    step2Error = nil
                    transitionStep(to: item)
                } label: {
                    HStack(spacing: 10) {
                        ZStack {
                            Circle()
                                .fill(isDone ? Theme.okText(scheme)
                                      : (isCurrent ? Theme.brand : Color.primary.opacity(scheme == .dark ? 0.10 : 0.07)))
                            if isDone {
                                Image(systemName: "checkmark")
                                    .font(.system(size: 10, weight: .bold))
                                    .foregroundStyle(.white)
                            } else {
                                Text("\(item.rawValue + 1)")
                                    .font(.system(size: 11, weight: .bold))
                                    .monospacedDigit()
                                    .foregroundStyle(isCurrent ? .white : .secondary)
                            }
                        }
                        .frame(width: 24, height: 24)
                        .shadow(color: isCurrent ? Theme.brand.opacity(0.45) : .clear, radius: 6)

                        VStack(alignment: .leading, spacing: 1) {
                            Text(item.title(lang: LanguageState.shared.lang))
                                .font(.system(size: 12.5, weight: isCurrent ? .semibold : .medium))
                                .foregroundStyle(isCurrent || isDone ? .primary : .secondary)
                            Text(verticalStepHint(item))
                                .font(.system(size: Theme.FontSize.caption))
                                .foregroundStyle(isCurrent ? AnyShapeStyle(.secondary) : AnyShapeStyle(Theme.caption))
                                .lineLimit(1)
                        }

                        Spacer(minLength: 4)

                        if isDone {
                            Image(systemName: "checkmark.circle.fill")
                                .font(.system(size: 12))
                                .foregroundStyle(Theme.okText(scheme))
                        } else if isCurrent {
                            Circle()
                                .fill(Theme.brand)
                                .frame(width: 6, height: 6)
                        }
                    }
                    .padding(.horizontal, 11)
                    .padding(.vertical, 9)
                    .background(
                        RoundedRectangle(cornerRadius: 11, style: .continuous)
                            .fill(isCurrent
                                  ? Color.primary.opacity(scheme == .dark ? 0.085 : 0.06)
                                  : Color.clear)
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 11, style: .continuous)
                            .strokeBorder(
                                isCurrent ? Theme.brand.opacity(scheme == .dark ? 0.38 : 0.28) : Color.clear,
                                lineWidth: 0.8
                            )
                    )
                    .contentShape(RoundedRectangle(cornerRadius: 11, style: .continuous))
                }
                .buttonStyle(.plain)
                .focusable(false)
                .cursor(canJumpBack ? .pointingHand : .arrow)
            }
        }
    }

    private func verticalStepHint(_ item: SlackSetupStep) -> String {
        switch item {
        case .createApp: L.t("Paste template & install", "粘贴模板并安装到工作区")
        case .credentials: L.t("Bot Token, App Token & Owner ID", "填入 Bot/App Token 与成员 ID")
        case .verify: L.t("Auto-check scopes & live connection", "自动校验权限与在线连接")
        }
    }

    // MARK: - Embedded Raycast Breadcrumb & Header

    private func embeddedNavBar(parentTitle: String) -> some View {
        HStack(spacing: 6) {
            Button {
                onCancel()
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

            Text(L.t("Connect Slack", "连接 Slack"))
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(.primary)

            Spacer(minLength: 8)

            pinToggleButton
        }
    }

    private var pinToggleButton: some View {
        Button {
            setPinnedOnTop(!pinnedOnTop)
        } label: {
            HStack(spacing: 4) {
                Image(systemName: pinnedOnTop ? "pin.fill" : "pin")
                    .font(.system(size: 10, weight: .semibold))
                Text(pinnedOnTop ? L.t("Pinned", "已置顶") : L.t("Keep on Top", "置顶"))
                    .font(.system(size: Theme.FontSize.caption, weight: .medium))
            }
            .foregroundStyle(pinnedOnTop ? Theme.brand : .secondary)
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(
                Capsule().fill(
                    pinnedOnTop
                        ? Theme.brand.opacity(scheme == .dark ? 0.18 : 0.12)
                        : Color.primary.opacity(scheme == .dark ? 0.06 : 0.045)
                )
            )
            .overlay(
                Capsule().strokeBorder(
                    pinnedOnTop ? Theme.brand.opacity(0.32) : Theme.hairline(scheme),
                    lineWidth: 0.5
                )
            )
            .contentShape(Capsule())
        }
        .buttonStyle(PressStyle())
        .focusable(false)
        .handCursor()
        .tip(L.t("Keep this window above your browser while copying tokens.",
                 "置顶在浏览器上方，复制凭据时不用来回切窗口。"))
    }

    private func setPinnedOnTop(_ on: Bool) {
        pinnedOnTop = on
        guard !isDemo, let win = hostWindowProvider() else { return }
        win.level = on ? .floating : .normal
    }

    private var header: some View {
        HStack(alignment: .center, spacing: 12) {
            BrandTile(.slack, size: 32)
            VStack(alignment: .leading, spacing: 2) {
                Text(L.t("Connect Slack", "连接 Slack"))
                    .font(.system(size: 16, weight: .semibold))
                Text(L.t("Three short steps to link your workspace and verify it's live.",
                         "三步连上你的 Slack 工作区，并自动验证在线状态。"))
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
            }
            Spacer(minLength: 8)
            if embeddedBreadcrumbTitle == nil {
                pinToggleButton
            }
        }
    }

    /// Raycast-grade 3-step horizontal rail stepper with active halo ring,
    /// animated progress segments, and clickable back-navigation on completed steps.
    private var stepperBar: some View {
        HStack(spacing: 0) {
            ForEach(Array(SlackSetupStep.allCases.enumerated()), id: \.element) { idx, item in
                let isCurrent = item == step
                let isDone = item.rawValue < step.rawValue || (item == .verify && checklist.isReady)
                let canJumpBack = !isDemo && item.rawValue < step.rawValue && !checklist.isRunning

                Button {
                    guard canJumpBack else { return }
                    step2Error = nil
                    transitionStep(to: item)
                } label: {
                    HStack(spacing: 8) {
                        ZStack {
                            if isCurrent {
                                Circle()
                                    .fill((isDone ? Theme.okText(scheme) : Theme.brand).opacity(scheme == .dark ? 0.24 : 0.16))
                                    .frame(width: 28, height: 28)
                            }
                            Circle()
                                .fill(stepBadgeFill(current: isCurrent, done: isDone))
                                .frame(width: 21, height: 21)
                            if isDone {
                                Image(systemName: "checkmark")
                                    .font(.system(size: 9.5, weight: .bold))
                                    .foregroundStyle(.white)
                            } else {
                                Text("\(item.number)")
                                    .font(.system(size: Theme.FontSize.badge, weight: .bold, design: .rounded))
                                    .monospacedDigit()
                                    .foregroundStyle(isCurrent ? Color.white : Color.secondary)
                            }
                        }
                        .frame(width: 28, height: 28)

                        VStack(alignment: .leading, spacing: 1) {
                            Text(L.t("Step \(item.number)", "第 \(item.number) 步"))
                                .font(.system(size: Theme.FontSize.caption, weight: .semibold))
                                .foregroundStyle(isCurrent
                                                 ? AnyShapeStyle(isDone ? Theme.okText(scheme) : Theme.brand)
                                                 : AnyShapeStyle(Theme.caption))
                            Text(item.title())
                                .font(.system(size: 12, weight: isCurrent ? .semibold : .medium))
                                .foregroundStyle(isCurrent ? AnyShapeStyle(.primary) : (isDone ? AnyShapeStyle(.primary.opacity(0.8)) : AnyShapeStyle(.secondary)))
                                .lineLimit(1)
                                .fixedSize()
                        }
                    }
                    .padding(.horizontal, 6)
                    .padding(.vertical, 4)
                    .background(
                        RoundedRectangle(cornerRadius: 9, style: .continuous)
                            .fill(isCurrent
                                  ? (isDone ? Theme.okText(scheme) : Theme.brand).opacity(scheme == .dark ? 0.10 : 0.06)
                                  : .clear)
                    )
                    .contentShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                }
                .buttonStyle(.plain)
                .focusable(false)
                .disabled(!canJumpBack)
                .cursor(canJumpBack ? .pointingHand : .arrow)
                .accessibilityElement(children: .combine)

                if idx < SlackSetupStep.allCases.count - 1 {
                    let segmentDone = item.rawValue < step.rawValue
                    Capsule()
                        .fill(segmentDone
                              ? Theme.okText(scheme).opacity(0.60)
                              : Color.primary.opacity(scheme == .dark ? 0.12 : 0.10))
                        .frame(height: 2)
                        .frame(maxWidth: .infinity)
                        .padding(.horizontal, 8)
                }
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(Color.primary.opacity(scheme == .dark ? 0.04 : 0.025))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Theme.hairline(scheme), lineWidth: 0.75)
        )
        .animation(reduceMotion ? nil : .spring(response: 0.3, dampingFraction: 0.85), value: step)
    }

    private func stepBadgeFill(current: Bool, done: Bool) -> Color {
        if done { return Theme.okText(scheme) }
        if current { return Theme.brand }
        return Color.primary.opacity(scheme == .dark ? 0.12 : 0.08)
    }

    // MARK: - Step 1: Create App

    private var step1CreateApp: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 12) {
                guideStepRow(
                    number: 1,
                    title: L.t("Copy the app setup template", "复制下方应用配置模板"),
                    detail: L.t("Pre-configured with Slack's latest Agent experience, messaging, mention, and file permissions.",
                                "已配好最新 Slack Agent 体验、消息、提及与文件权限，不用逐项勾选。")
                )
                rowDivider
                guideStepRow(
                    number: 2,
                    title: L.t("Create from a manifest in Slack Apps", "打开 Slack 后台，选择 From a manifest 创建"),
                    detail: L.t("Pick your workspace, paste the template, and create the app.",
                                "选好工作区并粘贴模板，按提示点 Create 创建应用。")
                )
                rowDivider
                guideStepRow(
                    number: 3,
                    title: L.t("Install the app to your workspace", "点 Install to Workspace 安装到工作区"),
                    detail: L.t("Keep the Slack Apps tab open for the next step.",
                                "安装完成后保留页面，下一步直接复制凭据。")
                )
            }
            .padding(14)
            .background(cardBackground)
            .overlay(cardBorder)

            HStack(spacing: 10) {
                SoftButton(
                    title: copiedTemplate ? L.t("Copied Template", "已复制模板") : L.t("Copy Template", "复制配置模板"),
                    icon: copiedTemplate ? Icons.copied : Icons.copy,
                    prominent: !copiedTemplate
                ) {
                    copyTemplate()
                }

                SoftButton(
                    title: L.t("Open Slack Apps", "打开 Slack 后台"),
                    icon: Icons.open
                ) {
                    openSlackApps()
                }

                Spacer(minLength: 0)
            }

            VStack(alignment: .leading, spacing: 6) {
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: "key.horizontal")
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(Theme.brand)
                        .padding(.top, 1)
                    Text(L.t(
                        "Next step asks for three values: Bot Token (xoxb-), App Token (xapp-), and your Owner Member ID (U…).",
                        "下一步只需填 3 个值：Bot Token（xoxb-）、App Token（xapp-）和你的 Owner 成员 ID（U…）。"
                    ))
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                }
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: "info.circle")
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(.secondary)
                        .padding(.top, 1)
                    Text(L.t(
                        "Use one Slack App per Mac so alerts and approvals stay tied to the right machine.",
                        "每台 Mac 建议单独创建一个应用，提醒与审批不会串台。"
                    ))
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(.horizontal, 4)
        }
    }

    private func guideStepRow(number: Int, title: String, detail: String) -> some View {
        HStack(alignment: .top, spacing: 11) {
            ZStack {
                Circle()
                    .fill(Theme.brand.opacity(scheme == .dark ? 0.20 : 0.12))
                Text("\(number)")
                    .font(.system(size: Theme.FontSize.badge, weight: .semibold, design: .rounded))
                    .monospacedDigit()
                    .foregroundStyle(Theme.brand)
            }
            .frame(width: 22, height: 22)
            .padding(.top, 1)
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 2.5) {
                Text(title)
                    .font(.system(size: Theme.FontSize.body, weight: .semibold))
                    .foregroundStyle(.primary)
                    .fixedSize(horizontal: false, vertical: true)
                Text(detail)
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(Theme.caption)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
    }

    // MARK: - Step 2: Credentials & Owner

    private var step2Credentials: some View {
        VStack(alignment: .leading, spacing: 12) {
            if draft.areTokensSwapped {
                HStack(spacing: 10) {
                    Image(systemName: "arrow.up.arrow.down.circle.fill")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(Theme.amberText(scheme))
                    VStack(alignment: .leading, spacing: 1.5) {
                        Text(L.t("Bot Token and App Token look swapped",
                                 "Bot Token 和 App Token 好像填反了"))
                            .font(.system(size: Theme.FontSize.caption, weight: .semibold))
                            .foregroundStyle(Theme.amberText(scheme))
                        Text(L.t("Bot Token starts with xoxb- and App Token starts with xapp-.",
                                 "Bot Token 以 xoxb- 开头，App Token 以 xapp- 开头。"))
                            .font(.system(size: Theme.FontSize.caption))
                            .foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 6)
                    SoftButton(title: L.t("Swap", "一键互换"), icon: "arrow.up.arrow.down", prominent: true) {
                        if reduceMotion {
                            draft.swapTokens()
                            step2Error = nil
                        } else {
                            withAnimation(.easeOut(duration: 0.16)) {
                                draft.swapTokens()
                                step2Error = nil
                            }
                        }
                    }
                }
                .padding(11)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: Theme.Radius.lg, style: .continuous)
                    .fill(Theme.amber.opacity(scheme == .dark ? 0.16 : 0.10)))
                .overlay(RoundedRectangle(cornerRadius: Theme.Radius.lg, style: .continuous)
                    .strokeBorder(Theme.amber.opacity(scheme == .dark ? 0.32 : 0.26), lineWidth: 1))
                .compositingGroup()
                .transition(reduceMotion ? .opacity : .opacity.combined(with: .move(edge: .top)))
            }

            VStack(alignment: .leading, spacing: 14) {
                credentialFieldBlock(
                    label: "Bot Token",
                    prefixTag: "xoxb-",
                    valid: draft.isBotTokenValid,
                    pathSteps: ["OAuth & Permissions", "Install to Workspace", "Bot User OAuth Token"],
                    note: L.t(
                        "Generated after installing to workspace. Not Signing Secret or Verification Token.",
                        "先点 Install to Workspace 才会生成；不是 Basic Information 里的 Signing Secret。"
                    ),
                    fieldError: draft.botTokenFieldHint()
                ) {
                    SecureFilledField(
                        placeholder: "xoxb-…",
                        text: $draft.botToken,
                        tint: fieldTint(text: draft.trimmedBotToken, valid: draft.isBotTokenValid),
                        onSubmit: submitCredentials
                    )
                }

                rowDivider

                credentialFieldBlock(
                    label: "App Token",
                    prefixTag: "xapp-",
                    valid: draft.isAppTokenValid,
                    pathSteps: ["Basic Information", "App-Level Tokens", "Generate Token and Scopes"],
                    note: L.t(
                        "Name it anything (e.g. socket), add connections:write, then click Generate.",
                        "随便填个名称（如 socket），勾选 connections:write 后点 Generate 获取。"
                    ),
                    fieldError: draft.appTokenFieldHint()
                ) {
                    SecureFilledField(
                        placeholder: "xapp-…",
                        text: $draft.appToken,
                        tint: fieldTint(text: draft.trimmedAppToken, valid: draft.isAppTokenValid),
                        onSubmit: submitCredentials
                    )
                }

                rowDivider

                credentialFieldBlock(
                    label: L.t("Owner Member ID", "Owner 成员 ID"),
                    prefixTag: "U…",
                    requiredBadge: true,
                    valid: draft.isOwnerIdValid,
                    pathSteps: [
                        L.t("Your Slack photo", "Slack 头像"),
                        "Profile",
                        "⋮",
                        "Copy member ID",
                    ],
                    note: nil,
                    fieldError: draft.ownerFieldHint()
                ) {
                    FilledField(
                        placeholder: "U0123456789",
                        text: $draft.ownerUserId,
                        monospaced: true,
                        tint: fieldTint(text: draft.trimmedOwnerUserId, valid: draft.isOwnerIdValid),
                        onSubmit: submitCredentials
                    )
                }
            }
            .padding(14)
            .background(cardBackground)
            .overlay(cardBorder)

            HStack(spacing: 7) {
                Image(systemName: "lock.shield.fill")
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(.secondary)
                Text(L.t(
                    "Credentials stay in macOS Keychain and are never saved as plain text.",
                    "凭据只存在本机系统钥匙串里，不会保存为明文。"
                ))
                .font(.system(size: Theme.FontSize.caption))
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.horizontal, 4)

            if let step2Error {
                Text(step2Error)
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(Theme.amberText(scheme))
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 4)
            }
        }
        .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: draft.areTokensSwapped)
    }

    private func fieldTint(text: String, valid: Bool) -> Color? {
        guard !text.isEmpty, !valid else { return nil }
        return Theme.amber
    }

    private func credentialFieldBlock<Field: View>(
        label: String,
        prefixTag: String,
        requiredBadge: Bool = false,
        valid: Bool,
        pathSteps: [String],
        note: String?,
        fieldError: String?,
        @ViewBuilder field: () -> Field
    ) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Text(label)
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundStyle(.primary)
                Text(prefixTag)
                    .font(.system(size: Theme.FontSize.caption, weight: .semibold, design: .monospaced))
                    .foregroundStyle(valid ? Theme.okText(scheme) : Theme.brand)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 1.5)
                    .background(
                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                            .fill((valid ? Theme.okText(scheme) : Theme.brand).opacity(scheme == .dark ? 0.16 : 0.10))
                    )
                if requiredBadge {
                    Text(L.t("Required", "必填"))
                        .font(.system(size: Theme.FontSize.caption, weight: .medium))
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 1.5)
                        .background(
                            RoundedRectangle(cornerRadius: 4, style: .continuous)
                                .fill(Color.primary.opacity(scheme == .dark ? 0.08 : 0.055))
                        )
                }
                if valid {
                    Image(systemName: "checkmark.circle.fill")
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundStyle(Theme.okText(scheme))
                        .transition(reduceMotion ? .opacity : .scale.combined(with: .opacity))
                }
                Spacer(minLength: 0)
            }

            field()

            // Crisp Raycast-style location trail so the user immediately sees
            // where in Slack Apps to copy the value.
            pathBreadcrumbRow(pathSteps)

            if let fieldError {
                Text(fieldError)
                    .font(.system(size: Theme.FontSize.caption, weight: .medium))
                    .foregroundStyle(Theme.amberText(scheme))
                    .fixedSize(horizontal: false, vertical: true)
            } else if let note {
                Text(note)
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(Theme.caption)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: valid)
    }

    private func pathBreadcrumbRow(_ steps: [String]) -> some View {
        HStack(spacing: 4) {
            ForEach(Array(steps.enumerated()), id: \.offset) { idx, part in
                let isLast = idx == steps.count - 1
                Text(part)
                    .font(.system(size: Theme.FontSize.caption, weight: isLast ? .semibold : .medium))
                    .foregroundStyle(isLast ? AnyShapeStyle(.primary.opacity(0.88)) : AnyShapeStyle(.secondary))
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(
                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                            .fill(Color.primary.opacity(isLast ? (scheme == .dark ? 0.10 : 0.065) : (scheme == .dark ? 0.05 : 0.035)))
                    )
                    .lineLimit(1)
                if !isLast {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 8.5, weight: .semibold))
                        .foregroundStyle(.tertiary)
                }
            }
            Spacer(minLength: 0)
        }
    }

    // MARK: - Step 3: Verify & Ready

    private var step3Verify: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(spacing: 0) {
                verifyRow(
                    title: L.t("Save credentials to Keychain", "保存凭据到系统钥匙串"),
                    state: checklist.credentialsSaved,
                    divider: true
                )
                verifyRow(
                    title: L.t("Connect to Slack", "连接 Slack 工作区"),
                    state: checklist.slackOnline,
                    divider: true
                )
                verifyRow(
                    title: L.t("Bind Owner identity", "确认 Owner 身份"),
                    state: checklist.ownerBound,
                    divider: true
                )
                verifyRow(
                    title: L.t("File & attachment permissions", "文件与附件权限"),
                    state: checklist.fileScopes,
                    divider: false,
                    showRecheck: checklist.fileScopes.isWarning
                )
            }
            .background(cardBackground)
            .overlay(cardBorder)

            if checklist.isReady {
                readySummaryCard
            } else if checklist.hasFailure {
                failureNoteCard
            }
        }
    }

    private func verifyRow(
        title: String,
        state: SlackVerifyChecklist.ItemState,
        divider: Bool,
        showRecheck: Bool = false
    ) -> some View {
        VStack(spacing: 0) {
            HStack(alignment: .center, spacing: 10) {
                verifyIcon(for: state)
                    .frame(width: 18, height: 18)

                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(.primary)
                    if let detail = state.detailText {
                        Text(detail)
                            .font(.system(size: Theme.FontSize.caption))
                            .foregroundStyle(verifyDetailColor(for: state))
                            .fixedSize(horizontal: false, vertical: true)
                    } else if state.isRunning {
                        Text(L.t("Checking…", "正在验证…"))
                            .font(.system(size: Theme.FontSize.caption))
                            .foregroundStyle(.secondary)
                    }
                }

                Spacer(minLength: 8)

                if showRecheck {
                    if recheckingScopes {
                        ProgressView().controlSize(.small)
                    } else {
                        SoftButton(title: L.t("Recheck", "重新检查"), icon: Icons.refresh) {
                            recheckFileScopes()
                        }
                        .disabled(isDemo)
                    }
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 11)
            .frame(minHeight: 46)

            if divider {
                Rectangle()
                    .fill(Color.primary.opacity(0.06))
                    .frame(height: 1)
                    .padding(.horizontal, 14)
            }
        }
    }

    @ViewBuilder
    private func verifyIcon(for state: SlackVerifyChecklist.ItemState) -> some View {
        switch state {
        case .pending:
            Image(systemName: "circle.dashed")
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(.tertiary)
        case .running:
            ProgressView().controlSize(.mini)
        case .passed:
            Image(systemName: "checkmark.circle.fill")
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(Theme.okText(scheme))
        case .warning:
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.system(size: 13.5, weight: .semibold))
                .foregroundStyle(Theme.amber)
        case .failed:
            Image(systemName: "xmark.circle.fill")
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(Theme.red)
        }
    }

    private func verifyDetailColor(for state: SlackVerifyChecklist.ItemState) -> Color {
        switch state {
        case .passed: Theme.okText(scheme)
        case .warning: Theme.amberText(scheme)
        case .failed: Theme.red
        case .pending, .running: .secondary
        }
    }

    private var readySummaryCard: some View {
        let workspace = verifiedStatus?.workspaceName ?? "Slack"
        let botLabel = verifiedStatus?.botDisplayName
            ?? verifiedStatus?.botName.map { "@\($0)" }
            ?? verifiedStatus?.botUserId
            ?? "Moss"
        let owner = verifiedStatus?.ownerDisplay(fallbackOwnerUserId: submittedOwnerId) ?? submittedOwnerId
        let ownerAvatarName = verifiedStatus?.ownerDisplayName
            ?? verifiedStatus?.ownerUsername
            ?? (submittedOwnerId.isEmpty ? "Owner" : submittedOwnerId)
        let files = verifiedStatus?.fileScopesReady == true
            ? L.t("Ready", "已就绪")
            : L.t("Reinstall optional", "可按需重装开启")

        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Image(systemName: "checkmark.seal.fill")
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Theme.okText(scheme))
                Text(L.t("Slack is ready", "Slack 已就绪"))
                    .font(.system(size: 13.5, weight: .semibold))
                    .foregroundStyle(Theme.okText(scheme))
            }

            VStack(spacing: 9) {
                summaryPair(L.t("Workspace", "工作区"), value: workspace)
                HStack(spacing: 8) {
                    Text(L.t("Bot", "机器人"))
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                    Spacer(minLength: 8)
                    SlackAvatarImage(
                        path: verifiedStatus?.botAvatarPath,
                        name: verifiedStatus?.botDisplayName ?? verifiedStatus?.botName ?? "Moss",
                        size: 18,
                        showSlackBadge: true
                    )
                    Text(botLabel)
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                .frame(minHeight: 26)
                HStack(spacing: 8) {
                    Text("Owner")
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                    Spacer(minLength: 8)
                    SlackAvatarImage(
                        path: verifiedStatus?.ownerAvatarPath,
                        name: ownerAvatarName,
                        size: 18,
                        showSlackBadge: false
                    )
                    Text(owner)
                        .font(.system(size: 12, weight: .medium, design: .monospaced))
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                .frame(minHeight: 26)
                summaryPair(L.t("File permissions", "文件权限"), value: files)
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(Color.green.opacity(scheme == .dark ? 0.14 : 0.08))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Color.green.opacity(scheme == .dark ? 0.30 : 0.24), lineWidth: 1)
        )
    }

    private func summaryPair(_ label: String, value: String, monospaced: Bool = false) -> some View {
        HStack(spacing: 8) {
            Text(label)
                .font(.system(size: 12))
                .foregroundStyle(.secondary)
            Spacer(minLength: 8)
            Text(value)
                .font(.system(size: 12, weight: .medium, design: monospaced ? .monospaced : .default))
                .foregroundStyle(.primary)
                .lineLimit(1)
                .truncationMode(.middle)
        }
        .frame(minHeight: 26)
    }

    private var failureNoteCard: some View {
        HStack(alignment: .top, spacing: 9) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.system(size: 12.5, weight: .semibold))
                .foregroundStyle(Theme.amber)
                .padding(.top, 1)
            Text(L.t(
                "Connection didn't finish yet. Go back to check your tokens or retry below.",
                "连接还没通过验证。可以返回核对凭据，或者直接重试。"
            ))
            .font(.system(size: 12))
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(Theme.amber.opacity(scheme == .dark ? 0.14 : 0.08))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(Theme.amber.opacity(scheme == .dark ? 0.26 : 0.22), lineWidth: 1)
        )
    }

    // MARK: - Footer

    private var footer: some View {
        HStack(spacing: 10) {
            switch step {
            case .createApp:
                SoftButton(
                    title: embeddedBreadcrumbTitle != nil ? L.t("Back", "返回") : L.t("Cancel", "取消"),
                    icon: embeddedBreadcrumbTitle != nil ? "chevron.left" : "xmark"
                ) {
                    onCancel()
                }
                Spacer(minLength: 8)
                SoftButton(
                    title: L.t("Next: Credentials", "下一步：填入凭据"),
                    icon: "arrow.right",
                    prominent: true
                ) {
                    step2Error = nil
                    transitionStep(to: .credentials)
                }

            case .credentials:
                SoftButton(title: L.t("Back", "上一步"), icon: "arrow.left") {
                    step2Error = nil
                    transitionStep(to: .createApp)
                }
                Spacer(minLength: 8)
                SoftButton(
                    title: L.t("Connect & Verify", "连接并验证"),
                    icon: "checkmark.shield",
                    prominent: true
                ) {
                    submitCredentials()
                }
                .disabled(!draft.canSubmit)

            case .verify:
                if checklist.hasFailure {
                    SoftButton(title: L.t("Back to Edit", "返回修改"), icon: "arrow.left") {
                        goBackToEdit()
                    }
                    Spacer(minLength: 8)
                    if credentialsSavedInRun {
                        SoftButton(title: L.t("Retry", "重试"), icon: Icons.refresh, prominent: true) {
                            retryConnectionCheck()
                        }
                    } else {
                        SoftButton(title: L.t("Edit Credentials", "重新填写"), icon: "pencil", prominent: true) {
                            goBackToEdit()
                        }
                    }
                } else if checklist.isReady {
                    Spacer(minLength: 8)
                    SoftButton(title: L.t("Done", "完成"), icon: "checkmark", prominent: true) {
                        onReady()
                    }
                } else {
                    SoftButton(title: L.t("Cancel", "取消"), icon: "xmark") {
                        onCancel()
                    }
                    Spacer(minLength: 8)
                    HStack(spacing: 7) {
                        ProgressView().controlSize(.small)
                        Text(L.t("Verifying…", "正在验证…"))
                            .font(.system(size: 12))
                            .foregroundStyle(.secondary)
                    }
                }
            }
        }
    }

    // MARK: - Surface Helpers

    private var cardBackground: some View {
        RoundedRectangle(cornerRadius: Theme.Radius.lg, style: .continuous)
            .fill(Color.primary.opacity(scheme == .dark ? 0.05 : 0.03))
    }

    private var cardBorder: some View {
        RoundedRectangle(cornerRadius: Theme.Radius.lg, style: .continuous)
            .strokeBorder(wideCanvas ? Color.clear : Theme.hairline(scheme), lineWidth: 0.75)
    }

    private var rowDivider: some View {
        Rectangle()
            .fill(Color.primary.opacity(0.06))
            .frame(height: 1)
    }

    // MARK: - Actions

    private func copyTemplate() {
        copyTask?.cancel()
        copyTask = Task {
            let yaml: String
            if !isDemo, let client = model.client, let fromCLI = try? await client.slackManifest(), !fromCLI.isEmpty {
                yaml = fromCLI
            } else {
                yaml = SlackManifestFallback.yaml
            }
            guard !Task.isCancelled else { return }
            model.copy(yaml)
            copiedTemplate = true
            try? await Task.sleep(for: .seconds(2.5))
            guard !Task.isCancelled else { return }
            copiedTemplate = false
        }
    }

    private func openSlackApps() {
        guard !isDemo else { return }
        PermissionWindowArranger.openURLWithoutMovingWindow(Self.slackAppsURL)
    }

    private func submitCredentials() {
        if let err = draft.validationError() {
            step2Error = err
            return
        }
        step2Error = nil
        submittedOwnerId = draft.trimmedOwnerUserId
        credentialsSavedInRun = false
        verifiedStatus = nil
        checklist = .initial()
        verifyNeedsSave = true
        transitionStep(to: .verify)
        verifyRunID += 1
    }

    private func goBackToEdit() {
        step2Error = nil
        checklist = .initial()
        verifiedStatus = nil
        transitionStep(to: .credentials)
    }

    private func retryConnectionCheck() {
        guard credentialsSavedInRun else {
            goBackToEdit()
            return
        }
        verifiedStatus = nil
        checklist.beginRecheckingConnection()
        verifyNeedsSave = false
        verifyRunID += 1
    }

    private func runVerification(saveCredentials: Bool) async {
        guard let client = model.client else {
            draft.clearTokens()
            checklist.markCredentialsFailed(L.t("cc-moss isn't available right now.", "暂时找不到 cc-moss。"))
            return
        }

        if saveCredentials {
            let bot = draft.trimmedBotToken
            let app = draft.trimmedAppToken
            let owner = submittedOwnerId
            checklist.beginSavingCredentials()
            do {
                defer { draft.clearTokens() }
                try await client.connectSlack(botToken: bot, appToken: app, ownerUserId: owner)
            } catch is CancellationError {
                return
            } catch {
                checklist.markCredentialsFailed(AppModel.describe(error))
                return
            }
            guard !Task.isCancelled else { return }
            credentialsSavedInRun = true
            checklist.markCredentialsSaved()
        } else {
            checklist.beginRecheckingConnection()
        }

        var testError: String?
        do {
            _ = try await client.testSlack()
        } catch is CancellationError {
            return
        } catch {
            testError = AppModel.describe(error)
        }

        guard !Task.isCancelled else { return }

        // Poll `slack status` up to 8 attempts × 1s for Socket Mode to come online.
        // If `testSlack()` already failed, check status once so locked Keychain is surfaced immediately.
        let maxAttempts = (testError == nil) ? 8 : 1
        var latestStatus: SlackStatus?
        for attempt in 0..<maxAttempts {
            guard !Task.isCancelled else { return }
            if let status = try? await client.slackStatus() {
                latestStatus = status
                if status.connected || status.keychainLocked {
                    break
                }
            }
            if attempt < maxAttempts - 1 {
                do {
                    try await Task.sleep(for: .seconds(1))
                } catch {
                    return
                }
            }
        }

        guard !Task.isCancelled else { return }

        if let status = latestStatus {
            verifiedStatus = status
            if !status.connected && !status.keychainLocked, let testError {
                checklist.markConnectionFailed(status.lastError ?? testError)
            } else {
                checklist.applyStatus(status, submittedOwnerId: submittedOwnerId)
            }
        } else {
            checklist.markConnectionFailed(
                testError ?? L.t(
                    "Slack hasn't come online yet. Check your tokens and network, then retry.",
                    "Slack 还没连上，核对凭据和网络后再试一次。"
                )
            )
        }
    }

    private func recheckFileScopes() {
        guard !isDemo, !recheckingScopes, let client = model.client else { return }
        recheckingScopes = true
        Task {
            defer { recheckingScopes = false }
            if let status = try? await client.slackStatus() {
                verifiedStatus = status
                checklist.applyStatus(status, submittedOwnerId: submittedOwnerId)
            }
        }
    }
}
