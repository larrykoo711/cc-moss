import AppKit
import MossKit
import SwiftUI

/// Canned state for off-screen renders (`Render.swift`) of Settings › Slack.
struct SlackSettingsDemo {
    var status: SlackCheck
    var config: SlackConfigSnapshot
    var mossMode: MossMode = .steward
    var directory: SlackDirectory? = nil
}

/// Settings › Slack: Connection & OAuth, Identity & Access (`Owner`, DM, allowlists),
/// Presence & Forwarding, and the fail-closed Remote Host Control kill switch.
struct SlackSettingsView: View {
    let model: AppModel
    var demo: SlackSettingsDemo?

    @State private var check: SlackCheck
    @State private var config: SlackConfigSnapshot
    @State private var mossMode: MossMode
    @State private var directory: SlackDirectory?
    @State private var refreshingDirectory = false
    @State private var loaded: Bool

    init(model: AppModel, demo: SlackSettingsDemo? = nil) {
        self.model = model
        self.demo = demo
        let cachedCheck = demo?.status
            ?? model.settingsCache.slackCheck
            ?? model.settingsCache.slackStatus.map { .known($0) }
            ?? .checking
        _check = State(initialValue: cachedCheck)
        _config = State(initialValue: demo?.config ?? model.settingsCache.slackConfig ?? SlackConfigSnapshot())
        _mossMode = State(initialValue: demo?.mossMode ?? model.settingsCache.mossMode ?? model.mossDesk.status?.mode ?? .steward)
        _directory = State(initialValue: demo?.directory ?? model.settingsCache.slackDirectory)
        _loaded = State(initialValue: demo != nil || model.settingsCache.slackConfig != nil)
    }

    @State private var confirmingDisconnect = false
    @State private var confirmingRemoteHost = false

    @State private var testing = false
    @State private var disconnecting = false
    @State private var copiedManifest = false
    @State private var copyManifestTask: Task<Void, Never>?
    @State private var connectionMessage: (text: String, ok: Bool)?
    @State private var savingKeys: Set<String> = []
    @State private var saveError: String?

    @State private var showOwnerPicker = false
    @State private var showAllowedMembersPicker = false
    @State private var showAlertTargetPicker = false
    @State private var showHomeChannelPicker = false
    @State private var showQuietHoursPicker = false

    @State private var appActive = NSApp.isActive
    @State private var lastStatusRefresh = Date.distantPast

    @Environment(\.colorScheme) private var scheme

    private static let slackAppsURL = URL(string: "https://api.slack.com/apps?new_app=1")!
    private static let connectionTileColors = [
        Color(red: 0.24, green: 0.60, blue: 1.0),
        Color(red: 0.08, green: 0.45, blue: 0.92),
    ]
    private static let awayTileColors = [
        Color(red: 0.44, green: 0.42, blue: 0.96),
        Color(red: 0.31, green: 0.29, blue: 0.82),
    ]

    private var shownCheck: SlackCheck { demo?.status ?? check }
    private var shownConfig: SlackConfigSnapshot { demo?.config ?? config }
    private var shownMossMode: MossMode { demo?.mossMode ?? mossMode }
    private var shownDirectory: SlackDirectory? { demo?.directory ?? directory }
    private var isSlackConnected: Bool { shownCheck.status?.connected == true }
    private var isCheckingConnection: Bool {
        if case .checking = shownCheck { return true }
        return false
    }

    private var effectiveOwnerId: String? {
        let configured = shownConfig.ownerUserId.trimmingCharacters(in: .whitespacesAndNewlines)
        if !configured.isEmpty { return configured }
        return shownCheck.status?.ownerUserId ?? shownDirectory?.ownerUserId
    }

    private var resolvedBotDisplayName: String? {
        shownCheck.status?.botDisplayName ?? shownDirectory?.botDisplayName
    }

    private var resolvedBotName: String? {
        shownCheck.status?.botName ?? shownDirectory?.botName
    }

    private var resolvedBotAvatarPath: String? {
        shownCheck.status?.botAvatarPath ?? shownDirectory?.botAvatarPath
    }

    private struct ResolvedOwner {
        let userId: String?
        let displayName: String?
        let username: String?
        let avatarPath: String?

        var chipName: String {
            if let displayName, !displayName.isEmpty { return displayName }
            if let username, !username.isEmpty {
                let handle = username.hasPrefix("@") ? String(username.dropFirst()) : username
                return "@\(handle)"
            }
            return userId ?? L.t("Not set", "未设置")
        }
    }

    private var resolvedOwner: ResolvedOwner {
        guard let uid = effectiveOwnerId, !uid.isEmpty else {
            return ResolvedOwner(userId: nil, displayName: nil, username: nil, avatarPath: nil)
        }
        let dirMember = shownDirectory?.member(for: uid)
        let status = shownCheck.status
        let matchesStatus = status?.ownerUserId == uid
        let displayName = dirMember?.displayName ?? (matchesStatus ? status?.ownerDisplayName : nil)
        let username = dirMember?.username ?? (matchesStatus ? status?.ownerUsername : nil)
        let avatarPath = dirMember?.avatarPath ?? (matchesStatus ? status?.ownerAvatarPath : nil)
        return ResolvedOwner(userId: uid, displayName: displayName, username: username, avatarPath: avatarPath)
    }

    private var ownerDisplayText: String {
        SlackOwnerDisplay.formatted(
            userId: resolvedOwner.userId,
            username: resolvedOwner.username,
            displayName: resolvedOwner.displayName
        )
    }

    private var hasBoundOwner: Bool {
        guard let id = effectiveOwnerId else { return false }
        return !id.isEmpty
    }

    private var hostGate: (allowed: Bool, reason: String?) {
        SlackPolicyGuard.canEnableHostCommands(ownerUserId: effectiveOwnerId, mossMode: shownMossMode)
    }

