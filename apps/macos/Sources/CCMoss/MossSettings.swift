import AppKit
import MossKit
import SwiftUI

/// Settings › Moss: Moss itself (on or off, how long it has run), then
/// the cc-moss daemon it lives in, with Start when that isn't running.
struct MossSettings: View {
    let model: AppModel
    /// Screenshots pass a fixed check and nothing is asked of cc-moss.
    var demo: DaemonCheck?
    var mossDemo: MossCheck?
    @State private var check: DaemonCheck
    @State private var refreshing = false
    @State private var starting = false
    @State private var problem: String?
    @State private var liveMode: MossMode?
    @State private var appActive = NSApp.isActive
    @State private var lastRefreshAt = Date.distantPast
    @Environment(\.colorScheme) private var scheme

    init(model: AppModel, demo: DaemonCheck? = nil, mossDemo: MossCheck? = nil) {
        self.model = model
        self.demo = demo
        self.mossDemo = mossDemo
        _check = State(initialValue: demo ?? model.settingsCache.daemonCheck ?? .checking)
        _liveMode = State(initialValue: mossDemo?.status?.mode ?? model.settingsCache.mossMode ?? model.mossDesk.status?.mode)
    }

    private var shown: DaemonCheck { demo ?? check }
    private var currentMode: MossMode {
        mossDemo?.status?.mode ?? liveMode ?? model.mossDesk.status?.mode ?? .steward
    }

    private var detail: String {
        if let problem { return problem }
        if case .failed(let why) = shown { return why }
        return L.t("Starts at login and keeps Moss running.",
                   "登录时自动启动，在后台替你守着 Moss。")
    }

    var body: some View {
        MossCard(model: model, demo: mossDemo, onModeChange: { liveMode = $0 })
        HostReadinessCard(model: model, mode: currentMode, demo: demo != nil || mossDemo != nil)
        MossCheckupCard(model: model, demo: demo != nil || mossDemo != nil)
        MossSearchCard(model: model, demo: demo != nil || mossDemo != nil)
        SettingsCard(title: L.t("Background Service", "后台服务")) {
            CardRow(title: shown.line(),
                    detail: detail,
                    divider: false) {
                control
            }
        }
        Text(L.t("You rarely need to touch this. It restarts on its own if it stops.",
                 "平时不用管它，意外停了也会自己重新跑起来。"))
            .font(.system(size: 11))
            .foregroundStyle(.tertiary)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 12)
            .task(id: model.cliPath) {
                guard demo == nil else { return }
                await refresh()
                while !Task.isCancelled {
                    do {
                        try await Task.sleep(for: .seconds(5))
                    } catch {
                        break
                    }
                    guard !Task.isCancelled else { break }
                    if appActive {
                        await refresh()
                    }
                }
            }
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
                appActive = true
                guard demo == nil, Date().timeIntervalSince(lastRefreshAt) >= 3 else { return }
                Task { await refresh() }
            }
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.didResignActiveNotification)) { _ in
                appActive = false
            }
    }

    @ViewBuilder private var control: some View {
        if starting {
            ProgressView().controlSize(.small)
        } else if let status = shown.status, status.running {
            HStack(spacing: 4) {
                Image(systemName: "checkmark.circle.fill").font(.system(size: 12, weight: .semibold)).foregroundStyle(Theme.okText(scheme))
                Text(L.t("Running", "运行中")).font(.system(size: 12)).foregroundStyle(.secondary)
            }
            .fixedSize()
            .accessibilityElement(children: .combine)
        } else if shown.status != nil {
            SoftButton(title: L.t("Start", "启动"), icon: "play.fill", prominent: true) { start() }
                .disabled(model.client == nil || demo != nil)
        }
    }

    private func refresh() async {
        guard !refreshing else { return }
        refreshing = true
        defer { refreshing = false }
        lastRefreshAt = Date()
        guard let client = model.client else {
            check = .failed(L.t("The app can't find cc-moss in Terminal.", "找不到终端里的 cc-moss。"))
            return
        }
        do {
            let status = try await client.daemonStatus()
            withTransaction(Transaction(animation: nil)) {
                check = .known(status)
                model.settingsCache.daemonCheck = .known(status)
                if status.running { problem = nil }
            }
        } catch {
            withTransaction(Transaction(animation: nil)) {
                check = .failed(AppModel.describe(error))
            }
        }
    }

    private func start() {
        guard let client = model.client, !starting else { return }
        starting = true
        Task {
            do {
                try await client.startDaemon()
                problem = nil
            } catch {
                problem = L.t("Didn't start: \(error)", "没能启动：\(error)")
            }
            await refresh()
            starting = false
        }
    }
}

/// The Moss card: its status line and switch, assistant backend, permission mode,
/// quick entry points, and macOS Documents TCC guidance when missing.
private struct MossCard: View {
    let model: AppModel
    var demo: MossCheck?
    var onModeChange: (MossMode) -> Void = { _ in }
    @State private var check: MossCheck = .checking
    @State private var activeRefreshes = 0
    @State private var on: Bool
    @State private var busy = false
    @State private var problem: String?
    @State private var backend: AgentKind
    @State private var agentStatuses: [AgentKind: InstallPlan.AgentStatus] = [:]
    @State private var checkingBackend = false
    @State private var loginNeededAgent: AgentKind?
    @State private var pendingBackend: AgentKind?
    @State private var switchingBackend = false
    @State private var backendProblem: String?
    @State private var mode: MossMode
    @State private var savingMode = false
    @State private var switchingMode: MossMode?
    @State private var switchingModeUntil: Date?
    @State private var modeProblem: String?
    @State private var slackStatus: SlackStatus?
    @State private var appActive = NSApp.isActive
    @State private var lastRefreshAt = Date.distantPast

