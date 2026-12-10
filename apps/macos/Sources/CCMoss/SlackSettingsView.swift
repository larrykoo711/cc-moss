import AppKit
import MossKit
import SwiftUI

/// Canned state for off-screen renders (`Render.swift`) of Settings › Slack.
struct SlackSettingsDemo {
    var status: SlackCheck
    var config: SlackConfigSnapshot
    var mossMode: MossMode = .steward
}

/// Settings › Slack: Connection & OAuth, Identity & Access (`Owner`, DM, allowlists),
/// Presence & Forwarding, and the fail-closed Remote Host Control kill switch.
struct SlackSettingsView: View {
    let model: AppModel
    var demo: SlackSettingsDemo?

    @State private var check: SlackCheck = .checking
    @State private var config = SlackConfigSnapshot()
    @State private var mossMode: MossMode = .steward
    @State private var loaded = false

    @State private var showConnectSheet = false
    @State private var confirmingDisconnect = false
    @State private var confirmingRemoteHost = false

    @State private var testing = false
    @State private var disconnecting = false
    @State private var copiedManifest = false
    @State private var copyManifestTask: Task<Void, Never>?
    @State private var connectionMessage: (text: String, ok: Bool)?
    @State private var savingKeys: Set<String> = []
    @State private var saveError: String?

    @State private var editingField: EditableField?
    @State private var draftText = ""
    @State private var draftError: String?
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

    private enum EditableField: Equatable {
        case owner
        case allowedUsers
        case allowedChannels
        case homeChannel
        case quietHours
        case alertTarget
    }

    private var shownCheck: SlackCheck { demo?.status ?? check }
    private var shownConfig: SlackConfigSnapshot { demo?.config ?? config }
    private var shownMossMode: MossMode { demo?.mossMode ?? mossMode }

    private var effectiveOwnerId: String? {
        let configured = shownConfig.ownerUserId.trimmingCharacters(in: .whitespacesAndNewlines)
        if !configured.isEmpty { return configured }
        return shownCheck.status?.ownerUserId
    }