    var body: some View {
        if let saveError {
            saveErrorBanner(saveError)
        }
        connectionCard
        if shownCheck.status?.keychainLocked == true {
            SlackKeychainLockedBanner(demo: demo != nil) {
                Task { await refreshStatus() }
            }
        }
        if !isSlackConnected && !isCheckingConnection {
            connectGuidanceStrip
        }
        VStack(alignment: .leading, spacing: 16) {
            identityCard
            presenceCard
            remoteHostCard
        }
        .disabled(!isSlackConnected)
        .opacity(isSlackConnected || isCheckingConnection ? 1 : 0.45)
        .allowsHitTesting(isSlackConnected)
        footerNote(L.t(
            "Off by default. Only your Owner can act, and destructive steps still ask.",
            "默认关闭。仅 Owner 可操作，不可逆动作仍会先问你。"
        ))
        .onAppear {
            if let demo {
                config = demo.config
                mossMode = demo.mossMode
                directory = demo.directory
                loaded = true
            }
        }
        .onChange(of: isSlackConnected) { _, connected in
            if !connected {
                closeAllPopovers()
            }
        }
        .task(id: model.cliPath) {
            guard demo == nil else { return }
            await reloadAll()
            while !Task.isCancelled {
                do {
                    try await Task.sleep(for: .seconds(10))
                } catch {
                    break
                }
                guard !Task.isCancelled else { break }
                if appActive {
                    await refreshStatus()
                }
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            appActive = true
            guard demo == nil, Date().timeIntervalSince(lastStatusRefresh) >= 3 else { return }
            Task { await refreshStatus() }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didResignActiveNotification)) { _ in
            appActive = false
        }
        .onDisappear {
            copyManifestTask?.cancel()
        }
        .alert(L.t("Disconnect Slack?", "断开 Slack 连接？"), isPresented: $confirmingDisconnect) {
            Button(L.t("Disconnect", "断开连接"), role: .destructive) {
                disconnectSlack()
            }
            Button(L.t("Cancel", "取消"), role: .cancel) {}
        } message: {
            Text(L.t(
                "Removes saved Slack credentials from Keychain and disconnects this Mac. Your Owner and allowlists stay saved.",
                "会从钥匙串移除 Slack 凭据并断开连接，Owner 与允许名单会保留。"
            ))
        }
        .alert(L.t("Allow remote Host control?", "开启远程主人模式？"), isPresented: $confirmingRemoteHost) {
            Button(L.t("Turn On", "开启")) {
                saveBool(SlackConfigSnapshot.allowHostCommandsKey, true) { config.allowHostCommands = true }
            }
            Button(L.t("Keep Off", "保持关闭"), role: .cancel) {}
        } message: {
            Text(L.t(
                "Lets your Owner (\(ownerDisplayText)) control this Mac from Slack. Every action is logged, and destructive steps still ask first.",
                "允许 Owner（\(ownerDisplayText)）从 Slack 远程操作这台 Mac。所有操作都会留痕，不可逆动作仍会先问你。"
            ))
        }
    }

    // MARK: 1. Connection

    private var connectionCard: some View {
        VStack(alignment: .leading, spacing: 6) {
            SettingsCard(title: L.t("Connection", "连接")) {
                connectionStatusRow
                if let status = shownCheck.status, status.connected {
                    filesPermissionsRow(status)
                    approvalsStatusRow(status)
                }
                iconCardRow(
                    symbol: "doc.badge.gearshape.fill",
                    colors: Self.connectionTileColors,
                    title: L.t("Setup template", "应用配置模板"),
                    detail: L.t(
                        "Paste this when creating a new Slack App.",
                        "在 Slack 后台新建应用时直接粘贴。"
                    ),
                    divider: showConnectionActionsRow
                ) {
                    HStack(spacing: 6) {
                        SoftButton(
                            title: copiedManifest ? L.t("Copied", "已复制") : L.t("Copy Manifest", "复制模板"),
                            icon: copiedManifest ? Icons.copied : Icons.copy
                        ) {
                            copyManifest()
                        }
                        SoftButton(
                            title: L.t("Slack Apps", "打开后台"),
                            icon: Icons.open
                        ) {
                            openSlackApps()
                        }
                        .tip(L.t("Open api.slack.com/apps", "打开 Slack App 后台"))
                    }
                }
                if showConnectionActionsRow {
                    connectionActionsRow
                }
            }
            footerNote(L.t(
                "Credentials stay in macOS Keychain. Use one Slack App per Mac.",
                "凭据只存在系统钥匙串里。每台 Mac 建议单独配一个应用。"
            ))
        }
    }

    private var showConnectionActionsRow: Bool {
        shownCheck.status?.connected == true
    }

    private var connectionStatusRow: some View {
        VStack(spacing: 0) {
            HStack(alignment: .center, spacing: 12) {
                Group {
                    if let status = shownCheck.status, status.connected {
                        SlackAvatarImage(
                            path: resolvedBotAvatarPath,
                            name: resolvedBotDisplayName ?? resolvedBotName ?? "Slack",
                            size: 32,
                            showSlackBadge: true
                        )
                    } else {
                        BrandTile(.slack, size: 28)
                            .frame(width: 32, height: 32)
                    }
                }
                VStack(alignment: .leading, spacing: 3) {
                    connectionTitleView
                    Text(connectionDetail)
                        .font(.system(size: 12))
                        .foregroundStyle(connectionDetailColor)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 12)
                connectionStatusControl
            }
            .padding(12)
            .frame(minHeight: 54)
            Rectangle().fill(Color.primary.opacity(0.05)).frame(height: 1).padding(.horizontal, 12)
        }
    }