    init(model: AppModel, demo: MossCheck? = nil, onModeChange: @escaping (MossMode) -> Void = { _ in }) {
        self.model = model
        self.demo = demo
        self.onModeChange = onModeChange
        let cachedCheck = demo ?? model.settingsCache.mossCheck ?? model.mossDesk.status.map { .known($0) } ?? .checking
        let initial = demo?.status ?? model.settingsCache.mossCheck?.status ?? model.mossDesk.status
        _check = State(initialValue: cachedCheck)
        _on = State(initialValue: initial?.enabled ?? true)
        _backend = State(initialValue: initial?.backend ?? .claude)
        _mode = State(initialValue: initial?.mode ?? model.settingsCache.mossMode ?? .steward)
        _slackStatus = State(initialValue: model.settingsCache.slackStatus)
    }

    private var shown: MossCheck { demo ?? check }
    private var currentBackend: AgentKind { demo?.status?.backend ?? backend }
    private var currentMode: MossMode { demo?.status?.mode ?? mode }

    private var statusDetail: String {
        if let problem { return problem }
        if let statusProblem = shown.status?.problem() { return statusProblem }
        return switch currentBackend {
        case .claude:
            L.t("Watches your sessions using your Claude Code account; idle time costs nothing.",
                "一直在线的小助手，用你的 Claude Code 账号照看会话，闲着不花额度。")
        case .agy:
            L.t("Watches your sessions using your Antigravity account; idle time costs nothing.",
                "一直在线的小助手，用你的 Antigravity 账号照看会话，闲着不花额度。")
        }
    }

    private var backendDetail: String {
        if checkingBackend {
            return L.t("Checking assistant status…", "正在检查助手状态…")
        }
        if switchingBackend {
            return L.t("Switching assistant and restarting Moss…", "正在切换助手并重启 Moss…")
        }
        if let backendProblem { return backendProblem }
        return L.t("Switching restarts Moss automatically. Memory stays intact.",
                   "切换会自动重启 Moss，记忆都会保留。")
    }

    private var modeDetail: String {
        if savingMode || switchingMode != nil {
            return L.t("Saving permission mode…", "正在保存权限模式…")
        }
        if let modeProblem { return modeProblem }
        return L.t("Steward watches sessions; Host allows remote control.",
                   "管家只管会话；主人可远程管理这台 Mac。")
    }

    private var backendBinding: Binding<AgentKind> {
        Binding(
            get: { currentBackend },
            set: { next in
                guard demo == nil, !switchingBackend, !checkingBackend,
                      MossSwitchPolicy.backendSwitchRequiresRestart(from: currentBackend, to: next) else { return }
                prepareBackendSwitch(to: next)
            }
        )
    }

    private var modeBinding: Binding<MossMode> {
        Binding(
            get: { currentMode },
            set: { next in
                guard demo == nil, !savingMode, next != currentMode else { return }
                if MossSwitchPolicy.modeSwitchRequiresConfirmation(from: currentMode, to: next) {
                    HostModeSetupWindow.show(model: model) { _, _ in
                        mode = .host
                        switchingMode = .host
                        switchingModeUntil = Date().addingTimeInterval(15)
                        modeProblem = nil
                        onModeChange(.host)
                        // `HostModeSetupSheet.enableHostMode()` already awaited `model.refreshMossStatus()`,
                        // so sync directly instead of triggering a duplicate status refresh.
                        if model.mossDesk.status != nil {
                            lastRefreshAt = Date()
                            syncFromModel()
                        } else {
                            Task { await refresh(skipIfBusy: false) }
                        }
                        SettingsWindow.bringToFront()
                    }
                } else {
                    applyMode(next)
                }
            }
        )
    }

    private var resolvedBotAvatarPath: String? {
        shown.status?.kube?.botAvatarPath ?? slackStatus?.botAvatarPath
    }

    private var resolvedBotName: String {
        slackStatus?.botDisplayName
            ?? shown.status?.kube?.botName
            ?? slackStatus?.botName
            ?? "Moss"
    }

    private var isSlackConnected: Bool {
        slackStatus?.connected == true || shown.status?.kube?.slackConnected == true
    }

    private var ownerSummary: (name: String, avatarPath: String?)? {
        guard currentMode == .host, let slack = slackStatus, slack.connected,
              let uid = slack.ownerUserId, !uid.isEmpty else {
            return nil
        }
        let name = slack.ownerDisplay()
        return (name, slack.ownerAvatarPath)
    }

    private var folderDetail: String {
        let base = L.t("Its memory, skills and settings live here.", "它的记忆、技能和设置都在这里。")
        guard let home = shown.status?.home, !home.isEmpty else { return base }
        return Grouping.tilde(home, home: NSHomeDirectory())
    }

