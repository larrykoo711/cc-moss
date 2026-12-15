import AppKit
import CoreServices
import MossKit
import SwiftUI

/// One place that knows where every permission stands: Accessibility (from
/// the shortcut center), notifications (from NotificationStatus) and
/// Automation for the terminal sessions open in.
@MainActor @Observable
final class PermissionCenter {
    static let shared = PermissionCenter()

    private(set) var automation: [AutomationTarget: Grant] = [:]
    /// Unified Full Disk Access status (prefers daemon CLI `host check --json`,
    /// falling back to the app's own probe only when unavailable or unknown).
    private(set) var fullDiskAccess: Grant = .unknown
    /// Allowed before, gone now: an update took it away.
    private(set) var accessLost = false
    /// Screenshots pin what they show instead of asking macOS.
    @ObservationIgnored var pinned = false
    @ObservationIgnored private let memory = AccessibilityMemory()
    /// Single-flight guard so overlapping 2 s ticks never pile up on slow TCC probes.
    @ObservationIgnored private var refreshTask: Task<Void, Never>?
    /// Monotonic generation bumped on every external `syncFullDiskAccess` / `pin` so an
    /// in-flight probe started earlier can never overwrite a fresher verdict.
    @ObservationIgnored private var fdaVersion: UInt64 = 0

    var accessibility: Grant {
        get { accessOverride ?? (HotKeyCenter.shared.trust.allowed ? .allowed : .denied) }
        set { accessOverride = newValue }
    }

    private var accessOverride: Grant?

    func accessibilityNeeded(_ terminals: TerminalPrefs) -> Bool {
        PermissionNeeds.accessibility(shortcut: HotKeyCenter.shared.shortcut,
                                      terminal: terminals.current?.terminal, style: terminals.openStyle)
    }

    func targets(_ terminals: TerminalPrefs) -> [AutomationTarget] {
        terminals.current.map { PermissionNeeds.automation(for: $0, style: terminals.openStyle) } ?? []
    }

    /// At launch, before anything records the new state.
    /// Probes Full Disk Access & Automation strictly off `@MainActor` so macOS TCC can never stall launch.
    func checkAtLaunch(terminals: TerminalPrefs, client: MossClient? = nil) {
        let trusted = AXIsProcessTrusted()
        accessLost = memory.lost(trusted: trusted, needed: accessibilityNeeded(terminals))
        memory.record(trusted: trusted)
        startProbe(targets: targets(terminals), client: client)
    }

    /// Look again (the settings page does this every couple of seconds).
    func refresh(terminals: TerminalPrefs, client: MossClient? = nil) {
        guard !pinned else { return }
        HotKeyCenter.shared.recheckTrust()
        let trusted = accessibility == .allowed
        memory.record(trusted: trusted)
        if trusted { accessLost = false }
        startProbe(targets: targets(terminals), client: client)
    }

    /// Updates cached Full Disk Access status from an external unified probe
    /// (e.g. `WelcomeView`, `HostModeSetupSheet`, or `HostReadinessCard`) so all views stay in sync.
    func syncFullDiskAccess(_ grant: Grant) {
        guard !pinned else { return }
        fdaVersion &+= 1
        if grant != fullDiskAccess { fullDiskAccess = grant }
    }

    private func startProbe(targets: [AutomationTarget], client: MossClient?) {
        guard !pinned, refreshTask == nil else { return }
        let version = fdaVersion
        refreshTask = Task { [weak self] in
            async let fdaTask = FullDiskAccess.probeEffective(client: client)
            async let automationTask = Self.checkAutomationAsync(targets)
            let fda = await fdaTask
            let found = await automationTask
            guard let self else { return }
            defer { self.refreshTask = nil }
            guard !self.pinned, !Task.isCancelled else { return }
            if let fda, self.fdaVersion == version, fda.grant != self.fullDiskAccess {
                self.fullDiskAccess = fda.grant
            }
            if found != self.automation { self.automation = found }
        }
    }