    @ViewBuilder
    private var connectionTitleView: some View {
        if let status = shownCheck.status, status.connected, let botDisplay = resolvedBotDisplayName {
            HStack(spacing: 6) {
                Text(botDisplay)
                    .font(.system(size: 14, weight: .semibold))
                    .lineLimit(1)
                if let ws = status.workspaceName ?? shownDirectory?.workspaceName {
                    Text(ws)
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 1.5)
                        .background(
                            Capsule()
                                .fill(Color.primary.opacity(scheme == .dark ? 0.08 : 0.055))
                        )
                }
            }
        } else {
            Text(connectionTitle)
                .font(.system(size: 14, weight: .medium))
        }
    }

    private var connectionTitle: String {
        switch shownCheck {
        case .checking:
            L.t("Slack · Checking…", "Slack · 正在查看…")
        case .failed:
            L.t("Slack · Unavailable", "Slack · 暂不可用")
        case .known(let status):
            if status.keychainLocked {
                L.t("Slack · Keychain locked", "Slack · 钥匙串已锁定")
            } else if status.connected {
                (status.workspaceName ?? shownDirectory?.workspaceName).map { "Slack · \($0)" }
                    ?? L.t("Slack · Connected", "Slack · 已连接")
            } else {
                L.t("Slack · Not connected", "Slack · 未连接")
            }
        }
    }

    private var connectionDetail: String {
        if let msg = connectionMessage { return msg.text }
        switch shownCheck {
        case .checking:
            return L.t("Checking Slack connection…", "正在检查连接状态…")
        case .failed(let why):
            return why
        case .known(let status):
            if status.keychainLocked {
                return L.t(
                    "Unlock your login Keychain to reconnect.",
                    "解锁登录钥匙串后就会恢复，凭据还在。"
                )
            }
            if status.connected {
                let botHandle = resolvedBotName.map { "@\($0)" } ?? status.botUserId
                let workspace = status.workspaceName ?? shownDirectory?.workspaceName
                switch (botHandle, workspace) {
                case let (bot?, ws?):
                    return "\(bot) · \(ws)"
                case let (bot?, nil):
                    return bot
                case let (nil, ws?):
                    return ws
                case (nil, nil):
                    return L.t("Socket Mode active", "Socket Mode 运行中")
                }
            }
            if let err = status.lastError {
                return err
            }
            return L.t(
                "Connect Slack to check on sessions while away.",
                "连上 Slack，离开电脑也能照看会话。"
            )
        }
    }

    private var connectionDetailColor: Color {
        if let msg = connectionMessage {
            return msg.ok ? Theme.okText(scheme) : Theme.amberText(scheme)
        }
        if shownCheck.status?.keychainLocked == true { return Theme.amberText(scheme) }
        return Theme.caption
    }

    @ViewBuilder private var connectionStatusControl: some View {
        switch shownCheck {
        case .checking:
            ProgressView().controlSize(.small)
        case .failed:
            SoftButton(title: L.t("Retry", "重试"), icon: Icons.refresh) {
                if demo == nil { Task { await refreshStatus() } }
            }
        case .known(let status):
            if status.keychainLocked {
                statusPill(
                    text: L.t("Keychain locked", "钥匙串已锁定"),
                    color: Theme.amberText(scheme),
                    symbol: "lock.fill"
                )
            } else if status.connected {
                statusPill(
                    text: L.t("Connected", "已连接"),
                    color: Theme.okText(scheme),
                    dotColor: Theme.okText(scheme)
                )
            } else {
                SoftButton(title: L.t("Connect…", "连接…"), icon: "link", prominent: true) {
                    openSetupWizard()
                }
                .disabled(model.client == nil && demo == nil)
            }
        }
    }

    private func filesPermissionsRow(_ status: SlackStatus) -> some View {
        iconCardRow(
            symbol: "doc.richtext.fill",
            colors: Self.connectionTileColors,
            title: L.t("Files and documents", "文件与文档权限"),
            detail: L.t(
                "Used for reports, previews, and attachments.",
                "发长报告、预览图和读附件时需要。"
            )
        ) {
            if status.fileScopesReady {
                statusPill(
                    text: L.t("Ready", "已就绪"),
                    color: Theme.okText(scheme),
                    dotColor: Theme.okText(scheme)
                )
                .tip(L.t(
                    "Slack can send long reports, previews, and read attachments.",
                    "Slack 已可发送长报告、预览图并读取附件。"
                ))
            } else {
                statusPill(
                    text: L.t("Reinstall app", "需重装应用"),
                    color: Theme.amberText(scheme),
                    symbol: "arrow.clockwise.circle"
                )
                .tip(L.t(
                    "Copy the latest template below, update the Slack App, then reinstall it once in Slack.",
                    "复制下方最新模板更新应用，再在 Slack 后台一键重装即可生效。"
                ))
            }
        }
    }

    private func approvalsStatusRow(_ status: SlackStatus) -> some View {
        let total = status.pendingApprovalCount
        return iconCardRow(
            symbol: "sparkles",
            colors: Self.connectionTileColors,
            title: L.t("Skill and safety checks", "技能与安全确认"),
            detail: L.t(
                "New habits and risky actions wait for your yes.",
                "新习惯和敏感操作会发到 Slack 确认。"
            )
        ) {
            if total == 0 {
                statusPill(
                    text: L.t("None waiting", "暂无待批"),
                    color: .secondary
                )
                .tip(L.t(
                    "New habits and risky actions appear in Slack for your approval.",
                    "有新习惯或敏感操作时，会先发到 Slack 给你确认。"
                ))
            } else {
                statusPill(
                    text: L.t("\(total) waiting for you", "\(total) 条待你确认"),
                    color: Theme.amberText(scheme),
                    dotColor: Theme.amberText(scheme)
                )
                .tip(approvalsTooltip(skills: status.pendingSkillProposals, safety: status.pendingStepUpCount))
            }
        }
    }

    private func approvalsTooltip(skills: Int, safety: Int) -> String {
        let habitLabel = skills == 1 ? "1 new habit" : "\(skills) new habits"
        let actionLabel = safety == 1 ? "1 risky action" : "\(safety) risky actions"
        if skills > 0 && safety > 0 {
            return L.t(
                "\(habitLabel) and \(actionLabel) waiting in Slack.",
                "Slack 里有 \(skills) 条新习惯、\(safety) 条敏感操作在等你确认。"
            )
        }
        if skills > 0 {
            return L.t(
                "\(habitLabel) waiting for your approval in Slack.",
                "Slack 里有 \(skills) 条新习惯在等你确认。"
            )
        }
        return L.t(
            "\(actionLabel) waiting for your approval in Slack.",
            "Slack 里有 \(safety) 条敏感操作在等你确认。"
        )
    }

    @ViewBuilder private var connectionActionsRow: some View {
        iconCardRow(
            symbol: "slider.horizontal.3",
            colors: Self.connectionTileColors,
            title: L.t("Actions", "连接管理"),
            detail: L.t(
                "Check the connection or disconnect this Mac.",
                "测试当前连接，或断开这台 Mac。"
            ),
            divider: false
        ) {
            if testing || disconnecting {
                ProgressView().controlSize(.small)
            } else {
                HStack(spacing: 6) {
                    SoftButton(title: L.t("Test", "测试连接"), icon: "checkmark.seal") {
                        if demo == nil { runTest() }
                    }
                    SoftButton(title: L.t("Disconnect", "断开"), icon: "xmark.circle") {
                        if demo == nil { confirmingDisconnect = true }
                    }
                }
            }
        }
    }

    private var connectGuidanceStrip: some View {
        HStack(alignment: .center, spacing: 10) {
            Image(systemName: "lock.fill")
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
            Text(L.t(
                "Connect Slack first to unlock member access, away alerts, and remote Host control.",
                "连上 Slack 后，下方成员权限、离开提醒与远程主人模式才会解锁。"
            ))
            .font(.system(size: 12))
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 10)
            SoftButton(title: L.t("Start Setup", "开始连接"), icon: "link", prominent: true) {
                openSetupWizard()
            }
            .disabled((model.client == nil && demo == nil) || shownCheck == .checking)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .background(
            RoundedRectangle(cornerRadius: 11, style: .continuous)
                .fill(Color.primary.opacity(scheme == .dark ? 0.05 : 0.03))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 11, style: .continuous)
                .strokeBorder(Theme.hairline(scheme), lineWidth: 0.75)
        )
        .accessibilityElement(children: .contain)
    }

    private func openSetupWizard() {
        guard demo == nil else { return }
        SlackSetupWindow.show(model: model, initialOwnerId: shownConfig.ownerUserId) {
            Task { await reloadAll() }
        }
    }

    // MARK: 2. Access

    private var identityCard: some View {
        SettingsCard(title: L.t("Access", "成员与权限")) {
            // Label MUST be strictly "Owner" per user spec.
            CardRow(
                title: "Owner",
                detail: L.t(
                    "Primary member who can message and approve.",
                    "唯一主控成员，可私信对话与远程审批。"
                )
            ) {
                HStack(spacing: 8) {
                    if hasBoundOwner {
                        SlackMemberChip(
                            name: resolvedOwner.chipName,
                            username: resolvedOwner.username,
                            userId: resolvedOwner.userId,
                            avatarPath: resolvedOwner.avatarPath,
                            avatarSize: 18
                        )
                    } else {
                        mutedPill(L.t("Not set", "未设置"))
                    }
                    SoftButton(
                        title: L.t("Choose…", "选择…"),
                        icon: "chevron.up.chevron.down"
                    ) {
                        showOwnerPicker = true
                    }
                    .disabled(demo != nil)
                    .popover(isPresented: $showOwnerPicker, arrowEdge: .bottom) {
                        SlackMemberPickerPopover(
                            title: L.t("Choose Owner", "选择 Owner"),
                            members: shownDirectory?.members ?? [],
                            mode: .single(selectedId: effectiveOwnerId) { next in
                                commitOwner(next ?? "")
                            },
                            isRefreshing: refreshingDirectory,
                            onRefresh: { Task { await refreshDirectory() } },
                            onDismiss: { showOwnerPicker = false }
                        )
                    }
                }
            }

            CardRow(
                title: L.t("Direct messages", "允许私信"),
                detail: L.t(
                    "Chat with Moss in a 1:1 Slack message.",
                    "在 Slack 私信里直接和 Moss 对话。"
                )
            ) {
                Toggle("", isOn: Binding(
                    get: { shownConfig.allowDm },
                    set: { next in
                        guard demo == nil, next != config.allowDm else { return }
                        saveBool(SlackConfigSnapshot.allowDmKey, next) { config.allowDm = next }
                    }
                ))
                .toggleStyle(.switch)
                .cursor(.pointingHand)
                .labelsHidden()
                .controlSize(.small)
                .disabled((!loaded && demo == nil) || savingKeys.contains(SlackConfigSnapshot.allowDmKey))
            }

            CardRow(
                title: L.t("Allowed DM members", "允许私信的成员"),
                detail: L.t(
                    "Only Owner can DM when left empty.",
                    "留空时仅 Owner 可私信。"
                ),
                divider: false
            ) {
                HStack(spacing: 8) {
                    allowedMembersSummary
                    SoftButton(
                        title: L.t("Choose…", "选择…"),
                        icon: "chevron.up.chevron.down"
                    ) {
                        showAllowedMembersPicker = true
                    }
                    .disabled(demo != nil)
                    .popover(isPresented: $showAllowedMembersPicker, arrowEdge: .bottom) {
                        SlackMemberPickerPopover(
                            title: L.t("Allowed DM members", "允许私信的成员"),
                            members: shownDirectory?.members ?? [],
                            mode: .multiple(selectedIds: shownConfig.allowedUserIds) { next in
                                commitAllowedUsers(next)
                            },
                            isRefreshing: refreshingDirectory,
                            onRefresh: { Task { await refreshDirectory() } },
                            onDismiss: { showAllowedMembersPicker = false }
                        )
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var allowedMembersSummary: some View {
        let ids = shownConfig.allowedUserIds
        if ids.isEmpty {
            ownerOnlyPill
        } else if ids.count == 1 {
            let item = resolveMember(id: ids[0])
            SlackMemberChip(
                name: item.name,
                username: item.username,
                userId: item.id,
                avatarPath: item.avatarPath,
                avatarSize: 18
            )
        } else {
            SlackAvatarStack(items: ids.map(resolveMember(id:)))
        }
    }

    private var ownerOnlyPill: some View {
        HStack(spacing: 6) {
            if hasBoundOwner {
                SlackAvatarImage(
                    path: resolvedOwner.avatarPath,
                    name: resolvedOwner.chipName,
                    size: 16
                )
            }
            Text(L.t("Owner only", "仅 Owner"))
                .font(.system(size: 11.5, weight: .medium))
                .foregroundStyle(.secondary)
                .lineLimit(1)
        }
        .padding(.leading, hasBoundOwner ? 5 : 9)
        .padding(.trailing, 9)
        .padding(.vertical, 4)
        .background(
            Capsule()
                .fill(scheme == .dark ? Color.white.opacity(0.055) : Color.black.opacity(0.04))
        )
        .overlay(
            Capsule()
                .strokeBorder(Color.primary.opacity(scheme == .dark ? 0.08 : 0.06), lineWidth: 0.5)
        )
        .fixedSize()
        .tip(hasBoundOwner ? L.t("Owner only (\(ownerDisplayText))", "仅响应 Owner（\(ownerDisplayText)）") : L.t("Owner only", "仅响应 Owner"))
    }

    // MARK: 3. Alerts & Away

    private var presenceCard: some View {
        SettingsCard(title: L.t("Alerts & Away", "离开与提醒")) {
            iconCardRow(
                symbol: "figure.walk",
                colors: Self.awayTileColors,
                title: L.t("Forward when away", "离开时转到 Slack"),
                detail: L.t(
                    "Send alerts to Slack after you step away.",
                    "锁屏或离开后，提醒自动转到 Slack。"
                )
            ) {
                Toggle("", isOn: Binding(
                    get: { shownConfig.presenceRoute },
                    set: { next in
                        guard demo == nil, next != config.presenceRoute else { return }
                        saveBool(SlackConfigSnapshot.presenceRouteKey, next) {
                            config.presenceRoute = next
                            SlackPresenceMonitor.shared.update(
                                enabled: config.enabled && next,
                                awayAfterMinutes: config.awayAfterMinutes
                            )
                        }
                    }
                ))
                .toggleStyle(.switch)
                .cursor(.pointingHand)
                .labelsHidden()
                .controlSize(.small)
                .disabled((!loaded && demo == nil) || savingKeys.contains(SlackConfigSnapshot.presenceRouteKey))
            }

            if shownConfig.presenceRoute {
                iconCardRow(
                    symbol: "timer",
                    colors: Self.awayTileColors,
                    title: L.t("Away after", "离开判定时长"),
                    detail: L.t(
                        "How long before you're marked away.",
                        "多久没操作算作离开电脑。"
                    )
                ) {
                    SlidingPicker(
                        selection: Binding(
                            get: { shownConfig.awayAfterMinutes },
                            set: { next in
                                guard demo == nil, next != config.awayAfterMinutes else { return }
                                saveString(SlackConfigSnapshot.awayAfterMinutesKey, "\(next)") {
                                    config.awayAfterMinutes = next
                                    SlackPresenceMonitor.shared.update(
                                        enabled: config.enabled && config.presenceRoute,
                                        awayAfterMinutes: next
                                    )
                                }
                            }
                        ),
                        options: SlackPresenceEvaluator.supportedAwayMinutes.map { minutes in
                            (minutes, L.t("\(minutes)m", "\(minutes) 分钟"))
                        }
                    )
                    .disabled(demo != nil)
                }
            }

            iconCardRow(
                symbol: "bell.badge.fill",
                colors: Self.awayTileColors,
                title: L.t("Send alerts to", "提醒发到哪里"),
                detail: L.t(
                    "Owner by default, or pick a channel.",
                    "默认私信 Owner，也可改发到指定频道。"
                )
            ) {
                HStack(spacing: 8) {
                    targetChannelChip(channelId: shownConfig.alertTarget)
                    SoftButton(
                        title: L.t("Choose…", "选择…"),
                        icon: "chevron.up.chevron.down"
                    ) {
                        showAlertTargetPicker = true
                    }
                    .disabled(demo != nil)
                    .popover(isPresented: $showAlertTargetPicker, arrowEdge: .bottom) {
                        SlackChannelPickerPopover(
                            title: L.t("Send alerts to", "提醒发到哪里"),
                            channels: shownDirectory?.channels ?? [],
                            mode: .single(
                                selectedId: shownConfig.alertTarget,
                                emptyOptionTitle: L.t("Owner direct message", "Owner 私信"),
                                emptyOptionSubtitle: hasBoundOwner ? ownerDisplayText : nil,
                                ownerAvatarPath: resolvedOwner.avatarPath,
                                ownerName: hasBoundOwner ? resolvedOwner.chipName : nil,
                                allowDMIds: true
                            ) { next in
                                commitAlertTarget(next)
                            },
                            isRefreshing: refreshingDirectory,
                            onRefresh: { Task { await refreshDirectory() } },
                            onDismiss: { showAlertTargetPicker = false }
                        )
                    }
                }
            }

            iconCardRow(
                symbol: "checkmark.bubble.fill",
                colors: Self.awayTileColors,
                title: L.t("Forward approvals", "等待确认转到 Slack"),
                detail: L.t(
                    "Answer session prompts right from Slack.",
                    "需要确认时发到 Slack，点一下就能答。"
                )
            ) {
                Toggle("", isOn: Binding(
                    get: { shownConfig.forwardAsk },
                    set: { next in
                        guard demo == nil, next != config.forwardAsk else { return }
                        saveBool(SlackConfigSnapshot.forwardAskKey, next) { config.forwardAsk = next }
                    }
                ))
                .toggleStyle(.switch)
                .cursor(.pointingHand)
                .labelsHidden()
                .controlSize(.small)
                .disabled((!loaded && demo == nil) || savingKeys.contains(SlackConfigSnapshot.forwardAskKey))
            }

            iconCardRow(
                symbol: "tray.full.fill",
                colors: Self.awayTileColors,
                title: L.t("Home channel", "专属汇报频道"),
                detail: L.t(
                    "Updates, daily briefs, and alerts go here.",
                    "上线、日报和提醒都会发到这里。"
                )
            ) {
                HStack(spacing: 8) {
                    targetChannelChip(channelId: shownConfig.homeChannelId)
                    SoftButton(
                        title: L.t("Choose…", "选择…"),
                        icon: "chevron.up.chevron.down"
                    ) {
                        showHomeChannelPicker = true
                    }
                    .disabled(demo != nil)
                    .popover(isPresented: $showHomeChannelPicker, arrowEdge: .bottom) {
                        SlackChannelPickerPopover(
                            title: L.t("Home channel", "专属汇报频道"),
                            channels: shownDirectory?.channels ?? [],
                            mode: .single(
                                selectedId: shownConfig.homeChannelId,
                                emptyOptionTitle: L.t("Owner direct message", "Owner 私信"),
                                emptyOptionSubtitle: hasBoundOwner ? ownerDisplayText : nil,
                                ownerAvatarPath: resolvedOwner.avatarPath,
                                ownerName: hasBoundOwner ? resolvedOwner.chipName : nil,
                                allowDMIds: false
                            ) { next in
                                commitHomeChannel(next)
                            },
                            isRefreshing: refreshingDirectory,
                            onRefresh: { Task { await refreshDirectory() } },
                            onDismiss: { showHomeChannelPicker = false }
                        )
                    }
                }
            }

            iconCardRow(
                symbol: "moon.fill",
                colors: Self.awayTileColors,
                title: L.t("Quiet hours", "夜间安静时段"),
                detail: L.t(
                    "Holds routine check-ins overnight.",
                    "这段时间不主动打扰，紧急告警除外。"
                ),
                divider: false
            ) {
                HStack(spacing: 8) {
                    if shownConfig.quietHours.isEmpty {
                        mutedPill(L.t("Off", "未开启"))
                    } else {
                        quietHoursChip(shownConfig.quietHours)
                    }
                    SoftButton(
                        title: L.t("Edit", "设置"),
                        icon: "clock"
                    ) {
                        showQuietHoursPicker = true
                    }
                    .disabled(demo != nil)
                    .popover(isPresented: $showQuietHoursPicker, arrowEdge: .bottom) {
                        SlackQuietHoursPopover(
                            currentValue: shownConfig.quietHours,
                            onSave: { next in commitQuietHours(next) },
                            onDismiss: { showQuietHoursPicker = false }
                        )
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func targetChannelChip(channelId: String) -> some View {
        let trimmed = channelId.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            HStack(spacing: 6) {
                if hasBoundOwner {
                    SlackAvatarImage(
                        path: resolvedOwner.avatarPath,
                        name: resolvedOwner.chipName,
                        size: 16
                    )
                } else {
                    Image(systemName: "bubble.left.fill")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(.secondary)
                }
                Text(L.t("Owner DM", "Owner 私信"))
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            .padding(.leading, hasBoundOwner ? 5 : 8)
            .padding(.trailing, 9)
            .padding(.vertical, 4)
            .background(
                Capsule()
                    .fill(scheme == .dark ? Color.white.opacity(0.055) : Color.black.opacity(0.04))
            )
            .overlay(
                Capsule()
                    .strokeBorder(Color.primary.opacity(scheme == .dark ? 0.08 : 0.06), lineWidth: 0.5)
            )
            .fixedSize()
            .tip(hasBoundOwner
                 ? L.t("Direct message to \(ownerDisplayText)", "发给 \(ownerDisplayText) 的私信")
                 : L.t("Owner direct message", "Owner 私信"))
        } else if let ch = shownDirectory?.channel(for: trimmed) {
            SlackChannelChip(channelId: ch.channelId, name: ch.name, isPrivate: ch.isPrivate)
        } else {
            SlackChannelChip(channelId: trimmed, name: nil, isPrivate: trimmed.hasPrefix("G"))
        }
    }

    private func quietHoursChip(_ raw: String) -> some View {
        let formatted = SlackQuietHoursPopover.displayString(for: raw)
        return Text(formatted)
            .font(.system(size: 12, weight: .medium))
            .monospacedDigit()
            .foregroundStyle(.primary)
            .lineLimit(1)
            .padding(.horizontal, 9)
            .padding(.vertical, 4)
            .background(
                Capsule()
                    .fill(scheme == .dark ? Color.white.opacity(0.065) : Color.black.opacity(0.045))
            )
            .overlay(
                Capsule()
                    .strokeBorder(Color.primary.opacity(scheme == .dark ? 0.09 : 0.07), lineWidth: 0.5)
            )
            .fixedSize()
            .tip(formatted)
    }

    // MARK: 4. Remote Host Control

    private var remoteHostCard: some View {
        let gate = hostGate
        return SettingsCard(title: L.t("Remote Host Control", "远程主人模式")) {
            VStack(spacing: 0) {
                HStack(alignment: .center, spacing: 12) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(L.t("Remote Host control", "远程主人模式"))
                            .font(.system(size: 14))
                        Text(gate.reason ?? L.t(
                            "Let your Owner control this Mac from Slack.",
                            "允许 Owner 从 Slack 远程操作这台 Mac。"
                        ))
                        .font(.system(size: 12))
                        .foregroundStyle(Theme.caption)
                        .fixedSize(horizontal: false, vertical: true)
                        if hasBoundOwner {
                            HStack(spacing: 5) {
                                SlackAvatarImage(
                                    path: resolvedOwner.avatarPath,
                                    name: resolvedOwner.chipName,
                                    size: 15
                                )
                                Text(L.t("Owner: \(ownerDisplayText)", "授权给：\(ownerDisplayText)"))
                                    .font(.system(size: 11, weight: .medium))
                                    .foregroundStyle(.secondary)
                                    .lineLimit(1)
                                    .truncationMode(.tail)
                            }
                            .padding(.top, 2)
                        }
                    }
                    Spacer(minLength: 12)
                    Toggle("", isOn: Binding(
                        get: { gate.allowed ? shownConfig.allowHostCommands : false },
                        set: { next in
                            guard demo == nil else { return }
                            if next {
                                guard hostGate.allowed else { return }
                                confirmingRemoteHost = true
                            } else {
                                saveBool(SlackConfigSnapshot.allowHostCommandsKey, false) { config.allowHostCommands = false }
                            }
                        }
                    ))
                    .toggleStyle(.switch)
                    .cursor(.pointingHand)
                    .labelsHidden()
                    .controlSize(.small)
                    .disabled(!gate.allowed || (!loaded && demo == nil) || savingKeys.contains(SlackConfigSnapshot.allowHostCommandsKey))
                }
                .padding(12)
                .frame(minHeight: 46)
            }
        }
    }

    // MARK: Small UI Helpers

    private func iconCardRow<Control: View>(
        symbol: String,
        colors: [Color],
        title: String,
        detail: String,
        divider: Bool = true,
        @ViewBuilder control: () -> Control
    ) -> some View {
        VStack(spacing: 0) {
            HStack(alignment: .center, spacing: 12) {
                IconTile(symbol: symbol, colors: colors, size: 22)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 3) {
                    Text(title).font(.system(size: 14))
                    Text(detail)
                        .font(.system(size: 12))
                        .foregroundStyle(Theme.caption)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 12)
                control()
            }
            .padding(12)
            .frame(minHeight: 46)
            if divider {
                Rectangle().fill(Color.primary.opacity(0.05)).frame(height: 1).padding(.horizontal, 12)
            }
        }
    }

    private func saveErrorBanner(_ message: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: Icons.warning)
                .font(.system(size: 11, weight: .semibold))
            Text(message)
                .font(.system(size: 12))
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            Button {
                saveError = nil
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 10, weight: .semibold))
                    .frame(width: 20, height: 20)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .handCursor()
            .accessibilityLabel(L.t("Dismiss", "关闭"))
        }
        .foregroundStyle(Theme.amberText(scheme))
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(Theme.amber.opacity(scheme == .dark ? 0.14 : 0.08))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(Theme.amber.opacity(scheme == .dark ? 0.24 : 0.22), lineWidth: 1)
        )
    }

    private func statusPill(text: String, color: Color, dotColor: Color? = nil, symbol: String? = nil) -> some View {
        HStack(spacing: 5) {
            if let dotColor {
                Circle().fill(dotColor).frame(width: 7, height: 7)
            } else if let symbol {
                Image(systemName: symbol).font(.system(size: 10.5, weight: .semibold)).foregroundStyle(color)
            }
            Text(text)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(color)
                .lineLimit(1)
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 4)
        .background(
            Capsule().fill(color.opacity(scheme == .dark ? 0.16 : 0.10))
        )
        .fixedSize()
    }

    private func mutedPill(_ text: String) -> some View {
        Text(text)
            .font(.system(size: 11.5, weight: .medium))
            .foregroundStyle(.tertiary)
            .lineLimit(1)
            .padding(.horizontal, 9)
            .padding(.vertical, 4)
            .background(
                Capsule()
                    .fill(scheme == .dark ? Color.white.opacity(0.05) : Color.black.opacity(0.04))
            )
            .overlay(
                Capsule()
                    .strokeBorder(Color.primary.opacity(scheme == .dark ? 0.07 : 0.05), lineWidth: 0.5)
            )
            .fixedSize()
    }

    private func footerNote(_ text: String) -> some View {
        Text(text)
            .font(.system(size: 11))
            .foregroundStyle(.tertiary)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 12)
    }

    private func resolveMember(id: String) -> SlackAvatarStackItem {
        if let m = shownDirectory?.member(for: id) {
            return SlackAvatarStackItem(id: m.userId, name: m.displayName, username: m.username, avatarPath: m.avatarPath)
        }
        if let status = shownCheck.status, status.ownerUserId == id {
            let name = status.ownerDisplayName ?? status.ownerUsername.map { "@\($0)" } ?? id
            return SlackAvatarStackItem(id: id, name: name, username: status.ownerUsername, avatarPath: status.ownerAvatarPath)
        }
        return SlackAvatarStackItem(id: id, name: id, username: nil, avatarPath: nil)
    }

    private func closeAllPopovers() {
        showOwnerPicker = false
        showAllowedMembersPicker = false
        showAlertTargetPicker = false
        showHomeChannelPicker = false
        showQuietHoursPicker = false
    }

    // MARK: Actions & CLI Calls

    private func reloadAll() async {
        guard let client = model.client else {
            withTransaction(Transaction(animation: nil)) {
                check = .failed(L.t("The app can't find the cc-moss command.", "App 找不到 cc-moss 命令。"))
            }
            return
        }
        lastStatusRefresh = Date()
        async let fetchedStatusResult: Result<SlackStatus, Error> = {
            do {
                return .success(try await client.slackStatus())
            } catch {
                return .failure(error)
            }
        }()
        async let fetchedConfig = client.slackConfig()
        async let fetchedMode = client.mossMode()
        async let fetchedDirectory = try? client.slackDirectory(refresh: false)

        let nextCheck: SlackCheck = switch await fetchedStatusResult {
        case .success(let status): .known(status)
        case .failure(let error): .failed(AppModel.describe(error))
        }
        let nextConfig = await fetchedConfig
        let nextMode = await fetchedMode
        let nextDirectory = await fetchedDirectory
        guard !Task.isCancelled else { return }

        withTransaction(Transaction(animation: nil)) {
            check = nextCheck
            config = nextConfig
            mossMode = nextMode
            if let dir = nextDirectory {
                directory = dir
                model.settingsCache.slackDirectory = dir
            }
            model.settingsCache.slackCheck = nextCheck
            if let status = nextCheck.status {
                model.settingsCache.slackStatus = status
            }
            model.settingsCache.slackConfig = nextConfig
            model.settingsCache.mossMode = nextMode
            loaded = true
        }
        SlackPresenceMonitor.shared.update(
            enabled: nextConfig.enabled && nextConfig.presenceRoute,
            awayAfterMinutes: nextConfig.awayAfterMinutes
        )
    }

    private func refreshDirectory() async {
        guard demo == nil, let client = model.client, !refreshingDirectory else { return }
        refreshingDirectory = true
        defer { refreshingDirectory = false }
        if let fresh = try? await client.slackDirectory(refresh: true) {
            withTransaction(Transaction(animation: nil)) {
                directory = fresh
                model.settingsCache.slackDirectory = fresh
            }
            await refreshStatus()
        }
    }

    private func refreshStatus() async {
        lastStatusRefresh = Date()
        guard let client = model.client else {
            withTransaction(Transaction(animation: nil)) {
                check = .failed(L.t("The app can't find the cc-moss command.", "App 找不到 cc-moss 命令。"))
            }
            return
        }
        do {
            let status = try await client.slackStatus()
            withTransaction(Transaction(animation: nil)) {
                check = .known(status)
                model.settingsCache.slackCheck = .known(status)
                model.settingsCache.slackStatus = status
            }
        } catch {
            withTransaction(Transaction(animation: nil)) {
                check = .failed(AppModel.describe(error))
            }
        }
    }

    private func copyManifest() {
        copyManifestTask?.cancel()
        copyManifestTask = Task {
            let text: String
            if demo == nil, let client = model.client, let fromCLI = try? await client.slackManifest(), !fromCLI.isEmpty {
                text = fromCLI
            } else {
                text = SlackManifestFallback.yaml
            }
            guard !Task.isCancelled else { return }
            model.copy(text)
            copiedManifest = true
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled else { return }
            copiedManifest = false
        }
    }

    private func openSlackApps() {
        guard demo == nil else { return }
        NSWorkspace.shared.open(Self.slackAppsURL)
    }

    private func disconnectSlack() {
        guard let client = model.client, !disconnecting else { return }
        disconnecting = true
        connectionMessage = nil
        Task {
            do {
                try await client.disconnectSlack()
                connectionMessage = (L.t("Disconnected from Slack.", "已断开 Slack 连接。"), true)
            } catch {
                connectionMessage = (L.t("Couldn't disconnect: \(AppModel.describe(error))",
                                         "没能断开连接：\(AppModel.describe(error))"), false)
            }
            await reloadAll()
            disconnecting = false
        }
    }

    private func runTest() {
        guard let client = model.client, !testing else { return }
        testing = true
        connectionMessage = nil
        Task {
            do {
                let summary = try await client.testSlack()
                connectionMessage = (summary, true)
            } catch {
                connectionMessage = (AppModel.describe(error), false)
            }
            await refreshStatus()
            testing = false
        }
    }

    private func commitOwner(_ raw: String) {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.isEmpty || SlackPolicyGuard.isValidUserId(trimmed) else {
            saveError = L.t(
                "That doesn't look like a Slack Member ID. Start with U or W (8–16 uppercase letters or digits).",
                "这不像 Slack 成员 ID，需要以 U 或 W 开头，共 8–16 位大写字母或数字。"
            )
            return
        }
        saveString(SlackConfigSnapshot.ownerUserIdKey, trimmed) {
            config.ownerUserId = trimmed
            Task { await refreshStatus() }
        }
    }

    private func commitAllowedUsers(_ ids: [String]) {
        let clean = ids.filter { SlackPolicyGuard.isValidUserId($0) }
        let formatted = SlackConfigSnapshot.formatIdList(clean)
        saveString(SlackConfigSnapshot.allowedUserIdsKey, formatted) {
            config.allowedUserIds = SlackConfigSnapshot.parseIdList(formatted)
        }
    }

    private func commitAlertTarget(_ raw: String) {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.isEmpty || SlackPolicyGuard.isValidChannelId(trimmed) else {
            saveError = L.t(
                "That doesn't look like a channel ID. Start with C, D, or G (8–16 uppercase letters or digits).",
                "这不像频道 ID，需要以 C、D 或 G 开头（8–16 位大写字母或数字）。"
            )
            return
        }
        saveString(SlackConfigSnapshot.alertTargetKey, trimmed) {
            config.alertTarget = trimmed
        }
    }

    private func commitHomeChannel(_ raw: String) {
        let result = SlackPolicyGuard.validateHomeChannelId(raw)
        if let error = result.error {
            saveError = error
            return
        }
        saveString(SlackConfigSnapshot.homeChannelIdKey, result.value) {
            config.homeChannelId = result.value
        }
    }

    private func commitQuietHours(_ raw: String) {
        let result = SlackPolicyGuard.validateQuietHours(raw)
        if let error = result.error {
            saveError = error
            return
        }
        saveString(SlackConfigSnapshot.quietHoursKey, result.value) {
            config.quietHours = result.value
        }
    }

    private func saveBool(_ key: String, _ value: Bool, onSaved: @escaping () -> Void) {
        saveString(key, value ? "true" : "false", onSaved: onSaved)
    }

    private func saveString(_ key: String, _ value: String, onSaved: @escaping () -> Void) {
        guard let client = model.client, demo == nil else { return }
        savingKeys.insert(key)
        saveError = nil
        Task {
            defer { savingKeys.remove(key) }
            do {
                try await client.setSlackSetting(key: key, value: value)
                onSaved()
                model.settingsCache.slackConfig = config
            } catch {
                saveError = L.t("Couldn't save: \(AppModel.describe(error))",
                                "没能保存：\(AppModel.describe(error))")
            }
        }
    }
}

/// Calm amber banner when macOS Keychain returns exit 36 (`errSecInteractionNotAllowed`).
/// Explicitly reassures the user that existing Slack credentials were NOT deleted or reset.
private struct SlackKeychainLockedBanner: View {
    var demo = false
    let onRefresh: () -> Void
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            ZStack {
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(Theme.amber.opacity(scheme == .dark ? 0.22 : 0.14))
                Image(systemName: "lock.shield")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(Theme.amberText(scheme))
            }
            .frame(width: 24, height: 24)
            .padding(.top, 1)
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 3) {
                Text(L.t("Login Keychain is locked", "登录钥匙串已锁定"))
                    .font(.system(size: 13, weight: .medium))
                Text(L.t(
                    "Your Slack tokens are still saved and were not reset. Unlock your macOS login Keychain, then click Refresh.",
                    "你的 Slack 凭据仍然安全保留，不会被清空或重置。解锁本机登录钥匙串后，点刷新即可。"
                ))
                .font(.system(size: 11.5))
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 10)
            SoftButton(title: L.t("Refresh", "刷新"), icon: Icons.refresh, prominent: true) {
                if !demo { onRefresh() }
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

/// Masked counterpart to `FilledField` so Slack tokens are never echoed in plain text.
struct SecureFilledField: View {
    let placeholder: String
    @Binding var text: String
    var tint: Color? = nil
    var onSubmit: () -> Void = {}
    @FocusState private var focused: Bool
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        SecureField(placeholder, text: $text)
            .textFieldStyle(.plain)
            .font(.system(size: 12, design: .monospaced))
            .focused($focused)
            .onSubmit(onSubmit)
            .padding(.horizontal, 10)
            .frame(height: 28)
            .background(RoundedRectangle(cornerRadius: 7).fill(Theme.selection(scheme).opacity(0.8)))
            .overlay(
                RoundedRectangle(cornerRadius: 7)
                    .strokeBorder(tint?.opacity(0.8) ?? (focused ? Theme.brand.opacity(0.7) : Theme.hairline(scheme)),
                                  lineWidth: focused || tint != nil ? 1.5 : 1)
            )
            .animation(.easeOut(duration: 0.12), value: focused)
    }
}