    var body: some View {
        SettingsCard(title: "Moss") {
            mossHeaderRow
            CardRow(title: L.t("Moss assistant", "Moss 使用的助手"), detail: backendDetail) {
                if switchingBackend || checkingBackend {
                    ProgressView().controlSize(.small)
                } else {
                    HStack(spacing: 8) {
                        if let agent = loginNeededAgent {
                            SoftButton(title: L.t("Sign In", "去登录"), icon: "terminal", prominent: true) {
                                model.openAgentLogin(agent)
                            }
                        }
                        AgentSlidingSwitch(selection: backendBinding, style: .compact)
                            .disabled(model.client == nil && demo == nil)
                    }
                }
            }
            permissionModeRow
            CardRow(title: L.t("Talk to Moss", "和 Moss 聊聊"),
                    detail: L.t("Ask it something, or try a quick action.", "问它点什么，或者试试快捷动作。")) {
                SoftButton(title: L.t("Open", "打开"), icon: "bubble.left.and.text.bubble.right") {
                    if demo == nil { AppDelegate.show(.moss) }
                }
            }
            CardRow(title: L.t("Moss's folder", "Moss 的文件夹"),
                    detail: folderDetail,
                    divider: false) {
                SoftButton(title: L.t("Show in Finder", "在 Finder 中显示"), icon: "folder") {
                    if demo == nil, let home = shown.status?.home {
                        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: home)])
                    }
                }
                .disabled(shown.status?.home == nil)
            }
            .tip(shown.status?.home ?? L.t("Its memory, skills and settings live here.", "它的记忆、技能和设置都在这里。"))
        }
        Text(L.t("To give Moss a rest, turn it off here. It stays off until you turn it back on.",
                 "想让 Moss 休息就在这里关掉，它会一直关着，直到你再打开。"))
            .font(.system(size: 11))
            .foregroundStyle(.tertiary)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 12)
            .onAppear {
                if let s = demo?.status {
                    withTransaction(Transaction(animation: nil)) {
                        on = s.enabled
                        backend = s.backend
                        mode = s.mode
                    }
                }
            }
            .onChange(of: mode) { _, new in
                onModeChange(new)
            }
            .task(id: model.cliPath) {
                guard demo == nil else { return }
                await loadConfig()
                await refresh(skipIfBusy: false)
                while !Task.isCancelled {
                    do {
                        try await Task.sleep(for: .seconds(5))
                    } catch {
                        break
                    }
                    guard !Task.isCancelled else { break }
                    if appActive {
                        await refresh(skipIfBusy: true)
                    }
                }
            }
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
                appActive = true
                guard demo == nil, Date().timeIntervalSince(lastRefreshAt) >= 3 else { return }
                Task { await refresh(skipIfBusy: true) }
            }
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.didResignActiveNotification)) { _ in
                appActive = false
            }
            .alert(
                L.t("Switch Moss assistant?", "切换 Moss 使用的助手？"),
                isPresented: Binding(
                    get: { pendingBackend != nil },
                    set: { if !$0 { pendingBackend = nil } }
                ),
                presenting: pendingBackend
            ) { target in
                let running = shown.status?.running ?? true
                Button(running ? L.t("Switch and Restart", "切换并重启") : L.t("Switch", "切换")) {
                    pendingBackend = nil
                    switchBackend(to: target)
                }
                Button(L.t("Cancel", "取消"), role: .cancel) {
                    pendingBackend = nil
                }
            } message: { target in
                if shown.status?.running ?? true {
                    Text(L.t("Switching to \(target.displayName) restarts Moss automatically. Its memory and files stay intact.",
                             "切换到 \(target.displayName) 后会自动重启 Moss，历史记忆与档案都会保留。"))
                } else {
                    Text(L.t("Moss will use \(target.displayName) next time it starts. Its memory and files stay intact.",
                             "下次启动时，Moss 会改用 \(target.displayName)，历史记忆与档案都会保留。"))
                }
            }
        if let notice = shown.status?.blockedNotice() {
            MossSettingsBlockedBanner(notice: notice, demo: demo != nil) {
                model.openMossWindow()
            }
        }
        if shown.status?.tccDocumentsAccess == false {
            MossTccBanner(demo: demo != nil)
        }
    }

    private var mossHeaderRow: some View {
        VStack(spacing: 0) {
            HStack(alignment: .center, spacing: 12) {
                Group {
                    if resolvedBotAvatarPath != nil || isSlackConnected {
                        SlackAvatarImage(
                            path: resolvedBotAvatarPath,
                            name: resolvedBotName,
                            size: 32,
                            showSlackBadge: isSlackConnected
                        )
                    } else {
                        MossAvatar(size: 32, muted: shown.status?.enabled == false || shown.status?.running == false)
                    }
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text(shown.line()).font(.system(size: 14, weight: .medium))
                    Text(statusDetail)
                        .font(.system(size: 12))
                        .foregroundStyle(Theme.caption)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 12)
                if busy {
                    ProgressView().controlSize(.small)
                } else {
                    Toggle("", isOn: $on)
                        .toggleStyle(.switch)
                        .cursor(.pointingHand)
                        .labelsHidden()
                        .controlSize(.small)
                        .disabled(model.client == nil || shown.status == nil)
                        .onChange(of: on) { _, value in
                            if value != shown.status?.enabled { set(value) }
                        }
                }
            }
            .padding(12)
            .frame(minHeight: 54)
            Rectangle().fill(Color.primary.opacity(0.05)).frame(height: 1).padding(.horizontal, 12)
        }
    }

    private var permissionModeRow: some View {
        VStack(spacing: 0) {
            HStack(alignment: .center, spacing: 12) {
                VStack(alignment: .leading, spacing: 3) {
                    Text(L.t("Permission mode", "权限模式")).font(.system(size: 14))
                    Text(modeDetail)
                        .font(.system(size: 12))
                        .foregroundStyle(Theme.caption)
                        .fixedSize(horizontal: false, vertical: true)
                    if let owner = ownerSummary {
                        HStack(spacing: 5) {
                            SlackAvatarImage(path: owner.avatarPath, name: owner.name, size: 15)
                            Text(L.t("Slack Owner: \(owner.name)", "Slack Owner：\(owner.name)"))
                                .font(.system(size: 11, weight: .medium))
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                                .truncationMode(.tail)
                        }
                        .padding(.top, 2)
                    }
                }
                Spacer(minLength: 12)
                if savingMode {
                    ProgressView().controlSize(.small)
                } else {
                    MossModeSlidingSwitch(selection: modeBinding)
                        .disabled(model.client == nil && demo == nil)
                }
            }
            .padding(12)
            .frame(minHeight: 46)
            Rectangle().fill(Color.primary.opacity(0.05)).frame(height: 1).padding(.horizontal, 12)
        }
    }

    private func loadConfig() async {
        guard let client = model.client else { return }
        async let loadedBackend = client.mossBackend()
        async let loadedMode = client.mossMode()
        async let plan = try? client.installPlan()
        async let slack = try? client.slackStatus()
        let b = await loadedBackend
        let m = await loadedMode
        let p = await plan
        let s = await slack
        withTransaction(Transaction(animation: nil)) {
            if !switchingBackend { backend = b }
            if !savingMode && switchingMode == nil {
                mode = m
                model.settingsCache.mossMode = m
                onModeChange(m)
            }
            if let s {
                slackStatus = s
                model.settingsCache.slackStatus = s
                model.settingsCache.slackCheck = .known(s)
            }
            if let p, p.agents != nil {
                var map: [AgentKind: InstallPlan.AgentStatus] = [:]
                for kind in AgentKind.allCases {
                    if let st = p.agentStatus(for: kind) { map[kind] = st }
                }
                agentStatuses = map
            }
        }
    }

    private func refresh(skipIfBusy: Bool = false) async {
        if skipIfBusy, activeRefreshes > 0 { return }
        activeRefreshes += 1
        defer { activeRefreshes -= 1 }
        lastRefreshAt = Date()
        guard model.client != nil else {
            check = .failed(L.t("The app can't find cc-moss in Terminal.", "找不到终端里的 cc-moss。"))
            return
        }
        await model.refreshMossStatus()
        syncFromModel()
    }

    private func syncFromModel() {
        guard model.client != nil else {
            check = .failed(L.t("The app can't find cc-moss in Terminal.", "找不到终端里的 cc-moss。"))
            return
        }
        if let error = model.lastMossStatusError {
            check = .failed(error)
            return
        }
        if let status = model.mossDesk.status {
            withTransaction(Transaction(animation: nil)) {
                check = .known(status)
                model.settingsCache.mossCheck = .known(status)
                if !busy { on = status.enabled }
                if !switchingBackend { backend = status.backend }
                if !savingMode {
                    if let target = switchingMode {
                        if status.mode == target || (switchingModeUntil.map { Date() >= $0 } ?? true) {
                            switchingMode = nil
                            switchingModeUntil = nil
                            mode = status.mode
                            model.settingsCache.mossMode = status.mode
                        }
                    } else {
                        mode = status.mode
                        model.settingsCache.mossMode = status.mode
                    }
                }
            }
        }
    }

    private func set(_ value: Bool) {
        guard let client = model.client, demo == nil, !busy else { return }
        busy = true
        Task {
            do {
                try await client.setMoss(value)
                problem = nil
            } catch {
                problem = value
                    ? L.t("Didn't turn on: \(error)", "没能打开：\(error)")
                    : L.t("Didn't turn off: \(error)", "没能关掉：\(error)")
            }
            await refresh(skipIfBusy: false)
            busy = false
            syncFromModel()
        }
    }

    /// Verifies the target assistant is both installed and signed in before
    /// showing the restart confirmation dialog, so switching never knocks Moss
    /// into a broken or unauthenticated state.
    private func prepareBackendSwitch(to target: AgentKind) {
        guard let client = model.client, demo == nil, !checkingBackend, !switchingBackend else { return }
        checkingBackend = true
        backendProblem = nil
        loginNeededAgent = nil
        Task {
            defer { checkingBackend = false }
            let livePlan = try? await client.installPlan()
            if let livePlan, livePlan.agents != nil {
                var map: [AgentKind: InstallPlan.AgentStatus] = [:]
                for kind in AgentKind.allCases {
                    if let st = livePlan.agentStatus(for: kind) { map[kind] = st }
                }
                agentStatuses = map
            }
            if let status = agentStatuses[target] {
                if !status.installed {
                    backendProblem = L.t("\(target.displayName) isn't installed on this Mac yet.",
                                         "这台 Mac 还没安装 \(target.displayName)。")
                    return
                }
                if status.needsLogin {
                    loginNeededAgent = target
                    backendProblem = L.t("Sign in to \(target.displayName) first.",
                                         "请先登录 \(target.displayName)，再切换。")
                    return
                }
            }
            pendingBackend = target
        }
    }

    private func switchBackend(to target: AgentKind) {
        guard let client = model.client, demo == nil, !switchingBackend else { return }
        let shouldRestart = shown.status?.running ?? true
        switchingBackend = true
        backendProblem = nil
        loginNeededAgent = nil
        Task {
            do {
                try await client.switchMossBackend(target, restartIfRunning: shouldRestart)
                backend = target
                backendProblem = nil
            } catch {
                backendProblem = L.t("Couldn't switch: \(AppModel.describe(error))",
                                     "没能切换：\(AppModel.describe(error))")
            }
            await refresh(skipIfBusy: false)
            switchingBackend = false
            syncFromModel()
        }
    }

    private func applyMode(_ next: MossMode) {
        guard let client = model.client, demo == nil, !savingMode else { return }
        let previous = mode
        savingMode = true
        switchingMode = next
        switchingModeUntil = Date().addingTimeInterval(15)
        mode = next
        modeProblem = nil
        Task {
            do {
                try await client.setMossMode(next)
                modeProblem = nil
            } catch {
                mode = previous
                switchingMode = nil
                switchingModeUntil = nil
                modeProblem = L.t("Couldn't save: \(AppModel.describe(error))",
                                  "没能保存：\(AppModel.describe(error))")
            }
            savingMode = false
            await refresh(skipIfBusy: false)
        }
    }
}

