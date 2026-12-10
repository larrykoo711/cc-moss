import AppKit
import MossKit
import SwiftUI

/// Dedicated standalone window for the Host-mode readiness gate (`540 × 650`).
/// Keeps all four prerequisites, the drag-to-System-Settings stage, and always-on
/// toggles spacious, scrollable when advisories appear, and able to tile neatly
/// beside System Settings without being crushed inside a 560 pt parent sheet.
@MainActor
enum HostModeSetupWindow {
    static let size = CGSize(width: 540, height: 690)

    private static var window: NSWindow?
    private static var closeObserver: NSObjectProtocol?
    private static var onEnabledHandler: (@MainActor (_ preventSleep: Bool, _ autoRestoreOnBoot: Bool) -> Void)?

    static var currentWindow: NSWindow? { window }
    static var isShown: Bool { window != nil }

    static func show(
        model: AppModel,
        initialPreventSleep: Bool? = nil,
        initialAutoRestore: Bool? = nil,
        onEnabled: @escaping @MainActor (_ preventSleep: Bool, _ autoRestoreOnBoot: Bool) -> Void = { _, _ in }
    ) {
        onEnabledHandler = onEnabled
        if window != nil {
            bringForward()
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
        w.title = L.t("Turn On Host Mode", "开启主人模式")
        w.standardWindowButton(.miniaturizeButton)?.isHidden = true
        w.standardWindowButton(.zoomButton)?.isHidden = true

        let host = NSHostingView(
            rootView: HostModeSetupSheet(
                model: model,
                initialPreventSleep: initialPreventSleep,
                initialAutoRestore: initialAutoRestore,
                standalone: true,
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

/// Dedicated readiness gate view presented before switching Moss from Steward to Host mode.
/// Enforces mandatory prerequisites (coding assistant, Full Disk Access, background service,
/// and Slack + Owner) and offers optional always-on Mac toggles without blocking enablement.
struct HostModeSetupSheet: View {
    let model: AppModel
    var initialPreventSleep: Bool? = nil
    var initialAutoRestore: Bool? = nil
    var standalone: Bool = false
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

    @State private var startingDaemon = false
    @State private var applying = false
    @State private var copiedPower = false
    @State private var copyResetTask: Task<Void, Never>?
    @State private var problem: String?

    @Environment(\.colorScheme) private var scheme
    @Environment(\.dismiss) private var dismiss
    @Environment(\.demoPermissionDragTargets) private var demoDragTargets

    init(
        model: AppModel,
        initialPreventSleep: Bool? = nil,
        initialAutoRestore: Bool? = nil,
        standalone: Bool = false,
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
            slackOwnerUserId: slackOwnerUserId
        )
    }

    private var canEnable: Bool {
        hasLoaded && gate.isReady
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
                .padding(.top, standalone ? 32 : 20)
                .padding(.horizontal, 22)
                .padding(.bottom, 14)

            Rectangle()
                .fill(Theme.hairline(scheme))
                .frame(height: 1)

            Group {
                if isDemo && !standalone {
                    contentStack
                } else {
                    ScrollView {
                        contentStack
                    }
                    .scrollIndicators(.automatic)
                }
            }

            Rectangle()
                .fill(Theme.hairline(scheme))
                .frame(height: 1)

            footer
                .padding(.horizontal, 22)
                .padding(.vertical, 14)
        }
        .frame(
            width: HostModeSetupWindow.size.width,
            height: standalone ? HostModeSetupWindow.size.height : nil
        )
        .background(standalone ? Theme.surface(scheme).opacity(1) : Color.clear)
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
        .onDisappear {
            copyResetTask?.cancel()
        }
    }

    // MARK: - Content Stack

    private var contentStack: some View {
        VStack(alignment: .leading, spacing: 16) {
            mandatorySection
            alwaysOnSection

            if let problem {
                Text(problem)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Theme.amberText(scheme))
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.horizontal, 22)
        .padding(.vertical, 16)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    // MARK: - Header

    private var header: some View {
        HStack(alignment: .center, spacing: 12) {
            ZStack {
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .fill(MossModeTone.hostFill(scheme))
                Image(systemName: "macmini.fill")
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(MossModeTone.hostInk(scheme))
            }
            .frame(width: 32, height: 32)
            .overlay(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .strokeBorder(MossModeTone.hostBorder(scheme), lineWidth: 0.5)
            )
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 2) {
                Text(L.t("Turn On Host Mode", "开启主人模式"))
                    .font(.system(size: 15, weight: .semibold))
                Text(L.t("Make sure this Mac is ready before turning on Host mode.",
                         "开启前，先确认这台 Mac 已准备好。"))
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
    }

    // MARK: - Mandatory Section

    private var mandatorySection: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(L.t("Required Before Enabling", "开启前必须就绪"))
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(.secondary)
                .padding(.leading, 4)

            VStack(spacing: 0) {
                let items = gate.requirements
                ForEach(Array(items.enumerated()), id: \.element.id) { index, req in
                    requirementRow(req)
                    if index < items.count - 1 {
                        Rectangle()
                            .fill(Color.primary.opacity(0.06))
                            .frame(height: 1)
                            .padding(.horizontal, 12)
                    }
                }
            }
            .background(
                RoundedRectangle(cornerRadius: 11, style: .continuous)
                    .fill(Color.primary.opacity(scheme == .dark ? 0.05 : 0.03))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 11, style: .continuous)
                    .strokeBorder(Theme.hairline(scheme), lineWidth: 0.5)
            )
        }
    }

    private func requirementRow(_ req: HostModeGate.Requirement) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .center, spacing: 10) {
                Group {
                    if !hasLoaded {
                        ProgressView().controlSize(.mini)
                    } else if req.satisfied {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(Theme.okText(scheme))
                    } else {
                        Image(systemName: "exclamationmark.circle.fill")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(Theme.amber)
                    }
                }
                .frame(width: 18, height: 18)

                VStack(alignment: .leading, spacing: 2) {
                    Text(req.title)
                        .font(.system(size: 13, weight: .medium))
                    if hasLoaded, !req.satisfied, let reason = req.reason {
                        Text(reason)
                            .font(.system(size: 11.5))
                            .foregroundStyle(Theme.caption)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }

                Spacer(minLength: 8)

                if !hasLoaded {
                    Text(L.t("Checking…", "检查中…"))
                        .font(.system(size: 12))
                        .foregroundStyle(.tertiary)
                } else if req.satisfied {
                    Text(req.statusText)
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                } else {
                    requirementAction(for: req)
                }
            }
            if req.id == .fullDiskAccess, hasLoaded, !req.satisfied, let target = fdaDragTarget {
                DraggablePermissionTargetView(
                    target: target,
                    style: .card,
                    onOpenSettings: {
                        PermissionWindowArranger.openSettingsBesideCurrentWindow(
                            url: Opener.fullDiskAccessSettings,
                            preferredWindow: HostModeSetupWindow.currentWindow
                        )
                    }
                )
                .padding(.top, 2)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .frame(minHeight: 44)
        .fixedSize(horizontal: false, vertical: true)
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder
    private func requirementAction(for req: HostModeGate.Requirement) -> some View {
        switch req.id {
        case .fullDiskAccess:
            if fdaDragTarget != nil {
                Text(req.statusText)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(Theme.amberText(scheme))
            } else {
                SoftButton(title: L.t("Allow", "去允许"), icon: "lock.open", prominent: true) {
                    PermissionWindowArranger.openSettingsBesideCurrentWindow(
                        url: Opener.fullDiskAccessSettings,
                        preferredWindow: HostModeSetupWindow.currentWindow
                    )
                }
                .tip(L.t("Privacy & Security › Full Disk Access", "隐私与安全性 › 完全磁盘访问权限"))
            }

        case .backgroundService:
            if startingDaemon {
                ProgressView().controlSize(.small)
            } else {
                SoftButton(title: L.t("Start", "启动"), icon: "play.fill", prominent: true) {
                    startDaemon()
                }
                .disabled(model.client == nil)
            }

        case .codingAssistant:
            Text(req.statusText)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(Theme.amberText(scheme))

        case .slackConnected:
            if slackStatus?.keychainLocked == true {
                SoftButton(title: L.t("Refresh", "刷新"), icon: Icons.refresh, prominent: true) {
                    if !isDemo { pollTrigger += 1 }
                }
            } else {
                let needsOwnerOnly = slackStatus?.connected == true
                SoftButton(
                    title: needsOwnerOnly
                        ? L.t("Bind Owner", "绑定 Owner")
                        : L.t("Connect Slack", "去连接 Slack"),
                    icon: needsOwnerOnly ? "person.badge.key" : "link",
                    prominent: true
                ) {
                    guard !isDemo else { return }
                    SlackSetupWindow.show(
                        model: model,
                        initialOwnerId: slackOwnerUserId ?? slackStatus?.ownerUserId
                    ) {
                        pollTrigger += 1
                        HostModeSetupWindow.bringForward()
                    }
                }
                .disabled(model.client == nil && !isDemo)
            }
        }
    }

    // MARK: - Optional Always-On Section

    private var alwaysOnSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(L.t("For Always-On Macs", "常开 Mac 建议"))
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(.secondary)
                .padding(.leading, 4)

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
                RoundedRectangle(cornerRadius: 11, style: .continuous)
                    .fill(Color.primary.opacity(scheme == .dark ? 0.05 : 0.03))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 11, style: .continuous)
                    .strokeBorder(Theme.hairline(scheme), lineWidth: 0.5)
            )
        }
    }

    private func optionalToggleRow(title: String, detail: String, isOn: Binding<Bool>) -> some View {
        HStack(alignment: .center, spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.system(size: 13, weight: .medium))
                Text(detail)
                    .font(.system(size: 11.5))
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
        .fixedSize(horizontal: false, vertical: true)
    }

    private func advisoryRow(_ advisory: HostModeGate.Advisory) -> some View {
        HStack(alignment: .center, spacing: 8) {
            Circle()
                .fill(Theme.amber.opacity(0.85))
                .frame(width: 6, height: 6)
            Text(advisory.text)
                .font(.system(size: 11.5))
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            if let cmd = advisory.powerCommand, !cmd.isEmpty {
                SoftButton(
                    title: copiedPower ? L.t("Copied", "已复制") : L.t("Copy Power Command", "复制电源命令"),
                    icon: copiedPower ? Icons.copied : Icons.copy
                ) {
                    copyPowerCommand(cmd)
                }
                .tip(cmd)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
    }

    // MARK: - Footer

    private var footer: some View {
        HStack(spacing: 10) {
            HStack(spacing: 6) {
                if !hasLoaded {
                    ProgressView().controlSize(.mini)
                    Text(L.t("Checking this Mac…", "正在检查这台 Mac…"))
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

            SoftButton(title: L.t("Cancel", "取消"), icon: "xmark") {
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
        .padding(.top, 2)
    }

    // MARK: - Live Probing & Actions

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
        liveFullDiskAccess = fda.grant
        PermissionCenter.shared.syncFullDiskAccess(fda.grant)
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
            // Fallback when `host check` isn't available yet on an older CLI:
            // fetch installPlan & config until `installPlan()` succeeds, then only poll daemon status.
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
                await model.refreshMossStatus()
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
