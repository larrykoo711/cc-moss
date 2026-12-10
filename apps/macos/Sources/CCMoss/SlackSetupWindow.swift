import AppKit
import MossKit
import SwiftUI

/// Dedicated standalone 3-step Slack setup window (`Create App` → `Credentials` → `Verify & Ready`).
/// Keeps setup calm, side-by-side with the browser, and verified until online.
@MainActor
enum SlackSetupWindow {
    static let size = CGSize(width: 540, height: 580)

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

        let w = NSWindow(
            contentRect: NSRect(origin: .zero, size: size),
            styleMask: [.titled, .closable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        w.titlebarAppearsTransparent = true
        w.titleVisibility = .hidden
        w.isReleasedWhenClosed = false
        w.title = L.t("Connect Slack", "连接 Slack")
        w.standardWindowButton(.miniaturizeButton)?.isHidden = true
        w.standardWindowButton(.zoomButton)?.isHidden = true

        let host = NSHostingView(
            rootView: SlackSetupWizardView(
                model: model,
                initialOwnerId: initialOwnerId,
                onCancel: { close() },
                onReady: {
                    let callback = onReadyHandler
                    onReadyHandler = nil
                    callback?()
                    close()
                }
            )
            .followsLanguage()
        )
        host.safeAreaRegions = []
        w.contentView = host
        w.center()

        closeObserver = NotificationCenter.default.addObserver(
            forName: NSWindow.willCloseNotification,
            object: w,
            queue: .main
        ) { _ in
            MainActor.assumeIsolated {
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

/// 3-step guided Slack setup view hosted inside `SlackSetupWindow` (and off-screen renders).
struct SlackSetupWizardView: View {
    let model: AppModel
    var initialOwnerId: String? = nil
    var demoStep: SlackSetupStep? = nil
    var demoChecklist: SlackVerifyChecklist? = nil
    var demoStatus: SlackStatus? = nil
    var onCancel: () -> Void = {}
    var onReady: () -> Void = {}

    private static let slackAppsURL = URL(string: "https://api.slack.com/apps?new_app=1")!

    @State private var step: SlackSetupStep
    @State private var draft: SlackSetupDraft
    @State private var submittedOwnerId: String
    @State private var step2Error: String?

    @State private var copiedTemplate = false
    @State private var copyTask: Task<Void, Never>?

    @State private var checklist: SlackVerifyChecklist
    @State private var verifiedStatus: SlackStatus?
    @State private var credentialsSavedInRun = false
    @State private var verifyRunID = 0
    @State private var verifyNeedsSave = true
    @State private var recheckingScopes = false

    @Environment(\.colorScheme) private var scheme

    init(
        model: AppModel,
        initialOwnerId: String? = nil,
        demoStep: SlackSetupStep? = nil,
        demoChecklist: SlackVerifyChecklist? = nil,
        demoStatus: SlackStatus? = nil,
        onCancel: @escaping () -> Void = {},
        onReady: @escaping () -> Void = {}
    ) {
        self.model = model
        self.initialOwnerId = initialOwnerId
        self.demoStep = demoStep
        self.demoChecklist = demoChecklist
        self.demoStatus = demoStatus
        self.onCancel = onCancel
        self.onReady = onReady
        let cleanOwner = initialOwnerId?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        _step = State(initialValue: demoStep ?? .createApp)
        _draft = State(initialValue: SlackSetupDraft(ownerUserId: cleanOwner))
        _submittedOwnerId = State(initialValue: cleanOwner)
        _checklist = State(initialValue: demoChecklist ?? .initial())
        _verifiedStatus = State(initialValue: demoStatus)
    }

    private var isDemo: Bool {
        demoStep != nil || demoChecklist != nil || demoStatus != nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
                .padding(.top, 32)
                .padding(.horizontal, 24)
                .padding(.bottom, 16)

            stepperBar
                .padding(.horizontal, 24)
                .padding(.bottom, 18)

            Rectangle()
                .fill(Theme.hairline(scheme))
                .frame(height: 1)

            ScrollView {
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
                .padding(.vertical, 18)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollIndicators(.never)

            Rectangle()
                .fill(Theme.hairline(scheme))
                .frame(height: 1)

            footer
                .padding(.horizontal, 24)
                .padding(.vertical, 14)
        }
        .frame(width: SlackSetupWindow.size.width, height: SlackSetupWindow.size.height)
        .background(Theme.surface(scheme).opacity(1))
        .focusEffectDisabled()
        .tooltipLayer()
        .task(id: verifyRunID) {
            guard !isDemo, step == .verify, verifyRunID > 0 else { return }
            await runVerification(saveCredentials: verifyNeedsSave)
        }
        .onDisappear {
            copyTask?.cancel()
            draft.clearTokens()
        }
    }

    // MARK: - Header & Stepper

    private var header: some View {
        HStack(alignment: .center, spacing: 12) {
            BrandTile(.slack, size: 30)
            VStack(alignment: .leading, spacing: 2) {
                Text(L.t("Connect Slack", "连接 Slack"))
                    .font(.system(size: 16, weight: .semibold))
                Text(L.t("Set up your Slack bridge in three steps.", "三步完成 Slack 连接与验证。"))
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
        }
    }

    private var stepperBar: some View {
        HStack(spacing: 0) {
            ForEach(Array(SlackSetupStep.allCases.enumerated()), id: \.element) { idx, item in
                let isCurrent = item == step
                let isDone = item.rawValue < step.rawValue || (item == .verify && checklist.isReady)

                HStack(spacing: 7) {
                    ZStack {
                        Circle()
                            .fill(stepBadgeFill(current: isCurrent, done: isDone))
                        if isDone {
                            Image(systemName: "checkmark")
                                .font(.system(size: 9.5, weight: .bold))
                                .foregroundStyle(.white)
                        } else {
                            Text("\(item.number)")
                                .font(.system(size: 10.5, weight: .semibold, design: .rounded))
                                .monospacedDigit()
                                .foregroundStyle(isCurrent ? Color.white : Color.secondary)
                        }
                    }
                    .frame(width: 20, height: 20)

                    Text(item.title())
                        .font(.system(size: 12, weight: isCurrent ? .semibold : .medium))
                        .foregroundStyle(isCurrent ? AnyShapeStyle(.primary) : AnyShapeStyle(.secondary))
                        .lineLimit(1)
                        .fixedSize()
                }
                .accessibilityElement(children: .combine)

                if idx < SlackSetupStep.allCases.count - 1 {
                    Rectangle()
                        .fill(item.rawValue < step.rawValue
                              ? Theme.okText(scheme).opacity(0.45)
                              : Theme.hairline(scheme))
                        .frame(height: 1.5)
                        .frame(maxWidth: .infinity)
                        .padding(.horizontal, 10)
                }
            }
        }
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
                    detail: L.t("Contains all messaging, mention, and file permissions ready to paste.",
                                "已配好消息、提及与文件权限，不用逐项勾选。")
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
                    openSlackAppsBeside()
                }
                .tip(L.t("Arranges this window on the right so Slack opens beside it.",
                         "窗口会自动靠右并排，方便对照操作。"))

                Spacer(minLength: 0)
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
                .font(.system(size: 11.5))
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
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
                    .font(.system(size: 11, weight: .semibold, design: .rounded))
                    .monospacedDigit()
                    .foregroundStyle(Theme.brand)
            }
            .frame(width: 22, height: 22)
            .padding(.top, 1)
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 2.5) {
                Text(title)
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(.primary)
                    .fixedSize(horizontal: false, vertical: true)
                Text(detail)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Theme.caption)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
    }

    // MARK: - Step 2: Credentials & Owner

    private var step2Credentials: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 13) {
                credentialFieldBlock(
                    label: "Bot Token",
                    valid: draft.isBotTokenValid,
                    hint: L.t("OAuth & Permissions › Bot User OAuth Token",
                              "OAuth & Permissions › Bot User OAuth Token")
                ) {
                    SecureFilledField(
                        placeholder: "xoxb-…",
                        text: $draft.botToken,
                        tint: fieldTint(text: draft.trimmedBotToken, valid: draft.isBotTokenValid),
                        onSubmit: submitCredentials
                    )
                }

                credentialFieldBlock(
                    label: "App Token",
                    valid: draft.isAppTokenValid,
                    hint: L.t("Basic Information › App-Level Tokens (enable connections:write).",
                              "Basic Information › App-Level Tokens，勾选 connections:write。")
                ) {
                    SecureFilledField(
                        placeholder: "xapp-…",
                        text: $draft.appToken,
                        tint: fieldTint(text: draft.trimmedAppToken, valid: draft.isAppTokenValid),
                        onSubmit: submitCredentials
                    )
                }

                credentialFieldBlock(
                    label: L.t("Owner Member ID (required)", "Owner 成员 ID（必填）"),
                    valid: draft.isOwnerIdValid,
                    hint: L.t("In Slack, click your photo › Profile › More (⋯) › Copy member ID.",
                              "在 Slack 点击头像 › 查看个人资料 › 更多（⋯）› 复制成员 ID。")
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
                .font(.system(size: 11.5))
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.horizontal, 4)

            if let step2Error {
                Text(step2Error)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Theme.amberText(scheme))
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 4)
            }
        }
    }

    private func fieldTint(text: String, valid: Bool) -> Color? {
        guard !text.isEmpty, !valid else { return nil }
        return Theme.amber
    }

    private func credentialFieldBlock<Field: View>(
        label: String,
        valid: Bool,
        hint: String,
        @ViewBuilder field: () -> Field
    ) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 6) {
                Text(label)
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundStyle(.primary)
                if valid {
                    Image(systemName: "checkmark.circle.fill")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(Theme.okText(scheme))
                        .transition(.scale.combined(with: .opacity))
                }
                Spacer(minLength: 0)
            }
            field()
            Text(hint)
                .font(.system(size: 11))
                .foregroundStyle(Theme.caption)
                .fixedSize(horizontal: false, vertical: true)
        }
        .animation(.easeOut(duration: 0.14), value: valid)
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
                            .font(.system(size: 11.5))
                            .foregroundStyle(verifyDetailColor(for: state))
                            .fixedSize(horizontal: false, vertical: true)
                    } else if state.isRunning {
                        Text(L.t("Checking…", "正在验证…"))
                            .font(.system(size: 11.5))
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
        let bot = verifiedStatus?.botName.map { "@\($0)" } ?? verifiedStatus?.botUserId ?? "Moss"
        let owner = verifiedStatus?.ownerDisplay(fallbackOwnerUserId: submittedOwnerId) ?? submittedOwnerId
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

            VStack(spacing: 6) {
                summaryPair(L.t("Workspace", "工作区"), value: workspace)
                summaryPair(L.t("Bot", "机器人"), value: bot)
                summaryPair("Owner", value: owner, monospaced: true)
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
                SoftButton(title: L.t("Cancel", "取消"), icon: "xmark") {
                    onCancel()
                }
                Spacer(minLength: 8)
                SoftButton(
                    title: L.t("Next: Credentials", "下一步：填入凭据"),
                    icon: "arrow.right",
                    prominent: true
                ) {
                    step2Error = nil
                    step = .credentials
                }

            case .credentials:
                SoftButton(title: L.t("Back", "上一步"), icon: "arrow.left") {
                    step2Error = nil
                    step = .createApp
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
        RoundedRectangle(cornerRadius: 12, style: .continuous)
            .fill(Color.primary.opacity(scheme == .dark ? 0.05 : 0.03))
    }

    private var cardBorder: some View {
        RoundedRectangle(cornerRadius: 12, style: .continuous)
            .strokeBorder(Theme.hairline(scheme), lineWidth: 0.75)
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

    private func openSlackAppsBeside() {
        guard !isDemo else { return }
        PermissionWindowArranger.openURLBesideWindow(Self.slackAppsURL, window: SlackSetupWindow.currentWindow)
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
        step = .verify
        verifyRunID += 1
    }

    private func goBackToEdit() {
        step2Error = nil
        checklist = .initial()
        verifiedStatus = nil
        step = .credentials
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