/// Calm banner shown in Settings › Moss when Moss is blocked on sign-in or a terminal prompt.
private struct MossSettingsBlockedBanner: View {
    let notice: MossBlockedNotice
    var demo = false
    let onOpen: () -> Void
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(alignment: .center, spacing: 10) {
            ZStack {
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(Theme.amber.opacity(scheme == .dark ? 0.22 : 0.14))
                Image(systemName: "person.badge.key.fill")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(Theme.amberText(scheme))
            }
            .frame(width: 24, height: 24)
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 2) {
                Text(notice.title)
                    .font(.system(size: 13, weight: .medium))
                Text(notice.detail)
                    .font(.system(size: 11.5))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 10)
            SoftButton(title: notice.button, icon: "terminal", prominent: true) {
                if !demo { onOpen() }
            }
        }
        .padding(12)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(Theme.amber.opacity(scheme == .dark ? 0.14 : 0.08))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Theme.amber.opacity(scheme == .dark ? 0.24 : 0.22), lineWidth: 1)
        )
        .accessibilityElement(children: .contain)
    }
}

/// Calm macOS TCC guidance banner shown when Moss cannot enumerate `~/Documents`.
private struct MossTccBanner: View {
    var demo = false
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(alignment: .center, spacing: 10) {
            ZStack {
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(Theme.amber.opacity(scheme == .dark ? 0.22 : 0.14))
                Image(systemName: "folder.badge.questionmark")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(Theme.amberText(scheme))
            }
            .frame(width: 24, height: 24)
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 2) {
                Text(L.t("Documents folder access needed", "需要访问文稿文件夹"))
                    .font(.system(size: 13, weight: .medium))
                Text(L.t("Allow Full Disk Access in System Settings so Moss can open folders there.",
                         "去系统设置打开完全磁盘访问权限，Moss 才能查看其中的工作区。"))
                    .font(.system(size: 11.5))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 10)
            SoftButton(title: L.t("Allow", "去允许"), icon: "lock.open", prominent: true) {
                if !demo {
                    PermissionWindowArranger.openSettingsBesideCurrentWindow(url: Opener.fullDiskAccessSettings)
                }
            }
            .tip(L.t("Privacy & Security › Full Disk Access", "隐私与安全性 › 完全磁盘访问权限"))
        }
        .padding(12)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(Theme.amber.opacity(scheme == .dark ? 0.14 : 0.08))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Theme.amber.opacity(scheme == .dark ? 0.24 : 0.22), lineWidth: 1)
        )
        .accessibilityElement(children: .contain)
    }
}