    func pin(accessibility: Grant, automation: [AutomationTarget: Grant], lost: Bool = false, fullDiskAccess: Grant? = nil) {
        pinned = true
        fdaVersion &+= 1
        refreshTask?.cancel()
        refreshTask = nil
        self.accessibility = accessibility
        self.automation = automation
        if let fullDiskAccess { self.fullDiskAccess = fullDiskAccess }
        accessLost = lost
    }

    /// How many need you; the sidebar shows a dot when it's more than none.
    func attention(terminals: TerminalPrefs, mode: MossMode = .steward, documentsAccess: Bool? = nil) -> Int {
        PermissionSummary.attention(accessibility: accessibility,
                                    accessibilityNeeded: accessibilityNeeded(terminals),
                                    notifications: NotificationStatus.shared.auth,
                                    automation: targets(terminals).map { automation[$0] ?? .unknown },
                                    fullDiskAccess: fullDiskAccess,
                                    fullDiskAccessNeeded: mode == .host,
                                    documentsAccess: documentsAccess)
    }

    /// The banner's "Later": no more reminders until it's allowed again.
    func dismissLost() {
        memory.dismiss()
        accessLost = false
    }

    static func allowAccessibility(preferredWindow: NSWindow? = nil) {
        let anchorWindow = preferredWindow ?? NSApp.keyWindow ?? NSApp.mainWindow
        Task { @MainActor in
            guard await HotKeyCenter.shared.askForAccessibility() else { return }
            PermissionWindowArranger.openSettingsBesideCurrentWindow(
                url: Opener.accessibilitySettings,
                preferredWindow: anchorWindow
            )
        }
    }

    /// Runs `AEDeterminePermissionToAutomateTarget` off `@MainActor` so it never blocks UI rendering.
    private nonisolated static func checkAutomationAsync(_ targets: [AutomationTarget]) async -> [AutomationTarget: Grant] {
        guard !targets.isEmpty else { return [:] }
        return await withCheckedContinuation { continuation in
            DispatchQueue.global(qos: .utility).async {
                var found: [AutomationTarget: Grant] = [:]
                for target in targets { found[target] = Self.check(target) }
                continuation.resume(returning: found)
            }
        }
    }

    /// Asks macOS without prompting. It can only tell while the other app is
    /// running; otherwise the answer is "unknown" and macOS asks on first use.
    nonisolated static func check(_ target: AutomationTarget) -> Grant {
        var address = AEAddressDesc()
        let id = Array(target.bundleID.utf8)
        let made = id.withUnsafeBytes { AECreateDesc(typeApplicationBundleID, $0.baseAddress, $0.count, &address) }
        guard made == noErr else { return .unknown }
        defer { AEDisposeDesc(&address) }
        return Grant(automationStatus: AEDeterminePermissionToAutomateTarget(&address, typeWildCard, typeWildCard, false))
    }
}

/// Settings › Permissions: everything cc-moss asks macOS for, where it
/// stands, and the one thing to do about it.
struct PermissionsSettings: View {
    let model: AppModel
    var center: PermissionCenter = .shared
    @State private var appActive = NSApp.isActive

    var body: some View {
        let isHost = model.mossDesk.status?.mode == .host
        let documentsAccess = model.mossDesk.status?.tccDocumentsAccess
        SettingsCard(title: L.t("System", "系统")) {
            PermissionRow(kind: .accessibility, needed: center.accessibilityNeeded(model.terminals))
            PermissionRow(kind: .notifications, divider: false)
        }
        SettingsCard(title: L.t("Host & Files", "主机与文件")) {
            PermissionRow(
                kind: .fullDiskAccess,
                needed: isHost,
                cliPath: model.cliPath ?? model.client?.executable,
                divider: true
            )
            PermissionRow(kind: .filesAndFolders,
                          needed: documentsAccess == false,
                          documentsAccess: documentsAccess,
                          divider: false)
        }
        VStack(alignment: .leading, spacing: 6) {
            SettingsCard(title: L.t("Automation", "自动化")) {
                let targets = center.targets(model.terminals)
                if targets.isEmpty {
                    let name = model.terminals.current?.terminal.displayName ?? L.t("Your terminal", "你的终端")
                    CardRow(title: L.t("\(name) needs no permission", "\(zhPad(name, leading: false))无需自动化权限"),
                            detail: nil,
                            divider: false) { EmptyView() }
                } else {
                    ForEach(Array(targets.enumerated()), id: \.element) { i, target in
                        PermissionRow(kind: .automation(target), divider: i < targets.count - 1)
                    }
                }
            }
            Text(L.t("If a permission stops working after an update, toggle cc-moss off and on in System Settings.",
                     "升级后权限若失效，在系统设置里重新开关一次即可。"))
                .font(.system(size: 11))
                .foregroundStyle(.tertiary)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 12)
        }
        .task(id: appActive) {
            guard appActive else { return }
            while !Task.isCancelled {
                center.refresh(terminals: model.terminals, client: model.client)
                if !center.pinned { await NotificationStatus.shared.refresh() }
                try? await Task.sleep(for: .seconds(2))
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            appActive = true
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didResignActiveNotification)) { _ in
            appActive = false
        }
    }
}