    private var ownerDisplayText: String {
        if let status = shownCheck.status {
            return status.ownerDisplay(fallbackOwnerUserId: shownConfig.ownerUserId)
        }
        return SlackOwnerDisplay.formatted(userId: shownConfig.ownerUserId, username: nil)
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
        identityCard
        presenceCard
        remoteHostCard
        footerNote(L.t(
            "Off by default. Only your Owner can act, and destructive steps still ask.",
            "默认关闭。仅 Owner 可操作，不可逆动作仍会先问你。"
        ))
        .onAppear {
            if let demo {
                config = demo.config
                mossMode = demo.mossMode
                loaded = true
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
        .sheet(isPresented: $showConnectSheet) {
            SlackConnectSheet(
                initialOwnerId: shownConfig.ownerUserId,
                onCopyManifest: { copyManifest() },
                onOpenSlackApps: { openSlackApps() },
                onConnect: { botToken, appToken, ownerId in
                    try await connectSlack(botToken: botToken, appToken: appToken, ownerId: ownerId)
                }
            )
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
                CardRow(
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
                BrandTile(.slack, size: 22)
                VStack(alignment: .leading, spacing: 3) {
                    Text(connectionTitle)
                        .font(.system(size: 14, weight: .medium))
                    Text(connectionDetail)
                        .font(.system(size: 12))
                        .foregroundStyle(connectionDetailColor)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 12)
                connectionStatusControl
            }
            .padding(12)
            .frame(minHeight: 50)
            Rectangle().fill(Color.primary.opacity(0.05)).frame(height: 1).padding(.horizontal, 12)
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
                status.workspaceName.map { "Slack · \($0)" } ?? L.t("Slack · Connected", "Slack · 已连接")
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
                let bot = status.botName.map { "@\($0)" } ?? status.botUserId
                if let bot {
                    return L.t("Connected · \(bot)", "已连上 · \(bot)")
                }
                return L.t("Connected", "已连上")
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
                    dotColor: .green
                )
            } else {
                SoftButton(title: L.t("Connect…", "连接…"), icon: "link", prominent: true) {
                    if demo == nil { showConnectSheet = true }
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
                    dotColor: .green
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
                    dotColor: Theme.amber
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
        CardRow(
            title: L.t("Connection", "连接管理"),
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

    // MARK: 2. Access

    private var identityCard: some View {
        SettingsCard(title: L.t("Access", "成员与权限")) {
            // Label MUST be strictly "Owner" per user spec.
            CardRow(
                title: "Owner",
                detail: L.t(
                    "Primary member who can message and approve.",
                    "唯一主控成员，可私信对话与远程审批。"
                ),
                divider: editingField != .owner
            ) {
                HStack(spacing: 8) {
                    monoPill(ownerDisplayText, muted: !hasBoundOwner)
                    SoftButton(
                        title: editingField == .owner ? L.t("Close", "收起") : L.t("Edit", "编辑"),
                        icon: "pencil"
                    ) {
                        toggleEditor(.owner, initial: effectiveOwnerId ?? "")
                    }
                    .disabled(demo != nil)
                }
            }
            if editingField == .owner {
                inlineEditor(
                    placeholder: "U0123456789",
                    hint: L.t("Slack Member ID starting with U or W (e.g. U0123456789).",
                              "以 U 或 W 开头的 Slack 成员 ID（如 U0123456789）。"),
                    divider: true
                ) {
                    saveOwner()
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
                title: L.t("Allowed members", "允许的成员"),
                detail: L.t(
                    "Owner only when left empty.",
                    "留空时只响应 Owner。"
                ),
                divider: editingField != .allowedUsers
            ) {
                HStack(spacing: 8) {
                    monoPill(
                        idListSummary(shownConfig.allowedUserIds, emptyLabel: L.t("Owner only", "仅 Owner")),
                        muted: shownConfig.allowedUserIds.isEmpty
                    )
                    SoftButton(
                        title: editingField == .allowedUsers ? L.t("Close", "收起") : L.t("Edit", "编辑"),
                        icon: "pencil"
                    ) {
                        toggleEditor(.allowedUsers, initial: SlackConfigSnapshot.formatIdList(shownConfig.allowedUserIds))
                    }
                    .disabled(demo != nil)
                }
            }
            if editingField == .allowedUsers {
                inlineEditor(
                    placeholder: "U0123456789, U0987654321",
                    hint: L.t("Comma-separated Slack Member IDs (U… / W…). Leave empty for Owner only.",
                              "逗号分隔成员 ID（U… / W…）；留空表示仅响应 Owner。"),
                    divider: true
                ) {
                    saveAllowedUsers()
                }
            }

            CardRow(
                title: L.t("Allowed channels", "允许的频道"),
                detail: L.t(
                    "No channels when left empty.",
                    "留空时不响应任何频道。"
                ),
                divider: editingField == .allowedChannels
            ) {
                HStack(spacing: 8) {
                    monoPill(
                        idListSummary(shownConfig.allowedChannelIds, emptyLabel: L.t("None", "无")),
                        muted: shownConfig.allowedChannelIds.isEmpty
                    )
                    SoftButton(
                        title: editingField == .allowedChannels ? L.t("Close", "收起") : L.t("Edit", "编辑"),
                        icon: "pencil"
                    ) {
                        toggleEditor(.allowedChannels, initial: SlackConfigSnapshot.formatIdList(shownConfig.allowedChannelIds))
                    }
                    .disabled(demo != nil)
                }
            }
            if editingField == .allowedChannels {
                inlineEditor(
                    placeholder: "C0123456789, G0987654321",
                    hint: L.t("Comma-separated Slack Channel IDs (C… / G…). Leave empty for no channels.",
                              "逗号分隔频道 ID（C… / G…）；留空表示不响应任何频道。"),
                    divider: false
                ) {
                    saveAllowedChannels()
                }
            }
        }
    }

    // MARK: 3. Alerts & Away

    private var presenceCard: some View {
        SettingsCard(title: L.t("Alerts & Away", "离开与提醒")) {
            CardRow(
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
                CardRow(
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

            CardRow(
                title: L.t("Send alerts to", "提醒发到哪里"),
                detail: L.t(
                    "Owner by default, or pick a channel.",
                    "默认私信 Owner，也可改发到指定频道。"
                ),
                divider: editingField != .alertTarget
            ) {
                HStack(spacing: 8) {
                    monoPill(
                        shownConfig.alertTarget.isEmpty ? L.t("Owner direct message", "Owner 私信") : shownConfig.alertTarget,
                        muted: shownConfig.alertTarget.isEmpty
                    )
                    SoftButton(
                        title: editingField == .alertTarget ? L.t("Close", "收起") : L.t("Edit", "编辑"),
                        icon: "pencil"
                    ) {
                        toggleEditor(.alertTarget, initial: shownConfig.alertTarget)
                    }
                    .disabled(demo != nil)
                }
            }
            if editingField == .alertTarget {
                inlineEditor(
                    placeholder: "C… / D… / G…",
                    hint: L.t("Enter a channel or DM ID (C… / D… / G…), or leave blank for Owner direct message.",
                              "填写频道或会话 ID（C… / D… / G…），留空则发到 Owner 私信。"),
                    divider: true
                ) {
                    saveAlertTarget()
                }
            }

            CardRow(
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
                ),
                divider: editingField != .homeChannel
            ) {
                HStack(spacing: 8) {
                    monoPill(
                        shownConfig.homeChannelId.isEmpty ? L.t("Owner direct message", "Owner 私信") : shownConfig.homeChannelId,
                        muted: shownConfig.homeChannelId.isEmpty
                    )
                    SoftButton(
                        title: editingField == .homeChannel ? L.t("Close", "收起") : L.t("Edit", "编辑"),
                        icon: "pencil"
                    ) {
                        toggleEditor(.homeChannel, initial: shownConfig.homeChannelId)
                    }
                    .disabled(demo != nil)
                }
            }
            if editingField == .homeChannel {
                inlineEditor(
                    placeholder: L.t("Leave blank for Owner direct message", "留空则发到 Owner 私信"),
                    hint: L.t("Channel ID starting with C or G (e.g. C0123456789). Leave blank for Owner direct message.",
                              "填写以 C 或 G 开头的频道 ID（如 C0123456789），留空则发到 Owner 私信。"),
                    divider: true
                ) {
                    saveHomeChannel()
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
                    monoPill(
                        shownConfig.quietHours.isEmpty ? L.t("Off", "未开启") : shownConfig.quietHours,
                        muted: shownConfig.quietHours.isEmpty
                    )
                    SoftButton(
                        title: editingField == .quietHours ? L.t("Close", "收起") : L.t("Edit", "编辑"),
                        icon: "pencil"
                    ) {
                        toggleEditor(.quietHours, initial: shownConfig.quietHours)
                    }
                    .disabled(demo != nil)
                }
            }
            if editingField == .quietHours {
                inlineEditor(
                    placeholder: "23:00-08:00",
                    hint: L.t("24-hour range like 23:00-08:00. Leave blank to turn off.",
                              "按 24 小时制填写，如 23:00-08:00；留空则关闭。"),
                    divider: false
                ) {
                    saveQuietHours()
                }
            }
        }
    }

    // MARK: 4. Remote Host Control

    private var remoteHostCard: some View {
        let gate = hostGate
        return SettingsCard(title: L.t("Remote Host Control", "远程主人模式")) {
            CardRow(
                title: L.t("Remote Host control", "远程主人模式"),
                detail: gate.reason ?? L.t(
                    "Let your Owner control this Mac from Slack.",
                    "允许 Owner 从 Slack 远程操作这台 Mac。"
                ),
                divider: false
            ) {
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

    private func monoPill(_ text: String, muted: Bool) -> some View {
        Text(text)
            .font(.system(size: 11.5, weight: .medium, design: muted ? .default : .monospaced))
            .foregroundStyle(muted ? AnyShapeStyle(.tertiary) : AnyShapeStyle(.secondary))
            .lineLimit(1)
            .truncationMode(.middle)
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(scheme == .dark ? Color.white.opacity(0.06) : Color.black.opacity(0.045))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .strokeBorder(Color.primary.opacity(scheme == .dark ? 0.08 : 0.06), lineWidth: 0.5)
            )
            .frame(maxWidth: 210, alignment: .trailing)
            .tip(text)
    }

    private func idListSummary(_ ids: [String], emptyLabel: String) -> String {
        guard !ids.isEmpty else { return emptyLabel }
        if ids.count == 1 { return ids[0] }
        return L.t("\(ids.count) IDs", "\(ids.count) 项")
    }

    private func inlineEditor(placeholder: String, hint: String, divider: Bool, onSave: @escaping () -> Void) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                FilledField(
                    placeholder: placeholder,
                    text: $draftText,
                    monospaced: true,
                    tint: draftError != nil ? Theme.amber : nil,
                    onSubmit: onSave
                )
                SoftButton(title: L.t("Save", "保存"), icon: "checkmark", prominent: true) {
                    onSave()
                }
                SoftButton(title: L.t("Cancel", "取消"), icon: "xmark") {
                    editingField = nil
                    draftError = nil
                }
            }
            Text(draftError ?? hint)
                .font(.system(size: 11))
                .foregroundStyle(draftError != nil ? AnyShapeStyle(Theme.amberText(scheme)) : AnyShapeStyle(.tertiary))
                .fixedSize(horizontal: false, vertical: true)
            if divider {
                Rectangle().fill(Color.primary.opacity(0.05)).frame(height: 1).padding(.top, 4)
            }
        }
        .padding(.horizontal, 12)
        .padding(.bottom, 12)
    }

    private func footerNote(_ text: String) -> some View {
        Text(text)
            .font(.system(size: 11))
            .foregroundStyle(.tertiary)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 12)
    }

    // MARK: Actions & CLI Calls

    private func toggleEditor(_ field: EditableField, initial: String) {
        if editingField == field {
            editingField = nil
            draftError = nil
        } else {
            editingField = field
            draftText = initial
            draftError = nil
        }
    }

    private func reloadAll() async {
        guard let client = model.client else {
            check = .failed(L.t("The app can't find the cc-moss command.", "App 找不到 cc-moss 命令。"))
            return
        }
        async let fetchedConfig = client.slackConfig()
        async let fetchedMode = client.mossMode()
        await refreshStatus()
        config = await fetchedConfig
        mossMode = await fetchedMode
        loaded = true
        SlackPresenceMonitor.shared.update(
            enabled: config.enabled && config.presenceRoute,
            awayAfterMinutes: config.awayAfterMinutes
        )
    }

    private func refreshStatus() async {
        lastStatusRefresh = Date()
        guard let client = model.client else {
            check = .failed(L.t("The app can't find the cc-moss command.", "App 找不到 cc-moss 命令。"))
            return
        }
        do {
            let status = try await client.slackStatus()
            check = .known(status)
        } catch {
            check = .failed(AppModel.describe(error))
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

    private func connectSlack(botToken: String, appToken: String, ownerId: String?) async throws {
        guard let client = model.client else {
            throw MossClient.Failure.command(L.t("cc-moss not found", "没找到 cc-moss"))
        }
        try await client.connectSlack(botToken: botToken, appToken: appToken, ownerUserId: ownerId)
        connectionMessage = (L.t("Connected to Slack.", "已成功连接到 Slack。"), true)
        await reloadAll()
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

    private func saveOwner() {
        let trimmed = draftText.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty && !SlackPolicyGuard.isValidUserId(trimmed) {
            draftError = L.t(
                "That doesn't look like a Slack Member ID. Start with U or W (8–16 uppercase letters or digits).",
                "这不像 Slack 成员 ID，需要以 U 或 W 开头，共 8–16 位大写字母或数字。"
            )
            return
        }
        draftError = nil
        saveString(SlackConfigSnapshot.ownerUserIdKey, trimmed, forEditor: .owner) {
            config.ownerUserId = trimmed
            editingField = nil
            Task { await refreshStatus() }
        }
    }

    private func saveAllowedUsers() {
        let result = SlackPolicyGuard.validateUserIdList(draftText)
        guard result.invalid.isEmpty else {
            let bad = result.invalid.joined(separator: ", ")
            draftError = L.t(
                result.invalid.count == 1
                    ? "That doesn't look like a Slack Member ID: \(bad). Start with U or W."
                    : "These don't look like Slack Member IDs: \(bad). Start with U or W.",
                "这不像 Slack 成员 ID（需以 U 或 W 开头）：\(bad)"
            )
            return
        }
        draftError = nil
        let formatted = SlackConfigSnapshot.formatIdList(result.valid)
        saveString(SlackConfigSnapshot.allowedUserIdsKey, formatted, forEditor: .allowedUsers) {
            config.allowedUserIds = result.valid
            editingField = nil
        }
    }

    private func saveAllowedChannels() {
        let result = SlackPolicyGuard.validateChannelIdList(draftText)
        guard result.invalid.isEmpty else {
            let bad = result.invalid.joined(separator: ", ")
            draftError = L.t(
                result.invalid.count == 1
                    ? "That doesn't look like a channel ID: \(bad). Start with C, D, or G."
                    : "These don't look like channel IDs: \(bad). Start with C, D, or G.",
                "这不像频道 ID（需以 C、D 或 G 开头）：\(bad)"
            )
            return
        }
        draftError = nil
        let formatted = SlackConfigSnapshot.formatIdList(result.valid)
        saveString(SlackConfigSnapshot.allowedChannelIdsKey, formatted, forEditor: .allowedChannels) {
            config.allowedChannelIds = result.valid
            editingField = nil
        }
    }

    private func saveHomeChannel() {
        let result = SlackPolicyGuard.validateHomeChannelId(draftText)
        if let error = result.error {
            draftError = error
            return
        }
        draftError = nil
        saveString(SlackConfigSnapshot.homeChannelIdKey, result.value, forEditor: .homeChannel) {
            config.homeChannelId = result.value
            editingField = nil
        }
    }

    private func saveQuietHours() {
        let result = SlackPolicyGuard.validateQuietHours(draftText)
        if let error = result.error {
            draftError = error
            return
        }
        draftError = nil
        saveString(SlackConfigSnapshot.quietHoursKey, result.value, forEditor: .quietHours) {
            config.quietHours = result.value
            editingField = nil
        }
    }

    private func saveAlertTarget() {
        let trimmed = draftText.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty && !SlackPolicyGuard.isValidChannelId(trimmed) {
            draftError = L.t(
                "That doesn't look like a channel ID. Start with C, D, or G (8–16 uppercase letters or digits), or leave blank for Owner direct message.",
                "这不像频道 ID，需要以 C、D 或 G 开头（8–16 位大写字母或数字），留空则发到 Owner 私信。"
            )
            return
        }
        draftError = nil
        saveString(SlackConfigSnapshot.alertTargetKey, trimmed, forEditor: .alertTarget) {
            config.alertTarget = trimmed
            editingField = nil
        }
    }

    private func saveBool(_ key: String, _ value: Bool, onSaved: @escaping () -> Void) {
        saveString(key, value ? "true" : "false", onSaved: onSaved)
    }

    private func saveString(_ key: String, _ value: String, forEditor field: EditableField? = nil,
                            onSaved: @escaping () -> Void) {
        guard let client = model.client, demo == nil else { return }
        savingKeys.insert(key)
        if field == nil { saveError = nil }
        Task {
            defer { savingKeys.remove(key) }
            do {
                try await client.setSlackSetting(key: key, value: value)
                onSaved()
            } catch {
                let message = L.t("Couldn't save: \(AppModel.describe(error))",
                                  "没能保存：\(AppModel.describe(error))")
                if let field, editingField == field {
                    draftError = message
                } else {
                    saveError = message
                }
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
                    .foregroundStyle(Theme.amber)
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

/// Native sheet wizard for entering Bot Token (`xoxb-`) and App-Level Token (`xapp-`) via SecureField.
private struct SlackConnectSheet: View {
    let initialOwnerId: String
    let onCopyManifest: () -> Void
    let onOpenSlackApps: () -> Void
    let onConnect: (String, String, String?) async throws -> Void

    @State private var botToken = ""
    @State private var appToken = ""
    @State private var ownerId = ""
    @State private var copiedManifest = false
    @State private var copyResetTask: Task<Void, Never>?
    @State private var submitting = false
    @State private var errorMessage: String?
    @Environment(\.colorScheme) private var scheme
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 10) {
                BrandTile(.slack, size: 26)
                VStack(alignment: .leading, spacing: 2) {
                    Text(L.t("Connect Slack", "连接 Slack"))
                        .font(.system(size: 15, weight: .semibold))
                    Text(L.t(
                        "Credentials stay in macOS Keychain and are never saved as plain text.",
                        "凭据只存在系统钥匙串里，不会保存为明文。"
                    ))
                    .font(.system(size: 11.5))
                    .foregroundStyle(.secondary)
                }
                Spacer()
            }

            HStack(spacing: 8) {
                SoftButton(
                    title: copiedManifest ? L.t("1. Copied", "1. 已复制") : L.t("1. Copy Manifest", "1. 复制模板"),
                    icon: copiedManifest ? Icons.copied : Icons.copy
                ) {
                    onCopyManifest()
                    copyResetTask?.cancel()
                    copiedManifest = true
                    copyResetTask = Task {
                        try? await Task.sleep(for: .seconds(2))
                        guard !Task.isCancelled else { return }
                        copiedManifest = false
                    }
                }
                SoftButton(title: L.t("2. Open Slack Apps", "2. 打开 Slack 后台"), icon: Icons.open) {
                    onOpenSlackApps()
                }
            }

            VStack(alignment: .leading, spacing: 10) {
                fieldBlock(
                    label: "Bot Token",
                    hint: L.t("Copy xoxb-… from OAuth & Permissions after installing.",
                              "安装到工作区后，在 OAuth & Permissions 复制 xoxb-…")
                ) {
                    SecureFilledField(placeholder: "xoxb-…", text: $botToken, onSubmit: submit)
                }

                fieldBlock(
                    label: "App Token",
                    hint: L.t("Create xapp-… under Basic Information › App-Level Tokens.",
                              "在 Basic Information › App-Level Tokens 生成 xapp-…")
                ) {
                    SecureFilledField(placeholder: "xapp-…", text: $appToken, onSubmit: submit)
                }

                fieldBlock(
                    label: L.t("Owner (optional)", "Owner（选填）"),
                    hint: L.t("Your Slack Member ID; can also be set later.",
                              "你的 Slack 成员 ID，也可连上后再填。")
                ) {
                    FilledField(placeholder: "U0123456789", text: $ownerId, monospaced: true, onSubmit: submit)
                }
            }

            if let errorMessage {
                Text(errorMessage)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Theme.amberText(scheme))
                    .fixedSize(horizontal: false, vertical: true)
            }

            HStack {
                Spacer()
                SoftButton(title: L.t("Cancel", "取消"), icon: "xmark") {
                    clearSecrets()
                    dismiss()
                }
                .disabled(submitting)

                if submitting {
                    ProgressView().controlSize(.small).padding(.horizontal, 12)
                } else {
                    SoftButton(title: L.t("Connect", "连接"), icon: "link", prominent: true) {
                        submit()
                    }
                    .disabled(botToken.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                              || appToken.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
        .padding(20)
        .frame(width: 460)
        .onAppear {
            if ownerId.isEmpty { ownerId = initialOwnerId }
        }
        .onDisappear {
            copyResetTask?.cancel()
            clearSecrets()
        }
    }

    private func fieldBlock<Field: View>(label: String, hint: String, @ViewBuilder field: () -> Field) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(label).font(.system(size: 12, weight: .medium))
            field()
            Text(hint).font(.system(size: 11)).foregroundStyle(.tertiary)
        }
    }

    private func submit() {
        guard !submitting else { return }
        let cleanBot = botToken.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanApp = appToken.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanOwner = ownerId.trimmingCharacters(in: .whitespacesAndNewlines)

        guard SlackPolicyGuard.isValidBotToken(cleanBot) else {
            errorMessage = L.t("Bot Token must start with xoxb- and contain no spaces.",
                               "Bot Token 必须以 xoxb- 开头且不含空格。")
            return
        }
        guard SlackPolicyGuard.isValidAppToken(cleanApp) else {
            errorMessage = L.t("App-Level Token must start with xapp- and contain no spaces.",
                               "App-Level Token 必须以 xapp- 开头且不含空格。")
            return
        }
        if !cleanOwner.isEmpty && !SlackPolicyGuard.isValidUserId(cleanOwner) {
            errorMessage = L.t("Owner ID must start with U or W (8–16 uppercase letters/digits).",
                               "Owner ID 必须以 U 或 W 开头（8–16 位大写字母或数字）。")
            return
        }

        errorMessage = nil
        submitting = true
        Task {
            do {
                try await onConnect(cleanBot, cleanApp, cleanOwner.isEmpty ? nil : cleanOwner)
                clearSecrets()
                dismiss()
            } catch {
                errorMessage = AppModel.describe(error)
            }
            submitting = false
        }
    }

    private func clearSecrets() {
        botToken = ""
        appToken = ""
    }
}

/// Masked counterpart to `FilledField` so Slack tokens are never echoed in plain text.
private struct SecureFilledField: View {
    let placeholder: String
    @Binding var text: String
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
                    .strokeBorder(focused ? Theme.brand.opacity(0.7) : Theme.hairline(scheme),
                                  lineWidth: focused ? 1.5 : 1)
            )
            .animation(.easeOut(duration: 0.12), value: focused)
    }
}