/// Settings › Moss › Always-On Mac: sleep prevention, optional boot auto-restore,
/// and live readiness checks mapped to plain human wording via `HostReadinessPresenter`.
/// Expanded in Host mode; tucked behind a quiet disclosure row in Steward mode.
private struct HostReadinessCard: View {
    let model: AppModel
    let mode: MossMode
    var demo = false

    @State private var expandedInSteward = false
    @State private var hoverDisclosure = false
    @State private var preventSleep: Bool
    @State private var autoRestoreOnBoot: Bool
    @State private var loadedFlags: Bool
    @State private var savingFlags: Set<String> = []
    @State private var flagProblem: String?
    @State private var readiness: HostReadiness?
    @State private var checking = false
    @State private var startingDaemon = false
    @State private var checkError: String?
    @State private var copiedPower = false
    @State private var copyResetTask: Task<Void, Never>?
    @Environment(\.colorScheme) private var scheme

    init(model: AppModel, mode: MossMode, demo: Bool = false) {
        self.model = model
        self.mode = mode
        self.demo = demo
        let cached = model.settingsCache.hostReadiness
        _readiness = State(initialValue: cached)
        _preventSleep = State(initialValue: model.settingsCache.preventSleep ?? cached?.preventSleep ?? false)
        _autoRestoreOnBoot = State(initialValue: model.settingsCache.autoRestoreOnBoot ?? cached?.autoRestoreOnBoot ?? false)
        _loadedFlags = State(initialValue: cached != nil || model.settingsCache.preventSleep != nil)
    }

    private var isVisible: Bool { mode == .host || expandedInSteward }

    private var shownReadiness: HostReadiness? {
        if demo { return Self.demoFixture }
        return readiness
    }