/// A permission cc-moss uses.
enum PermissionKind: Equatable {
    case accessibility
    case notifications
    case fullDiskAccess
    case filesAndFolders
    case automation(AutomationTarget)
}

/// One permission: what it's for, where it stands, and a button when there's
/// something to do. The Permissions page lists them all; other pages show the
/// same row, in their own words, where the missing one is felt.
struct PermissionRow: View {
    let kind: PermissionKind
    /// Something uses it right now; when not, a missing one is no warning.
    var needed = true
    /// Optional `tcc_documents_access` probe reported by `cc-moss moss status --json`.
    var documentsAccess: Bool? = nil
    /// Resolved `cc-moss` executable path used to build a Full Disk Access drag target.
    var cliPath: String? = nil
    var showsDragTarget = true
    var dragTargetOverride: PermissionDragTarget? = nil
    var title: String?
    var detail: String?
    var divider = true
    var center: PermissionCenter = .shared
    var notifications: NotificationStatus = .shared
    @Environment(\.colorScheme) private var scheme
    @Environment(\.demoPermissionDragTargets) private var demoDragTargets

    private var resolvedDragTarget: PermissionDragTarget? {
        guard showsDragTarget, grant != .allowed else { return nil }
        let dragKind: PermissionDragTarget.Kind
        switch kind {
        case .accessibility:
            dragKind = .accessibility
        case .fullDiskAccess:
            dragKind = .fullDiskAccess
        case .notifications, .filesAndFolders, .automation:
            return nil
        }
        let target = dragTargetOverride
            ?? demoDragTargets[dragKind]
            ?? PermissionDragCache.resolve(
                for: dragKind,
                bundleURL: Bundle.main.bundleURL,
                cliPath: cliPath
            )
        return target.isDraggable ? target : nil
    }

    var body: some View {
        let dragTarget = resolvedDragTarget
        VStack(spacing: 0) {
            CardRow(title: title ?? defaultTitle, detail: detail ?? defaultDetail, divider: divider && dragTarget == nil) {
                HStack(spacing: 10) {
                    StatusLabel(text: statusText, symbol: symbol, tint: tint, textTint: statusTextTint)
                    button
                }
            }
            if let dragTarget {
                DraggablePermissionTargetView(
                    target: dragTarget,
                    style: .card,
                    dockSide: PermissionDockState.shared.side,
                    settingsAdjacent: PermissionDockState.shared.settingsAdjacent
                )
                    .padding(.horizontal, 12)
                    .padding(.top, -4)
                    .padding(.bottom, 12)
                if divider {
                    Rectangle().fill(Color.primary.opacity(0.05)).frame(height: 1).padding(.horizontal, 12)
                }
            }
        }
    }

    // MARK: - State

    private var grant: Grant {
        switch kind {
        case .accessibility: center.accessibility
        case .notifications:
            switch notifications.auth {
            case .allowed: .allowed
            case .denied, .unavailable: .denied
            case .notDetermined, .unknown: .notAsked
            }
        case .fullDiskAccess: center.fullDiskAccess
        case .filesAndFolders:
            switch documentsAccess {
            case true?: .allowed
            case false?: .denied
            case nil: .unknown
            }
        case let .automation(target): center.automation[target] ?? .unknown
        }
    }

    private var unavailable: Bool { kind == .notifications && notifications.auth == .unavailable }

    private var statusText: String {
        if unavailable { return L.t("Unavailable", "用不了") }
        if kind == .accessibility, center.accessLost, grant != .allowed { return L.t("Lost in the update", "升级后失效") }
        if kind == .fullDiskAccess, !needed, grant != .allowed { return L.t("Optional", "可选") }
        if kind == .filesAndFolders {
            switch grant {
            case .allowed: return L.t("Allowed", "已允许")
            case .denied: return L.t("Needs re-grant", "需重新允许")
            case .notAsked, .unknown: return L.t("Not checked", "暂未检测")
            }
        }
        return switch grant {
        case .allowed: L.t("Allowed", "已允许")
        case .denied: L.t("Not allowed", "未允许")
        case .notAsked: L.t("Not asked yet", "还没问过")
        case .unknown: L.t("Asks on first use", "用到时再问")
        }
    }

    private var symbol: String {
        switch grant {
        case .allowed: "checkmark.circle.fill"
        case .denied: needed ? "exclamationmark.triangle.fill" : "minus.circle"
        case .notAsked, .unknown: "circle.dashed"
        }
    }

    private var tint: Color {
        switch grant {
        case .allowed: Theme.okText(scheme)
        case .denied: needed ? Theme.amberText(scheme) : .secondary
        case .notAsked, .unknown: .secondary
        }
    }

    private var statusTextTint: Color {
        if grant == .denied, needed { return Theme.amberText(scheme) }
        return .secondary
    }

    // MARK: - Words

    private var defaultTitle: String {
        switch kind {
        case .accessibility: L.t("Accessibility", "辅助功能")
        case .notifications: L.t("Notifications", "通知")
        case .fullDiskAccess: L.t("Full Disk Access", "完全磁盘访问权限")
        case .filesAndFolders: L.t("Documents folder", "文稿文件夹")
        case .automation(.systemEvents): L.t("Control System Events", "控制 System Events")
        case let .automation(.terminal(t)): L.t("Control \(t.displayName)", "控制「\(t.displayName)」")
        }
    }

    private var defaultDetail: String {
        switch kind {
        case .accessibility:
            let k = HotKeyCenter.shared.shortcut.tapKey?.glyph ?? "⌃"
            return needed
                ? L.t("For double-\(k) shortcut and Terminal tabs.",
                      "用于连按 \(k) 快捷键与终端标签页。")
                : L.t("Not needed by your current settings.",
                      "当前设置用不到。")
        case .notifications:
            if unavailable {
                return L.t("Move cc-moss to Applications first.", "移至「应用程序」后可用。")
            }
            return L.t("Alerts when a session needs you or stops.", "会话等你或断了时弹窗提醒。")
        case .fullDiskAccess:
            return L.t("Lets Moss access Documents and Desktop.",
                       "主人模式下访问文稿与桌面。")
        case .filesAndFolders:
            return L.t("Open and restore sessions in Documents.",
                       "在文稿里打开和恢复会话。")
        case .automation(.systemEvents):
            return L.t("Opens new tabs in Terminal.", "在「终端」里打开新标签页。")
        case .automation(.terminal):
            return L.t("Opens sessions here.", "在这里打开会话。")
        }
    }

    // MARK: - The one thing to do