    var body: some View {
        SettingsCard(title: L.t("Always-On Mac", "常开设备与重启恢复")) {
            if !isVisible {
                stewardDisclosure
            } else {
                if mode == .steward {
                    stewardDisclosure
                    Rectangle().fill(Color.primary.opacity(0.05)).frame(height: 1).padding(.horizontal, 12)
                }
                CardRow(
                    title: L.t("Keep Mac awake", "防止 Mac 休眠"),
                    detail: L.t("Keeps this Mac awake while cc-moss runs.",
                                "运行时不让电脑自动休眠。")
                ) {
                    Toggle("", isOn: Binding(
                        get: { preventSleep },
                        set: { next in
                            guard loadedFlags, !demo, next != preventSleep else { return }
                            saveFlag(HostReadiness.preventSleepKey, next) { preventSleep = next }
                        }
                    ))
                    .toggleStyle(.switch)
                    .cursor(.pointingHand)
                    .labelsHidden()
                    .controlSize(.small)
                    .disabled((!loadedFlags && !demo) || savingFlags.contains(HostReadiness.preventSleepKey))
                }
                CardRow(
                    title: L.t("Auto-restore after restart", "重启后自动恢复会话"),
                    detail: L.t("Brings interrupted sessions back after you restart and sign in.",
                                "重启登录后自动找回中断的会话。")
                ) {
                    Toggle("", isOn: Binding(
                        get: { autoRestoreOnBoot },
                        set: { next in
                            guard loadedFlags, !demo, next != autoRestoreOnBoot else { return }
                            saveFlag(HostReadiness.autoRestoreOnBootKey, next) { autoRestoreOnBoot = next }
                        }
                    ))
                    .toggleStyle(.switch)
                    .cursor(.pointingHand)
                    .labelsHidden()
                    .controlSize(.small)
                    .disabled((!loadedFlags && !demo) || savingFlags.contains(HostReadiness.autoRestoreOnBootKey))
                }
                readinessSection
            }
        }
        if let flagProblem, isVisible {
            Text(flagProblem)
                .font(.system(size: 11))
                .foregroundStyle(Theme.amberText(scheme))
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 12)
        }
        Color.clear
            .frame(height: 0)
            .task(id: "\(model.cliPath ?? "")-\(mode.rawValue)-\(isVisible)") {
                guard !demo, isVisible else { return }
                await refresh()
            }
            .onDisappear {
                copyResetTask?.cancel()
            }
    }

    private var stewardDisclosure: some View {
        Button {
            withAnimation(.spring(response: 0.3, dampingFraction: 0.85)) {
                expandedInSteward.toggle()
            }
        } label: {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 3) {
                    Text(L.t("Always-on Mac options", "常开设备选项"))
                        .font(.system(size: 14))
                        .foregroundStyle(.primary)
                    Text(L.t("Keep awake, restart recovery, and readiness.",
                             "防休眠、重启恢复与本机就绪检查。"))
                        .font(.system(size: 12))
                        .foregroundStyle(Theme.caption)
                }
                Spacer(minLength: 12)
                Image(systemName: "chevron.right")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(.secondary)
                    .rotationEffect(.degrees(expandedInSteward ? 90 : 0))
            }
            .padding(12)
            .frame(minHeight: 46)
            .background(RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(hoverDisclosure ? Color.primary.opacity(0.035) : .clear))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusable(false)
        .handCursor()
        .delayedHover { inside in withAnimation(.easeOut(duration: 0.12)) { hoverDisclosure = inside } }
    }

    private var readinessSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Text(L.t("Readiness", "本机状态"))
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundStyle(.secondary)
                Spacer(minLength: 8)
                SoftButton(title: L.t("Refresh", "刷新"), icon: Icons.refresh) {
                    guard !demo else { return }
                    Task { await refresh() }
                }
                .disabled(checking || demo)
            }

            if checking, shownReadiness == nil {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text(L.t("Checking this Mac…", "正在检查本机状态…"))
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                }
                .padding(.vertical, 4)
            } else if let r = shownReadiness {
                let items = HostReadinessPresenter.visibleChecks(
                    from: r,
                    liveFullDiskAccess: demo ? nil : PermissionCenter.shared.fullDiskAccess
                )
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(items) { item in
                        checkRow(item)
                    }
                    if let recovery = r.lastBootRecovery {
                        bootRecoveryRow(recovery)
                    }
                }
            } else if let checkError {
                Text(checkError)
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.amberText(scheme))
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(12)
    }

    private func checkRow(_ item: HostCheckDisplay) -> some View {
        let dotColor: Color = switch item.status {
        case .ok: Theme.okText(scheme)
        case .warn: Theme.amber
        case .unknown: Color.secondary.opacity(0.45)
        }
        return HStack(alignment: .center, spacing: 8) {
            Circle()
                .fill(dotColor)
                .frame(width: 7, height: 7)
            Text(item.label)
                .font(.system(size: 12.5, weight: .medium))
                .foregroundStyle(.primary)
            Text(item.statusText)
                .font(.system(size: 12))
                .foregroundStyle(item.status == .warn ? AnyShapeStyle(Theme.amberText(scheme)) : AnyShapeStyle(.secondary))
                .lineLimit(1)
            Spacer(minLength: 8)
            if let action = item.action {
                checkActionButton(action)
            }
        }
        .frame(minHeight: 24)
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder
    private func checkActionButton(_ action: HostCheckDisplay.Action) -> some View {
        switch action {
        case .openFullDiskAccess:
            SoftButton(title: L.t("Allow", "去允许"), icon: "lock.open", prominent: true) {
                if !demo {
                    PermissionWindowArranger.openSettingsBesideCurrentWindow(url: Opener.fullDiskAccessSettings)
                }
            }
            .tip(L.t("Privacy & Security › Full Disk Access", "隐私与安全性 › 完全磁盘访问权限"))

        case .openFilesAndFolders:
            SoftButton(title: L.t("Allow", "去允许"), icon: "lock.open", prominent: true) {
                if !demo { NSWorkspace.shared.open(Opener.filesAndFoldersSettings) }
            }
            .tip(L.t("Privacy & Security › Files & Folders", "隐私与安全性 › 文件和文件夹"))

        case .startDaemon:
            if startingDaemon {
                ProgressView().controlSize(.small)
            } else {
                SoftButton(title: L.t("Start", "启动"), icon: "play.fill", prominent: true) {
                    startDaemon()
                }
                .disabled(model.client == nil || demo)
            }

        case .copyPowerCommand(let cmd):
            SoftButton(
                title: copiedPower ? L.t("Copied", "已复制") : L.t("Copy Power Command", "复制电源命令"),
                icon: copiedPower ? Icons.copied : Icons.copy
            ) {
                copyPowerCommand(cmd)
            }
            .tip(cmd)
        }
    }

    private func bootRecoveryRow(_ recovery: HostReadiness.BootRecovery) -> some View {
        HStack(spacing: 6) {
            Image(systemName: "clock.arrow.circlepath")
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(.secondary)
            Text(bootRecoveryLine(recovery))
                .font(.system(size: 11.5))
                .foregroundStyle(recovery.failed > 0 ? AnyShapeStyle(Theme.amberText(scheme)) : AnyShapeStyle(.secondary))
        }
        .padding(.top, 4)
        .accessibilityElement(children: .combine)
    }

    private func bootRecoveryLine(_ recovery: HostReadiness.BootRecovery) -> String {
        let base = L.t(
            "Last restart recovery: \(recovery.restored)/\(recovery.attempted) restored",
            "上次重启恢复：已找回 \(recovery.restored)/\(recovery.attempted)"
        )
        let failedPart = recovery.failed > 0
            ? L.t(" (\(recovery.failed) couldn't restore)", "（\(recovery.failed) 个未找回）")
            : ""
        if let at = recovery.at {
            let formatted = DateFormatter.localizedString(from: at, dateStyle: .short, timeStyle: .short)
            return "\(base)\(failedPart) · \(formatted)"
        }
        return base + failedPart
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

    private func startDaemon() {
        guard !demo, let client = model.client, !startingDaemon else { return }
        startingDaemon = true
        Task {
            do {
                try await client.startDaemon()
                flagProblem = nil
            } catch {
                flagProblem = L.t("Didn't start: \(AppModel.describe(error))", "没能启动：\(AppModel.describe(error))")
            }
            startingDaemon = false
            await refresh()
        }
    }

    private func refresh() async {
        guard !demo, !checking, let client = model.client else { return }
        checking = true
        defer { checking = false }

        do {
            let fresh = try await client.hostCheck()
            guard !Task.isCancelled else { return }
            withTransaction(Transaction(animation: nil)) {
                readiness = fresh
                model.settingsCache.hostReadiness = fresh
                checkError = nil
                if !savingFlags.contains(HostReadiness.preventSleepKey) {
                    preventSleep = fresh.preventSleep
                    model.settingsCache.preventSleep = fresh.preventSleep
                }
                if !savingFlags.contains(HostReadiness.autoRestoreOnBootKey) {
                    autoRestoreOnBoot = fresh.autoRestoreOnBoot
                    model.settingsCache.autoRestoreOnBoot = fresh.autoRestoreOnBoot
                }
                loadedFlags = true
            }
            if let resolved = await FullDiskAccess.probeEffective(readiness: fresh), !Task.isCancelled {
                PermissionCenter.shared.syncFullDiskAccess(resolved.grant)
            }
        } catch is CancellationError {
            return
        } catch {
            guard !Task.isCancelled else { return }
            // Fall back to reading config keys directly if `host check` isn't in an older CLI.
            if savingFlags.isEmpty {
                let sleepRaw = try? await client.config(HostReadiness.preventSleepKey)
                let restoreRaw = try? await client.config(HostReadiness.autoRestoreOnBootKey)
                guard !Task.isCancelled else { return }
                preventSleep = HostReadiness.boolValue(sleepRaw, default: false)
                autoRestoreOnBoot = HostReadiness.boolValue(restoreRaw, default: false)
                loadedFlags = sleepRaw != nil || restoreRaw != nil
            }
            checkError = L.t(
                "Update cc-moss to see readiness checks here.",
                "升级 cc-moss 后就能在这里查看本机状态。"
            )
        }
    }

    private func saveFlag(_ key: String, _ value: Bool, onSaved: @escaping () -> Void) {
        guard loadedFlags, !demo, let client = model.client else { return }
        savingFlags.insert(key)
        flagProblem = nil
        Task {
            do {
                try await client.setConfig(key, value ? "true" : "false")
                onSaved()
                if key == HostReadiness.preventSleepKey { model.settingsCache.preventSleep = value }
                if key == HostReadiness.autoRestoreOnBootKey { model.settingsCache.autoRestoreOnBoot = value }
                flagProblem = nil
            } catch {
                flagProblem = L.t("Couldn't save: \(AppModel.describe(error))", "没能保存：\(AppModel.describe(error))")
            }
            savingFlags.remove(key)
            await refresh()
        }
    }

    private static var demoFixture: HostReadiness {
        HostReadiness(
            schema: 1,
            mode: .host,
            preventSleep: true,
            caffeinateActive: true,
            autoRestoreOnBoot: false,
            autoRestoreLimit: 8,
            tuneCommand: "sudo pmset -a sleep 0 autorestart 1 womp 1",
            lastBootRecovery: nil,
            checks: [
                .init(id: "power", status: .ok, summary: "AC Power tuned"),
                .init(id: "keep_awake", status: .ok, summary: "caffeinate running"),
                .init(id: "daemon_launchd", status: .ok, summary: "LaunchAgent running"),
                .init(id: "filevault_autologin", status: .warn, summary: "FileVault is On"),
                .init(id: "full_disk_access", status: .ok, summary: "Allowed"),
                .init(id: "documents_access", status: .ok, summary: "Allowed"),
                .init(id: "agents", status: .ok, summary: "claude, agy", detail: "claude=/usr/local/bin/claude, agy=/usr/local/bin/agy, tmux=/opt/homebrew/bin/tmux"),
            ]
        )
    }
}

/// Settings › Moss › Conversations (F44): whether Moss may search what was
/// said in your sessions. Off by default: what it finds goes to the model.
/// Off and greyed when cc-moss doesn't know the setting (an older one).
private struct MossSearchCard: View {
    let model: AppModel
    var demo = false
    @State private var on: Bool
    @State private var known: Bool
    /// Writes the switch to the config, last value wins (nil until loaded).
    @State private var writer: SwitchWriter?
    /// A reload skipped while a write was under way, to run once it's done.
    @State private var reloadAfterWrite = false
    @State private var problem: String?

    init(model: AppModel, demo: Bool = false) {
        self.model = model
        self.demo = demo
        _on = State(initialValue: model.settingsCache.mossSearchOn ?? false)
        _known = State(initialValue: model.settingsCache.mossSearchOn != nil)
    }

    var body: some View {
        SettingsCard(title: L.t("Conversations", "对话内容")) {
            CardRow(title: L.t("Let Moss search conversations", "允许 Moss 搜索对话内容"),
                    detail: L.t("So it can find a session by what you said in it.",
                                "让它能按你说过的话帮你找会话。"),
                    divider: false) {
                Toggle("", isOn: $on)
                    .toggleStyle(.switch)
                    .cursor(.pointingHand)
                    .labelsHidden()
                    .controlSize(.small)
                    .disabled(!known && !demo)
                    .onChange(of: on) { _, value in save(value) }
            }
        }
        Text(problem ?? L.t("What it finds, a few words from each match, goes to the model with your question. Searching from the panel stays on this Mac and needs no switch.",
                            "它找到的内容（每个结果的一小段原话）会随你的问题发给模型。在面板里自己搜索只在本机进行，不需要打开这个开关。"))
            .font(.system(size: 11))
            .foregroundStyle(.tertiary)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 12)
            .task(id: model.cliPath) { await load() }
    }

    private func load() async {
        guard !demo, let client = model.client else { return }
        // A write under way reads the setting back when it's done; the
        // reload (a new cc-moss, say) follows then.
        if writer?.isWriting == true {
            reloadAfterWrite = true
            return
        }
        let read = try? await client.config(MossSearch.key)
        if writer?.isWriting == true {
            reloadAfterWrite = true
            return
        }
        guard let value = read else {
            // This cc-moss doesn't know the setting (an older one): off, greyed.
            known = false
            writer = nil
            on = false
            return
        }
        let holds = MossSearch.isOn(value)
        // Made afresh each time: the cc-moss in use may have changed.
        writer = SwitchWriter(
            holds: holds,
            write: { try await client.setConfig(MossSearch.key, $0 ? "true" : "false") },
            read: { MossSearch.isOn(try await client.config(MossSearch.key)) },
            describe: { AppModel.describe($0) })
        withTransaction(Transaction(animation: nil)) {
            on = holds
            known = true
            model.settingsCache.mossSearchOn = holds
            problem = nil
        }
    }

    private func save(_ value: Bool) {
        guard known, !demo, let writer else { return }
        Task {
            switch await writer.set(value) {
            case .unchanged, .superseded:
                return
            case .done(let holds, let failed):
                if let holds {
                    on = holds
                    model.settingsCache.mossSearchOn = holds
                }
                problem = failed.map { L.t("Didn't save: \($0)", "没能保存：\($0)") }
                if reloadAfterWrite, !writer.isWriting {
                    reloadAfterWrite = false
                    await load()
                }
            }
        }
    }
}