    @ViewBuilder private var button: some View {
        switch (kind, grant) {
        case (.accessibility, .denied):
            SoftButton(title: L.t("Allow", "去允许"), icon: "hand.raised", prominent: needed) {
                PermissionCenter.allowAccessibility()
            }
        case (.notifications, .notAsked):
            SoftButton(title: L.t("Allow", "去允许"), icon: "bell.badge", prominent: true) {
                Task { await notifications.request() }
            }
            .tip(L.t("macOS asks you once", "macOS 会问你一次"))
        case (.notifications, .denied) where !unavailable:
            SoftButton(title: L.t("Open Settings", "去设置"), icon: Icons.settings) {
                NotificationStatus.openSystemSettings()
            }
            .tip(L.t("System Settings › Notifications", "系统设置 › 通知"))
        case (.fullDiskAccess, let g) where g != .allowed:
            SoftButton(title: L.t("Allow", "去允许"), icon: "lock.open", prominent: needed) {
                PermissionWindowArranger.openSettingsBesideCurrentWindow(url: Opener.fullDiskAccessSettings)
            }
            .tip(L.t("Privacy & Security › Full Disk Access", "隐私与安全性 › 完全磁盘访问权限"))
        case (.filesAndFolders, .denied):
            SoftButton(title: L.t("Open Settings", "去设置"), icon: Icons.settings, prominent: true) {
                NSWorkspace.shared.open(Opener.filesAndFoldersSettings)
            }
            .tip(L.t("macOS can reset folder access after an update; allow it again under Privacy & Security › Files & Folders.",
                     "更新后系统可能重置目录权限，在隐私与安全性 › 文件和文件夹里重新勾选就好。"))
        case (.filesAndFolders, .unknown):
            SoftButton(title: L.t("Open Settings", "去设置"), icon: Icons.settings) {
                NSWorkspace.shared.open(Opener.filesAndFoldersSettings)
            }
            .tip(L.t("Privacy & Security › Files & Folders", "隐私与安全性 › 文件和文件夹"))
        case (.automation, .denied):
            SoftButton(title: L.t("Open Settings", "去设置"), icon: Icons.settings) {
                NSWorkspace.shared.open(Opener.automationSettings)
            }
            .tip(L.t("Privacy & Security › Automation", "隐私与安全性 › 自动化"))
        default:
            EmptyView()
        }
    }
}

/// A small coloured symbol and a word: where a permission stands.
private struct StatusLabel: View {
    let text: String
    let symbol: String
    let tint: Color
    var textTint: Color = .secondary

    var body: some View {
        HStack(spacing: 4) {
            Image(systemName: symbol).font(.system(size: 12, weight: .semibold)).foregroundStyle(tint)
            Text(text).font(.system(size: 12)).foregroundStyle(textTint)
        }
        .lineLimit(1)
        .fixedSize()
        .accessibilityElement(children: .combine)
    }
}

/// At the top of the panel when an update took Accessibility away: the
/// shortcut went quiet, and this says why before you go looking.
struct AccessLostBanner: View {
    var center: PermissionCenter = .shared
    @Environment(\.colorScheme) private var scheme

    @MainActor static func shows() -> Bool {
        let center = PermissionCenter.shared
        return center.accessLost && center.accessibility != .allowed
    }

    var body: some View {
        HStack(spacing: 10) {
            ZStack {
                RoundedRectangle(cornerRadius: 6).fill(Theme.amber.opacity(scheme == .dark ? 0.22 : 0.14))
                Image(systemName: "hand.raised").font(.system(size: 11, weight: .semibold)).foregroundStyle(Theme.amber)
            }
            .frame(width: 24, height: 24)
            .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                Text(L.t("Allow Accessibility again", "需要重新允许辅助功能"))
                    .font(.system(size: 13, weight: .medium))
                Text(L.t("The update turned it off.", "升级后失效了，快捷键暂时不响应。"))
                    .font(.system(size: 11))
                    .foregroundStyle(.secondary)
            }
            .lineLimit(1)
            Spacer(minLength: 8)
            SoftButton(title: L.t("Allow", "去允许"), icon: "hand.raised", prominent: true) {
                PermissionCenter.allowAccessibility()
            }
            Button { center.dismissLost() } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(.secondary)
                    .frame(width: 20, height: 20)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PressStyle())
            .tip(L.t("Not now; Settings › Permissions has it", "先不管，设置 › 权限里随时能开"))
            .accessibilityLabel(L.t("Not now", "先不管"))
        }
        .padding(.leading, 10)
        .padding(.trailing, 6)
        .frame(height: 44)
        .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(Theme.amber.opacity(scheme == .dark ? 0.14 : 0.08)))
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(Theme.amber.opacity(0.18)))
    }
}