/// Settings › Moss › Checkup (T2.4): the daily checkup and its brief, kept
/// in cc-moss's config. Both on by default; the brief needs the checkup.
private struct MossCheckupCard: View {
    let model: AppModel
    /// Screenshots: both on, nothing asked of cc-moss.
    var demo = false
    @State private var checkup: Bool
    @State private var brief: Bool
    @State private var loaded: Bool
    @State private var problem: String?

    init(model: AppModel, demo: Bool = false) {
        self.model = model
        self.demo = demo
        _checkup = State(initialValue: model.settingsCache.mossCheckupOn ?? true)
        _brief = State(initialValue: model.settingsCache.mossBriefOn ?? true)
        _loaded = State(initialValue: model.settingsCache.mossCheckupOn != nil)
    }

    var body: some View {
        SettingsCard(title: L.t("Checkup", "体检")) {
            CardRow(title: L.t("Daily checkup", "每天体检")) {
                toggle($checkup, key: MossDaily.checkupKey)
            }
            CardRow(title: L.t("Daily brief", "每天发体检简报"), divider: false) {
                toggle($brief, key: MossDaily.briefKey)
                    .disabled(!checkup)
            }
        }
        Text(problem ?? L.t("Moss checks up once a day when you first open the panel. With the brief off, it speaks up only when you need to decide.",
                            "每天第一次打开面板时，Moss 自动体检一次；简报关掉后它只在需要你拿主意时开口。"))
            .font(.system(size: 11))
            .foregroundStyle(.tertiary)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 12)
            .task(id: model.cliPath) { await load() }
    }

    private func toggle(_ value: Binding<Bool>, key: String) -> some View {
        Toggle("", isOn: value)
            .toggleStyle(.switch)
            .cursor(.pointingHand)
            .labelsHidden()
            .controlSize(.small)
            .onChange(of: value.wrappedValue) { _, on in save(key, on) }
    }

    private func load() async {
        guard !demo, let client = model.client else { return }
        let c = MossDaily.isOn(try? await client.config(MossDaily.checkupKey))
        let b = MossDaily.isOn(try? await client.config(MossDaily.briefKey))
        withTransaction(Transaction(animation: nil)) {
            checkup = c
            brief = b
            model.settingsCache.mossCheckupOn = c
            model.settingsCache.mossBriefOn = b
            loaded = true
        }
    }

    private func save(_ key: String, _ on: Bool) {
        guard loaded, !demo, let client = model.client else { return }
        Task {
            do {
                try await client.setConfig(key, MossDaily.value(on))
                if key == MossDaily.checkupKey { model.settingsCache.mossCheckupOn = on }
                if key == MossDaily.briefKey { model.settingsCache.mossBriefOn = on }
                problem = nil
            } catch {
                problem = L.t("Didn't save: \(AppModel.describe(error))", "没能保存：\(AppModel.describe(error))")
            }
        }
    }
}
