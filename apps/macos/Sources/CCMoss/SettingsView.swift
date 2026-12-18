import AppKit
import MossKit
import ServiceManagement
import SwiftUI

/// The settings window, after Raycast's (measured from its settings
/// stylesheet): a floating glass sidebar under the window buttons with a
/// large search field and roomy section rows (no account row: cc-moss has
/// no accounts; who it is lives on About); on the right a
/// back/forward capsule and grouped rows (2.5% tint, 46 pt rows, 12 pt
/// insets, 5% hairlines, 32 pt group titles). Every change applies at once.
/// Sections arrive with the features they configure; none is a placeholder.
struct SettingsView: View {
    @Bindable var model: AppModel
    @State var tab: Tab = .general
    /// Canned `alias ls --json` for screenshots.
    var aliasDemo: AliasList?
    /// A canned daemon check for screenshots.
    var daemonDemo: DaemonCheck?
    /// A canned Moss check for screenshots.
    var mossDemo: MossCheck?
    /// A canned Slack state for screenshots.
    var slackDemo: SlackSettingsDemo?
    /// A canned built-in assistant skills status for screenshots.
    var skillsDemo: ToolkitSkillStatus?
    @State private var search = ""
    @FocusState private var searchFocused: Bool
    @State private var back: [Tab] = []
    @State private var forward: [Tab] = []
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    static let size = CGSize(width: 820, height: 560)
    static let minHeight: CGFloat = 500

    /// The sections, in the sidebar's order. Everyday things first, one
    /// subject per page; About stands apart at the bottom of the list.
    enum Tab: String, CaseIterable, Hashable {
        case general, shortcuts, menuBar, mo, notifications, permissions, moss, slack, about

        var title: String {
            switch self {
            case .general: L.t("General", "通用")
            case .menuBar: L.t("Menu Bar", "菜单栏")
            case .mo: L.t("Mo", "小莫")
            case .notifications: L.t("Notifications", "通知")
            case .shortcuts: L.t("Shortcuts", "快捷键")
            case .permissions: L.t("Permissions", "权限")
            case .moss: "Moss"
            case .slack: "Slack"
            case .about: L.t("About", "关于")
            }
        }

        var icon: String {
            switch self {
            case .general: Icons.general
            case .menuBar: "menubar.rectangle"
            case .mo: "face.smiling"
            case .notifications: Icons.notifications
            case .shortcuts: Icons.shortcuts
            case .permissions: Icons.permissions
            case .moss: "server.rack"
            case .slack: "bubble.left.and.bubble.right"
            case .about: "infinity"
            }
        }

        /// A little room above this one in the sidebar: it starts a group.
        var startsGroup: Bool { self == .about }

        /// Words that find this section from the search field.
        var keywords: [String] {
            switch self {
            case .general: [title, L.t("login startup language english chinese appearance theme light dark mode new session agent default effort reasoning claude antigravity agy bypass permission skill skills assistant workspace folder directory terminal ghostty rex iterm wezterm kitty alacritty",
                                       "开机 登录 启动 语言 中文 英文 english 外观 主题 浅色 深色 暗色 theme 新会话 助手 默认 推理 强度 effort claude antigravity agy bypass 权限 放手 技能 内置技能 助手技能 工作区 目录 文件夹 终端 ghostty rex iterm wezterm kitty alacritty")]
            case .menuBar: [title, L.t("icon number count motion animation cpu", "图标 数字 数量 动态 动画 cpu 状态栏")]
            case .mo: [title, "Mo", L.t("pet desktop companion size interaction quiet everyday active voice speech speak sound chime read aloud",
                                       "宠物 桌面 小伙伴 大小 互动 安静 日常 积极 声音 语音 说话 朗读 播报 提示音 voice")]
            case .notifications: [title, L.t("alert banner notification center needs you permission question stopped interrupted finished turn bring back restore mo pet do not disturb",
                                             "提醒 通知中心 横幅 需要你确认 权限 提问 断了 中断 做完 这一轮 找回 小莫 宠物 勿扰 notification")]
            case .shortcuts: [title, "alias", L.t("shortcut hotkey keyboard double tap control panel command terminal short name type",
                                                  "快捷键 热键 键盘 连按 唤出 面板 短命令 终端 别名 输入 alias")]
            case .permissions: [title, L.t("privacy security accessibility automation notifications allow system events terminal tab double tap full disk access files folders documents tmux host drag",
                                           "隐私 安全 辅助功能 自动化 通知 允许 授权 system events 终端 标签页 连按 完全磁盘访问 文件和文件夹 文稿 tmux 主人 拖拽 拖放")]
            case .moss: [title, L.t("moss resident session always on off switch restart daemon background launchd login running start keep alive checkup daily brief backend assistant claude antigravity agy mode permission steward host tcc documents full disk access awake sleep caffeinate reboot auto restore pmset",
                                     "Moss 常驻 会话 一直开着 开关 关闭 重启 守护进程 后台 登录 运行 启动 launchd 体检 每天 简报 助手 后端 backend claude antigravity agy 模式 权限模式 管家 主人 steward host 文稿 磁盘权限 常开 休眠 重启恢复 pmset")]
            case .slack: [title, "Slack", "Bot", "OAuth", "Socket Mode", "Owner", "DM",
                          L.t("slack bot oauth socket mode owner direct message dm channel home channel daily brief quiet hours overnight do not disturb allowlist whitelist presence away forward approval remote host keychain files documents attachments reinstall skill skills habits safety check confirmation",
                              "Slack Bot OAuth Socket Mode Owner 私信 DM 频道 汇报频道 专属频道 日报 安静时段 夜间 静默 勿扰 白名单 成员 在场 离开 自动转推 代答 远程 主人模式 钥匙串 文件权限 文件 文档 附件 重装 技能审批 技能 习惯 安全确认 待批")]
            case .about: [title, "cc-moss", "GitHub", "debug", "diagnostics", "log", "logs", "export", "improve",
                          L.t("version update license command line program path debug diagnostics log export improve",
                              "版本 更新 许可 命令行 程序 位置 路径 调试 诊断 日志 导出 改进 排障")]
            }
        }
    }

    /// Open on a given section (Mo's menu opens on Mo): taken when the
    /// window appears, or at once if it is already open.
    @MainActor static func show(_ tab: Tab) {
        pendingTab = tab
        NotificationCenter.default.post(name: showTab, object: tab.rawValue)
    }

    @MainActor private static var pendingTab: Tab?
    static let showTab = Notification.Name("cc-moss.settings.showTab")

    private var tabs: [Tab] {
        let q = search.lowercased().trimmingCharacters(in: .whitespaces)
        guard !q.isEmpty else { return Tab.allCases }
        return Tab.allCases.filter { $0.keywords.joined(separator: " ").lowercased().contains(q) }
    }

    private func go(_ t: Tab) {
        guard t != tab else { return }
        back.append(tab)
        forward.removeAll()
        tab = t
    }

    private func goBack() {
        guard let t = back.popLast() else { return }
        forward.append(tab)
        tab = t
    }

    private func goForward() {
        guard let t = forward.popLast() else { return }
        back.append(tab)
        tab = t
    }

    var body: some View {
        HStack(spacing: 0) {
            sidebar
                .frame(width: 252)
                .padding(8)
            VStack(alignment: .leading, spacing: 0) {
                // The page's name beside back and forward, as in System Settings.
                HStack(spacing: 12) {
                    NavCapsule(
                        canGoBack: !back.isEmpty, canGoForward: !forward.isEmpty,
                        goBack: goBack,
                        goForward: goForward
                    )
                    Text(tab.title)
                        .font(.system(size: 15, weight: .semibold))
                        .contentTransition(reduceMotion ? .identity : .opacity)
                        .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: tab)
                }
                .padding(.top, 10)
                .padding(.bottom, 14)
                ScrollView {
                    VStack(alignment: .leading, spacing: 16) {
                        switch tab {
                        case .general: GeneralSettings(model: model, skillsDemo: skillsDemo)
                        case .menuBar: MenuBarSettings(model: model)
                        case .mo: PetSettings()
                        case .notifications: NotificationSettings(model: model)
                        case .shortcuts: ShortcutsSettings(model: model, demo: aliasDemo)
                        case .permissions: PermissionsSettings(model: model)
                        case .moss: MossSettings(model: model, demo: daemonDemo, mossDemo: mossDemo)
                        case .slack: SlackSettingsView(model: model, demo: slackDemo)
                        case .about: AboutSettings(model: model)
                        }
                    }
                    .padding(.bottom, 20)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .id(tab)
                .scrollIndicators(.automatic)
                .scrollBounceBehavior(.basedOnSize)
            }
            .padding(.leading, 6)
            .padding(.trailing, 20)
        }
        // Fill whatever height the window has: the hidden title bar still
        // counts 28 pt, and a fixed height left a strip at the bottom.
        .frame(width: Self.size.width)
        .frame(minHeight: Self.minHeight, maxHeight: .infinity)
        .background(Theme.surface(scheme))
        .background(.regularMaterial)
        .ignoresSafeArea()
        // Keyboard navigation shortcuts (⌘F search, ⌘[/⌘] history) while preserving native focus rings.
        .background {
            Group {
                Button("") { searchFocused = true }
                    .keyboardShortcut("f", modifiers: .command)
                Button("") { goBack() }
                    .keyboardShortcut("[", modifiers: .command)
                    .disabled(back.isEmpty)
                Button("") { goForward() }
                    .keyboardShortcut("]", modifiers: .command)
                    .disabled(forward.isEmpty)
            }
            .opacity(0)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
        // Every layout pass puts the window buttons back inside the sidebar
        // and keeps the window exactly our size; doing it once on open was
        // undone by the next layout.
        .background(WindowLayoutHook())
        .tooltipLayer()
        // No raising here: whoever opens Settings raises it. A language switch
        // rebuilds this view, and raising on appear popped a closed Settings up.
        .onAppear {
            if let t = Self.pendingTab {
                Self.pendingTab = nil
                tab = t
            }
        }
        .onChange(of: search) { _, _ in
            if let first = tabs.first, !tabs.contains(tab) { go(first) }
        }
        .onReceive(NotificationCenter.default.publisher(for: Self.showTab)) { note in
            Self.pendingTab = nil
            if let raw = note.object as? String, let t = Tab(rawValue: raw) { go(t) }
        }
    }

    private var sidebar: some View {
        VStack(alignment: .leading, spacing: 2) {
            Spacer().frame(height: 40) // the window buttons sit here
            // Raycast's large rounded search field.
            // Focused, it deepens like Raycast's: a darker fill and a
            // darker magnifier, eased in.
            HStack(spacing: 8) {
                Image(systemName: Icons.search)
                    .font(.system(size: 14, weight: .medium))
                    .foregroundStyle(searchFocused ? .primary : .secondary)
                TextField(L.t("Search settings…", "搜索设置…"), text: $search)
                    .textFieldStyle(.plain)
                    .font(.system(size: 14))
                    .focused($searchFocused)
                if !search.isEmpty {
                    Button { search = "" } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.system(size: 13))
                            .foregroundStyle(.tertiary)
                    }
                    .buttonStyle(PressStyle())
                    .focusable(false)
                    .tip(L.t("Clear", "清空"))
                }
            }
            .padding(.horizontal, 12)
            .frame(height: 36)
            .background(
                Capsule().fill(Color.primary.opacity(searchFocused
                    ? (scheme == .dark ? 0.15 : 0.11)
                    : (scheme == .dark ? 0.08 : 0.06)))
            )
            .contentShape(Capsule())
            .onTapGesture { searchFocused = true }
            // The whole capsule is the field: the text cursor all over it.
            .cursor(.iBeam)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: searchFocused)
            .padding(.bottom, 10)
            if tabs.isEmpty {
                VStack(spacing: 8) {
                    Image(systemName: Icons.search)
                        .font(.system(size: 18, weight: .regular))
                        .foregroundStyle(.tertiary)
                    Text(L.t("No matching settings", "没有匹配的设置"))
                        .font(.system(size: 12.5))
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                }
                .frame(maxWidth: .infinity)
                .padding(.top, 36)
                .padding(.horizontal, 12)
            } else {
                ForEach(tabs, id: \.self) { t in
                    if t.startsGroup, search.isEmpty {
                        Rectangle().fill(Color.primary.opacity(0.07)).frame(height: 1)
                            .padding(.horizontal, 8).padding(.vertical, 6)
                    }
                    SidebarItem(
                        tab: t,
                        selected: t == tab,
                        badge: t == .permissions && PermissionCenter.shared.attention(
                            terminals: model.terminals,
                            mode: model.mossDesk.status?.mode ?? .steward,
                            documentsAccess: model.mossDesk.status?.tccDocumentsAccess
                        ) > 0
                    ) { go(t) }
                }
            }
            Spacer()
        }
        .padding(.horizontal, 10)
        .padding(.bottom, 10)
        .frame(maxHeight: .infinity)
        .glassPanel(cornerRadius: Theme.Radius.rail)
    }
}

/// A sidebar entry: a plain symbol and the section's name, the way Finder's sidebar does it.
struct SidebarItem: View {
    let tab: SettingsView.Tab
    let selected: Bool
    /// Something here needs you (a permission switched off).
    var badge = false
    let action: () -> Void
    @State private var hovering = false
    @Environment(\.colorScheme) private var scheme
    /// Spelled out per scheme: on the glass sidebar the semantic colours
    /// went through vibrancy and came out near-invisible.
    private var ink: Color { scheme == .dark ? .white : .black }

    var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                Group {
                    if tab == .slack {
                        BrandGlyphMark(glyph: .slack, size: 15)
                    } else {
                        Image(systemName: tab.icon)
                            .font(.system(size: 14, weight: .regular))
                    }
                }
                .foregroundStyle(ink.opacity(selected ? 0.9 : 0.55))
                .frame(width: 22, height: 22)
                Text(tab.title).font(.system(size: 14)).foregroundStyle(ink.opacity(selected ? 1 : 0.85))
                Spacer(minLength: 0)
                if badge {
                    Circle().fill(Theme.amber).frame(width: 7, height: 7)
                        .padding(.trailing, 4)
                        .accessibilityLabel(L.t("Needs you", "需要处理"))
                }
            }
            .padding(.horizontal, 6)
            .frame(height: 36)
            .background(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .fill(Color.primary.opacity(selected ? 0.08 : (hovering ? 0.04 : 0)))
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(PressStyle())
        .delayedHover { inside in withAnimation(.easeOut(duration: 0.12)) { hovering = inside } }
    }
}

/// Back and forward through the sections you visited, in one glass capsule.
struct NavCapsule: View {
    let canGoBack: Bool
    let canGoForward: Bool
    let goBack: () -> Void
    let goForward: () -> Void

    var body: some View {
        HStack(spacing: 0) {
            arrow("chevron.left", enabled: canGoBack, action: goBack)
                .tip(L.t("Back  ⌘[", "后退  ⌘["))
            Rectangle().fill(Color.primary.opacity(0.12)).frame(width: 1, height: 16)
            arrow("chevron.right", enabled: canGoForward, action: goForward)
                .tip(L.t("Forward  ⌘]", "前进  ⌘]"))
        }
        .frame(height: 32)
        .glassPanel(cornerRadius: 16)
    }

    private func arrow(_ symbol: String, enabled: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(enabled ? .primary : .tertiary)
                .frame(width: 34, height: 32)
                .contentShape(Rectangle())
        }
        .buttonStyle(PressStyle())
        .disabled(!enabled)
    }
}

extension View {
    /// Liquid Glass on macOS 26 and later (what Raycast's sidebar uses);
    /// frosted material before that.
    @ViewBuilder func glassPanel(cornerRadius: CGFloat) -> some View {
        if #available(macOS 26.0, *) {
            self.glassEffect(.regular, in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
        } else {
            self.background(.thinMaterial, in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
        }
    }
}

/// A coloured rounded square with a white symbol, like System Settings.
struct IconTile: View {
    let symbol: String
    let colors: [Color]
    var size: CGFloat = 20

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: size * 0.27, style: .continuous)
                .fill(LinearGradient(colors: colors, startPoint: .top, endPoint: .bottom))
            Image(systemName: symbol)
                .font(.system(size: size * 0.52, weight: .semibold))
                .foregroundStyle(.white)
        }
        .frame(width: size, height: size)
    }
}

/// A group of rows: Raycast's 2.5% tint, no border, 12 pt corners, with an
/// optional title above (32 pt tall, inset 12 pt).
struct SettingsCard<Content: View>: View {
    var title: String?
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if let title {
                Text(title)
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(.secondary)
                    .frame(minHeight: 30, alignment: .center)
                    .padding(.leading, 12)
            }
            VStack(spacing: 0) {
                content()
            }
            .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(Color.primary.opacity(0.025)))
        }
    }
}

/// One row: title and description on the left, control on the right; at
/// least 46 pt tall with 12 pt padding, a 5% hairline inset 12 pt below.
struct CardRow<Control: View>: View {
    let title: String
    var detail: String?
    var divider = true
    @ViewBuilder let control: () -> Control

    var body: some View {
        VStack(spacing: 0) {
            HStack(alignment: .center, spacing: 12) {
                VStack(alignment: .leading, spacing: 3) {
                    Text(title).font(.system(size: 14))
                    if let detail, !detail.isEmpty {
                        Text(detail)
                            .font(.system(size: 12))
                            .foregroundStyle(Theme.caption)
                            .fixedSize(horizontal: false, vertical: true)
                    }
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
}

/// A filled text field, Raycast's style rather than the bezelled default.
struct FilledField: View {
    let placeholder: String
    @Binding var text: String
    var monospaced = false
    /// Take the keyboard as soon as it appears (the panel's forms).
    var autofocus = false
    /// The form's one field: taller, larger type, text selected on arrival
    /// so typing replaces it.
    var large = false
    /// Outline colour for a value that needs a second look (a taken name).
    var tint: Color?
    var onSubmit: () -> Void = {}
    @FocusState private var focused: Bool
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        TextField(placeholder, text: $text)
            .textFieldStyle(.plain)
            .font(.system(size: large ? 14 : 12, design: monospaced ? .monospaced : .default))
            .focused($focused)
            .onSubmit(onSubmit)
            .padding(.horizontal, large ? 12 : 10)
            .frame(height: large ? 36 : 28)
            .background(RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous).fill(Theme.selection(scheme).opacity(0.8)))
            .overlay(
                RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous)
                    .strokeBorder(tint?.opacity(0.8) ?? (focused ? Theme.brand.opacity(0.7) : Theme.hairline(scheme)),
                                  lineWidth: focused || tint != nil ? 1.5 : 1)
            )
            .animation(.easeOut(duration: 0.12), value: focused)
            .onAppear {
                guard autofocus else { return }
                // A moment later: on appearing the field isn't in the window
                // yet (the form is still fading in), so focus set now is lost.
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { focused = true }
                if large {
                    DispatchQueue.main.async { NSApp.sendAction(#selector(NSResponder.selectAll(_:)), to: nil, from: nil) }
                }
            }
            // The panel getting the keyboard back (after a dropdown or the
            // folder picker) hands it to the form's field again.
            .onReceive(NotificationCenter.default.publisher(for: NSWindow.didBecomeKeyNotification)) { note in
                if autofocus, note.object is KeyPanel { focused = true }
            }
    }
}

/// A small rounded button with hover and press feedback.
struct SoftButton: View {
    let title: String
    let icon: String
    var prominent = false
    /// Its key, shown as a small keycap after the title (Raycast's action bar).
    var shortcut: String?
    let action: () -> Void
    @State private var hovering = false
    @Environment(\.colorScheme) private var scheme
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var lit: Bool { hovering && isEnabled }

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Image(systemName: icon).font(.system(size: 11, weight: .medium))
                Text(title).font(.system(size: Theme.FontSize.caption, weight: .medium)).lineLimit(1).fixedSize()
                if let shortcut {
                    Text(shortcut)
                        .font(.system(size: Theme.FontSize.badge, weight: .medium))
                        .foregroundStyle(prominent ? Color.white.opacity(0.85) : Color.secondary)
                        .lineLimit(1)
                        .fixedSize()
                        .padding(.horizontal, 4)
                        .frame(minWidth: 18, minHeight: 16)
                        .background(RoundedRectangle(cornerRadius: 4, style: .continuous)
                            .fill(prominent ? Color.white.opacity(0.2) : Color.primary.opacity(0.07)))
                        .padding(.leading, 1)
                }
            }
            .foregroundStyle(prominent ? Color.white : Color.primary)
            .padding(.horizontal, 11)
            .frame(height: 28)
            .background(
                RoundedRectangle(cornerRadius: Theme.Radius.md, style: .continuous)
                    .fill(prominent
                          ? Theme.brand.opacity(lit ? 0.9 : 1)
                          : Theme.selection(scheme).opacity(lit ? 1.6 : 1))
            )
            .overlay(RoundedRectangle(cornerRadius: Theme.Radius.md, style: .continuous).strokeBorder(prominent ? .clear : Theme.hairline(scheme)))
            .contentShape(Rectangle())
        }
        .buttonStyle(PressStyle())
        .opacity(isEnabled ? 1 : 0.45)
        .delayedHover { inside in
            if reduceMotion {
                hovering = inside && isEnabled
            } else {
                withAnimation(.easeOut(duration: 0.12)) { hovering = inside && isEnabled }
            }
        }
        .onChange(of: isEnabled) { _, enabled in if !enabled { hovering = false } }
    }
}

/// General: starting up, the language, how new sessions start, and where they open.
struct GeneralSettings: View {
    @Bindable var model: AppModel
    var skillsDemo: ToolkitSkillStatus?

    @State private var openAtLogin = LoginItem.isEnabled
    @State private var loginError: String?
    /// A change is on its way to the system: the switch waits for it.
    @State private var loginBusy = false
    @State private var language = LanguageState.shared.choice.rawValue
    @State private var languageError: String?
    @State private var appearance = AppearanceChoice.load().rawValue
    /// `claude.permission_mode` as last read or saved (bypass until read).
    @State private var permissionMode = PermissionMode.bypass
    @State private var bypass = true
    @State private var bypassError: String?
    @State private var defaultAgentError: String?
    @State private var defaultEffortError: String?

    var body: some View {
        SettingsCard(title: L.t("Startup", "启动")) {
            CardRow(
                title: L.t("Open at login", "开机自动打开"),
                detail: loginError,
                divider: false
            ) {
                Toggle("", isOn: $openAtLogin)
                    .toggleStyle(.switch)
                    .cursor(.pointingHand)
                    .labelsHidden()
                    .controlSize(.small)
                    .disabled(loginBusy)
                    .onChange(of: openAtLogin) { _, on in setOpenAtLogin(on) }
            }
        }
        .task { openAtLogin = await LoginItem.refresh() }
        SettingsCard(title: L.t("Interface", "外观与语言")) {
            CardRow(
                title: L.t("Language", "语言"),
                detail: languageError,
                divider: true
            ) {
                SlidingPicker(selection: $language, options: [
                    (LangChoice.auto.rawValue, L.t("System", "跟随系统")),
                    (LangChoice.zh.rawValue, "中文"),
                    (LangChoice.en.rawValue, "English"),
                ])
                .onChange(of: language) { _, new in setLanguage(new) }
            }
            CardRow(
                title: L.t("Appearance", "外观"),
                detail: nil,
                divider: false
            ) {
                SlidingPicker(selection: $appearance, options: [
                    (AppearanceChoice.system.rawValue, L.t("System", "跟随系统")),
                    (AppearanceChoice.light.rawValue, L.t("Light", "浅色")),
                    (AppearanceChoice.dark.rawValue, L.t("Dark", "深色")),
                ])
                .onChange(of: appearance) { _, new in
                    AppAppearance.choose(AppearanceChoice(rawValue: new) ?? .system)
                }
            }
        }
        SettingsCard(title: L.t("New Sessions", "新会话")) {
            CardRow(
                title: L.t("Default agent", "新会话默认用"),
                detail: defaultAgentError,
                divider: true
            ) {
                AgentSlidingSwitch(
                    selection: Binding(
                        get: { model.defaultAgent },
                        set: { setDefaultAgent($0) }
                    ),
                    style: .compact
                )
            }
            CardRow(
                title: L.t("Reasoning effort", "默认推理强度"),
                detail: defaultEffortError,
                divider: true
            ) {
                SlidingPicker(
                    selection: Binding(
                        get: { model.defaultEffort.rawValue },
                        set: { setDefaultEffort(SessionEffort(rawValue: $0) ?? .medium) }
                    ),
                    options: SessionEffort.allCases.map { ($0.rawValue, $0.label()) }
                )
            }
            CardRow(
                title: L.t("Let it work on its own", "直接放手干"),
                detail: bypassError ?? L.t("Skips per-action permission prompts.",
                                           "免逐条确认权限。"),
                divider: true
            ) {
                Toggle("", isOn: $bypass)
                    .toggleStyle(.switch)
                    .cursor(.pointingHand)
                    .labelsHidden()
                    .controlSize(.small)
                    .onChange(of: bypass) { _, on in setBypass(on) }
            }
            ToolkitSkillRow(model: model, demo: skillsDemo)
        }
        .task {
            await loadPermissionMode()
            await model.loadDefaultAgent()
            await model.loadDefaultEffort()
        }
        SettingsCard(title: L.t("Workspace", "工作区")) {
            WorkspaceRow(model: model)
        }
        TerminalSettings(prefs: model.terminals)
    }

    private func setDefaultAgent(_ next: AgentKind) {
        let previous = model.defaultAgent
        guard next != previous else { return }
        model.defaultAgent = next
        Task {
            do {
                try await model.saveDefaultAgent(next)
                defaultAgentError = nil
            } catch {
                model.defaultAgent = previous
                defaultAgentError = L.t("Couldn't save it: \(error)", "没存上：\(error)")
            }
        }
    }

    private func setDefaultEffort(_ next: SessionEffort) {
        let previous = model.defaultEffort
        guard next != previous else { return }
        model.defaultEffort = next
        Task {
            do {
                try await model.saveDefaultEffort(next)
                defaultEffortError = nil
            } catch {
                model.defaultEffort = previous
                defaultEffortError = L.t("Couldn't save it: \(error)", "没存上：\(error)")
            }
        }
    }

    private func loadPermissionMode() async {
        guard let mode = try? await model.client?.permissionMode() else { return }
        permissionMode = mode
        bypass = mode.isBypass
    }

    private func setBypass(_ on: Bool) {
        let mode = PermissionMode(bypass: on)
        guard mode != permissionMode else { return }
        Task {
            do {
                guard let client = model.client else { throw MossClient.Failure.command(L.t("cc-moss not found", "没找到 cc-moss")) }
                try await client.setPermissionMode(mode)
                permissionMode = mode
                bypassError = nil
            } catch {
                bypass = permissionMode.isBypass
                bypassError = L.t("Couldn't save it: \(error)", "没存上：\(error)")
            }
        }
    }

    private func setLanguage(_ raw: String) {
        let choice = LangChoice(config: raw)
        guard choice != LanguageState.shared.choice else { return }
        Task {
            do {
                try await LanguageState.shared.choose(choice, client: model.client)
                languageError = nil
            } catch {
                language = LanguageState.shared.choice.rawValue
                languageError = L.t("Couldn't save it: \(error)", "没存上：\(error)")
            }
        }
    }

    private func setOpenAtLogin(_ on: Bool) {
        // The answer from `refresh` lands here too: only a change is applied.
        guard on != LoginItem.isEnabled, !loginBusy else { return }
        loginBusy = true
        Task {
            do {
                try await LoginItem.set(on)
                loginError = nil
            } catch is LoginItem.Stalled {
                loginError = L.t("The system didn't answer. Try again in a moment.", "系统没回应，稍后再试")
            } catch {
                loginError = L.t("Couldn't change it: \(error.localizedDescription)", "没改成：\(error.localizedDescription)")
            }
            // The switch says what's true now, whatever was asked.
            openAtLogin = LoginItem.isEnabled
            loginBusy = false
        }
    }
}

/// Settings › General › New Sessions: built-in assistant skill sync state and one-click update.
private struct ToolkitSkillRow: View {
    let model: AppModel
    var demo: ToolkitSkillStatus?

    @State private var liveStatus: ToolkitSkillStatus?
    @State private var updating = false
    @State private var updateError: String?
    @State private var updateErrorDetail: String?
    @State private var updateTask: Task<Void, Never>?
    @Environment(\.colorScheme) private var scheme

    private var shown: ToolkitSkillStatus? { demo ?? liveStatus }

    var body: some View {
        CardRow(
            title: ToolkitSkillStatus.rowTitle(),
            detail: updateError,
            divider: false
        ) {
            control
        }
        .tip(updateErrorDetail ?? "")
        .task(id: model.cliPath) {
            guard demo == nil else { return }
            await refresh()
        }
        .onChange(of: model.cliPath) { _, _ in
            cancelUpdate()
        }
        .onDisappear {
            cancelUpdate()
        }
    }

    @ViewBuilder private var control: some View {
        if let status = shown {
            switch status {
            case .current:
                statusBadge(symbol: "checkmark.circle.fill", tint: Theme.okText(scheme), text: status.statusText())
            case .needsUpdate:
                HStack(spacing: 10) {
                    statusBadge(
                        symbol: "exclamationmark.triangle.fill",
                        tint: Theme.amberText(scheme),
                        text: status.statusText(),
                        textTint: Theme.amberText(scheme)
                    )
                    if updating {
                        ProgressView().controlSize(.small)
                    } else {
                        let frozen = demo == nil && model.interactionFrozen
                        let hint = demo == nil ? (model.networkFreezeHint ?? "") : ""
                        SoftButton(title: ToolkitSkillStatus.updateButtonTitle(), icon: Icons.update, prominent: true) {
                            update()
                        }
                        .disabled((model.client == nil && demo == nil) || frozen)
                        .opacity(frozen ? 0.5 : 1)
                        .tip(hint)
                    }
                }
            case .custom:
                statusBadge(symbol: "person.crop.circle", tint: .secondary, text: status.statusText())
            case .notApplicable, .unavailable:
                statusBadge(symbol: "circle.dashed", tint: .secondary, text: status.statusText())
            }
        } else {
            ProgressView().controlSize(.small)
        }
    }

    private func statusBadge(symbol: String, tint: Color, text: String, textTint: Color = .secondary) -> some View {
        HStack(spacing: 4) {
            Image(systemName: symbol)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(tint)
            Text(text)
                .font(.system(size: 12))
                .foregroundStyle(textTint)
        }
        .lineLimit(1)
        .fixedSize()
        .accessibilityElement(children: .combine)
    }

    private func cancelUpdate() {
        updateTask?.cancel()
        updateTask = nil
        updating = false
    }

    private func refresh() async {
        updateError = nil
        updateErrorDetail = nil
        let expectedPath = model.cliPath
        guard let client = model.client else {
            liveStatus = .unavailable
            return
        }
        let fresh = await client.toolkitSkillStatus()
        guard !Task.isCancelled, model.cliPath == expectedPath else { return }
        liveStatus = fresh
    }

    private func update() {
        guard demo == nil, !updating, let client = model.client else { return }
        let expectedPath = model.cliPath
        updating = true
        updateError = nil
        updateErrorDetail = nil
        updateTask?.cancel()
        updateTask = Task {
            defer {
                if !Task.isCancelled && model.cliPath == expectedPath {
                    updating = false
                    updateTask = nil
                }
            }
            do {
                try await client.updateToolkitSkills()
                guard !Task.isCancelled, model.cliPath == expectedPath else { return }
                updateError = nil
                updateErrorDetail = nil
                let fresh = await client.toolkitSkillStatus()
                guard !Task.isCancelled, model.cliPath == expectedPath else { return }
                liveStatus = fresh
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled, model.cliPath == expectedPath else { return }
                updateError = ToolkitSkillStatus.updateErrorSummary(for: error)
                updateErrorDetail = AppModel.describe(error)
            }
        }
    }
}

/// Where the cc-moss program is: found in the usual places, or chosen.
struct ProgramRow: View {
    @Bindable var model: AppModel

    var body: some View {
        CardRow(
            title: L.t("cc-moss in Terminal", "终端里的 cc-moss"),
            detail: model.cliPath != nil
                ? L.t("Type cc-moss in any terminal to use it there.", "在终端里输入 cc-moss 也能用。")
                : L.t("Not found. Choose its location.", "还没找到，点击「选择…」指定。"),
            divider: false
        ) {
            HStack(spacing: 8) {
                if let cliPath = model.cliPath {
                    SoftButton(title: L.t("Show in Finder", "在访达中显示"), icon: "folder") {
                        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: cliPath)])
                    }
                    .tip(Grouping.tilde(cliPath, home: NSHomeDirectory()))
                }
                if UserDefaults.standard.string(forKey: "cliPath") != nil {
                    SoftButton(title: L.t("Automatic", "自动"), icon: "arrow.uturn.backward") { set(nil) }
                        .tip(L.t("Find it in the usual places again", "重新在常见位置自动找"))
                }
                SoftButton(title: L.t("Choose…", "选择…"), icon: Icons.choose) { choose() }
            }
        }
        .tip(model.cliPath.map { Grouping.tilde($0, home: NSHomeDirectory()) } ?? L.t("Not found", "没找到"))
    }

    private func set(_ path: String?) {
        if let path {
            UserDefaults.standard.set(path, forKey: "cliPath")
        } else {
            UserDefaults.standard.removeObject(forKey: "cliPath")
        }
        model.relocate()
    }

    private func choose() {
        FilePicker.choose(.program, from: NSApp.keyWindow, startingAt: model.cliPath.map { ($0 as NSString).deletingLastPathComponent },
                          message: L.t("Choose the cc-moss program", "选择 cc-moss 程序"),
                          prompt: L.t("Choose", "选择")) { set($0) }
    }
}

/// The app icon, drawn: the Continuum mark on the dark tile of docs/assets/icon.svg.
struct AppIconTile: View {
    var size: CGFloat = 96
    var animated: Bool = true
    @State private var start = Date()
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: size * 0.225, style: .continuous)
                .fill(LinearGradient(colors: [Color(red: 0.15, green: 0.16, blue: 0.18),
                                              Color(red: 0.07, green: 0.07, blue: 0.09)],
                                     startPoint: .top, endPoint: .bottom))
                .overlay(
                    RoundedRectangle(cornerRadius: size * 0.225, style: .continuous)
                        .strokeBorder(Color.white.opacity(0.08))
                )
                .shadow(color: .black.opacity(0.25), radius: 10, y: 4)
            if animated && !reduceMotion {
                TimelineView(.animation(minimumInterval: 1.0 / 30.0)) { context in
                    Continuum(phase: (context.date.timeIntervalSince(start) / 3).truncatingRemainder(dividingBy: 1))
                        .stroke(style: StrokeStyle(lineWidth: size * 0.07, lineCap: .round, lineJoin: .round))
                        .foregroundStyle(Theme.brand)
                        .frame(width: size * 0.75, height: size * 0.75)
                }
            } else {
                Continuum(phase: 0.25)
                    .stroke(style: StrokeStyle(lineWidth: size * 0.07, lineCap: .round, lineJoin: .round))
                    .foregroundStyle(Theme.brand)
                    .frame(width: size * 0.75, height: size * 0.75)
            }
        }
        .frame(width: size, height: size)
    }
}

/// About: who cc-moss is, whether it is current, and where to learn more.
struct AboutSettings: View {
    @Bindable var model: AppModel
    @State private var cliVersion: String?
    @State private var update: UpdateState = .idle
    @State private var problem: String?
    @State private var aligning = false
    @State private var debugStatus: DebugStatus?
    @State private var debugBusy = false
    @State private var debugMessage: String?
    @State private var exportMessage: String?
    @State private var exportingDiagnostics = false

    enum UpdateState: Equatable {
        case idle, checking
        case current(String)
        case available(UpdateInfo)
        case failed(String)
    }

    init(model: AppModel) {
        self.model = model
        _debugStatus = State(initialValue: model.settingsCache.debugStatus)
    }

    var body: some View {
        VStack(spacing: 22) {
            hero
            SettingsCard(title: L.t("Software Update", "软件更新")) {
                if let cli = cliVersion {
                    versionAlignRow(cli: cli)
                }
                CardRow(title: updateTitle, detail: updateDetail) {
                    updateControl
                }
                ProgramRow(model: model)
            }
            SettingsCard(title: L.t("Diagnostics", "诊断与改进")) {
                CardRow(title: L.t("Debug diagnostics", "协助改进与诊断记录"),
                        detail: debugDetail,
                        divider: true) {
                    Toggle("", isOn: Binding(
                        get: { debugStatus?.enabled ?? false },
                        set: { toggleDebug($0) }
                    ))
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .cursor(.pointingHand)
                    .controlSize(.small)
                    .disabled(model.client == nil || debugBusy)
                }
                .tip(L.t("Logs are stored in ~/Library/Logs/cc-moss", "诊断日志存于 ~/Library/Logs/cc-moss"))

                CardRow(title: L.t("Export diagnostics", "导出诊断包"),
                        detail: exportMessage ?? L.t("Bundles redacted logs for troubleshooting.", "打包脱敏日志，方便排查问题。"),
                        divider: false) {
                    SoftButton(
                        title: exportingDiagnostics ? L.t("Exporting…", "正在导出…") : L.t("Export…", "导出…"),
                        icon: "archivebox"
                    ) {
                        exportDiagnostics()
                    }
                    .disabled(exportingDiagnostics)
                }
            }
            SettingsCard(title: L.t("Help", "帮助")) {
                LinkRow(icon: "book", title: L.t("User Guide", "使用手册"),
                        url: L.t("https://github.com/larrykoo711/cc-moss/blob/main/docs/guide.en.md",
                                 "https://github.com/larrykoo711/cc-moss/blob/main/docs/guide.md"))
                LinkRow(icon: "doc.text", title: L.t("Release Notes", "更新记录"),
                        url: "https://github.com/larrykoo711/cc-moss/blob/main/CHANGELOG.md")
                LinkRow(icon: "exclamationmark.bubble", title: L.t("Report a Problem", "报告问题"),
                        url: "https://github.com/larrykoo711/cc-moss/issues/new/choose")
                LinkRow(icon: "sparkles", title: L.t("Show the Welcome Again", "再看一遍欢迎引导"), divider: false) {
                    WelcomeWindow.show(model: model)
                }
            }
        }
        .task(id: model.cliPath) {
            async let ver = try? model.client?.version()
            async let dbg = try? model.client?.debugStatus()
            cliVersion = await ver
            if let fresh = await dbg {
                debugStatus = fresh
                model.settingsCache.debugStatus = fresh
            }
        }
    }

    // MARK: Diagnostics

    private var debugDetail: String {
        if let debugMessage { return debugMessage }
        if let status = debugStatus, status.enabled {
            let rem = status.formattedRemaining()
            if status.remainingSecs != nil {
                return L.t(
                    "Active (\(rem) left). Redacted logs stay on this Mac.",
                    "已开启（剩余 \(rem)），脱敏日志仅保存在本机。"
                )
            }
            return L.t(
                "Active. Redacted logs stay on this Mac.",
                "已开启，脱敏日志仅保存在本机。"
            )
        }
        return L.t(
            "Record redacted local traces to troubleshoot issues. Turns off after 7 days.",
            "在本地记录脱敏事件以协助排障，7 天后自动关闭。"
        )
    }

    private func toggleDebug(_ enable: Bool) {
        guard let client = model.client, !debugBusy else { return }
        debugBusy = true
        debugMessage = nil
        Task {
            do {
                let updated = enable
                    ? try await client.enableDebugMode(ttl: .days7, includeSnippets: false)
                    : try await client.disableDebugMode()
                debugStatus = updated
                model.settingsCache.debugStatus = updated
            } catch {
                debugMessage = L.t("Couldn't update: \(AppModel.describe(error))",
                                   "更新失败：\(AppModel.describe(error))")
            }
            debugBusy = false
        }
    }

    private func exportDiagnostics() {
        guard !exportingDiagnostics else { return }
        exportingDiagnostics = true
        exportMessage = nil
        Task {
            switch await model.exportDiagnosticsBundle() {
            case .success(let res):
                exportMessage = L.t(
                    "Saved \(res.filename) (\(res.formattedBytes)) and revealed in Finder.",
                    "已导出 \(res.filename)（\(res.formattedBytes)），已在访达中定位。"
                )
                if let fresh = try? await model.client?.debugStatus() {
                    debugStatus = fresh
                    model.settingsCache.debugStatus = fresh
                }
            case .failure(let error):
                exportMessage = L.t(
                    "Export failed: \(AppModel.describe(error))",
                    "导出失败：\(AppModel.describe(error))"
                )
            }
            exportingDiagnostics = false
        }
    }

    // MARK: Hero

    private var hero: some View {
        HStack(spacing: 18) {
            AppIconTile(size: 88)
            VStack(alignment: .leading, spacing: 6) {
                Text("cc-moss")
                    .font(.system(size: 26, weight: .semibold))
                Text(L.t("Recoverable Claude Code and Antigravity sessions.",
                         "崩溃也不怕，可恢复的 Claude Code 与 Antigravity 会话。"))
                    .font(.system(size: 13))
                    .foregroundStyle(.secondary)
                HStack(spacing: 6) {
                    VersionChip(label: "App", value: model.version)
                    VersionChip(label: L.t("Terminal Engine", "终端组件"), value: cliVersion ?? "—")
                    LicenseChip()
                }
                .padding(.top, 2)
                HStack(spacing: 14) {
                    HeroLink(title: "cc-moss.larrykoo.com", url: "https://cc-moss.larrykoo.com") {
                        Image(systemName: "globe").font(.system(size: 11, weight: .medium))
                    }
                    HeroLink(title: "GitHub", url: "https://github.com/larrykoo711/cc-moss") {
                        GitHubMark().frame(width: 12, height: 12)
                    }
                }
                .padding(.top, 4)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12)
        // Room for the icon's shadow inside the scroll area, which clips.
        .padding(.top, 16)
        .padding(.bottom, 4)
    }

    // MARK: Versions

    /// When the app and the command differ, a dedicated row inside Software Update
    /// brings the older one up to date (A12): `cc-moss update` or `cc-moss install`.
    @ViewBuilder private func versionAlignRow(cli: String) -> some View {
        switch VersionMatch.of(app: model.version, cli: cli) {
        case .cliOlder:
            CardRow(
                title: L.t("Terminal tool is older than the app", "终端组件比 App 旧"),
                detail: L.t("App \(model.version) · Terminal \(cli)",
                            "App \(model.version) · 终端组件 \(cli)")
            ) {
                SoftButton(title: aligning ? L.t("Updating…", "正在升级…") : L.t("Update Terminal Tool", "升级终端组件"),
                           icon: "exclamationmark.triangle.fill", prominent: true) { align(.cliOlder) }
                    .disabled(aligning || model.interactionFrozen)
                    .opacity(model.interactionFrozen ? 0.5 : 1)
                    .tip(model.networkFreezeHint ?? "")
            }
        case .appOlder:
            CardRow(
                title: L.t("App is older than the terminal tool", "App 比终端组件旧"),
                detail: L.t("Terminal \(cli) · App \(model.version)",
                            "终端组件 \(cli) · App \(model.version)")
            ) {
                SoftButton(title: aligning ? L.t("Updating…", "正在更新…") : L.t("Update App", "更新 App"),
                           icon: "exclamationmark.triangle.fill", prominent: true) { align(.appOlder) }
                    .disabled(aligning || model.interactionFrozen)
                    .opacity(model.interactionFrozen ? 0.5 : 1)
                    .tip(model.networkFreezeHint ?? "")
            }
        case .same, .unknown:
            EmptyView()
        }
    }

    private func align(_ match: VersionMatch) {
        guard let client = model.client, !aligning else { return }
        aligning = true
        Task {
            do {
                if match == .cliOlder { try await client.updateCLI() } else { try await client.installApp() }
                problem = nil
            } catch {
                problem = L.t("Didn't finish: \(error)", "没弄完：\(error)")
            }
            aligning = false
            cliVersion = try? await client.version()
        }
    }

    // MARK: Update

    private var updateTitle: String {
        switch update {
        case .idle: L.t("Software updates", "检查更新")
        case .checking: L.t("Checking…", "正在检查…")
        case .current: L.t("Up to date", "已是最新版本")
        case .available(let info): L.t("cc-moss \(info.latest) is available", "新版本 \(info.latest) 可用")
        case .failed: L.t("Couldn't check", "检查失败")
        }
    }

    private var updateDetail: String? {
        if let problem { return problem }
        switch update {
        case .idle: return L.t("Checks automatically every 6 hours.", "每 6 小时自动检查一次。")
        case .checking: return nil
        case .current(let v): return L.t("Version \(v)", "当前版本 \(v)")
        case .available(let info):
            return L.t("Current: \(info.current). Updates in Terminal.",
                       "当前 \(info.current)，将在终端里更新。")
        case .failed(let why): return why
        }
    }

    @ViewBuilder private var updateControl: some View {
        switch update {
        case .checking:
            ProgressView().controlSize(.small)
        case .available(let info):
            HStack(spacing: 8) {
                if let notes = info.notes, let url = URL(string: notes) {
                    SoftButton(title: L.t("What's New", "更新了什么"), icon: "sparkles") { NSWorkspace.shared.open(url) }
                }
                SoftButton(title: L.t("Update in Terminal", "在终端里升级"), icon: Icons.update, prominent: true) {
                    runUpdate()
                }
                .disabled(model.interactionFrozen)
                .opacity(model.interactionFrozen ? 0.5 : 1)
                .tip(model.networkFreezeHint ?? "")
            }
        default:
            SoftButton(title: L.t("Check Now", "立即检查"), icon: Icons.refresh) { Task { await check() } }
                .disabled(model.client == nil || model.interactionFrozen)
                .opacity(model.interactionFrozen ? 0.5 : 1)
                .tip(model.networkFreezeHint ?? "")
        }
    }

    private func check() async {
        guard let client = model.client else { return }
        problem = nil
        update = .checking
        do {
            let info = try await client.updateInfo()
            update = info.available ? .available(info) : .current(info.current)
        } catch MossClient.Failure.command(let message) {
            update = .failed(message)
        } catch {
            update = .failed(L.t("Couldn't reach GitHub. Try again in a moment.", "连不上 GitHub，过会儿再试。"))
        }
    }

    private func runUpdate() {
        guard let cli = model.cliPath else { return }
        let command = LaunchPlan.cliCommand(cli: cli, ["update"])
        let terminal = model.terminals.current
        Task {
            if let failure = await Opener.run(command: command, in: terminal) {
                model.copy(failure.command)
                problem = L.t("Couldn't open \(failure.terminalName). The command is on your clipboard: paste it in a terminal.",
                              "没能打开\(failure.terminalName)。命令已经复制好了，贴到终端里运行就行。")
            }
        }
    }
}

/// `App 0.1.1`: one version in a small capsule.
struct VersionChip: View {
    let label: String
    let value: String

    var body: some View {
        HStack(spacing: 4) {
            Text(label).foregroundStyle(.secondary)
            Text(value).fontWeight(.semibold).monospacedDigit()
        }
        .font(.system(size: Theme.FontSize.caption))
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(Capsule().fill(Color.primary.opacity(0.06)))
    }
}

/// A link under the name in About: an icon and words, brand-coloured on hover.
struct HeroLink<Icon: View>: View {
    let title: String
    let url: String
    @ViewBuilder let icon: () -> Icon
    @State private var hovering = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Button {
            if let u = URL(string: url) { NSWorkspace.shared.open(u) }
        } label: {
            HStack(spacing: 5) {
                icon()
                Text(title).font(.system(size: Theme.FontSize.caption, weight: .medium))
            }
            .foregroundStyle(hovering ? AnyShapeStyle(Theme.brand) : AnyShapeStyle(.secondary))
            .contentShape(Rectangle())
        }
        .buttonStyle(PressStyle())
        .delayedHover { inside in
            if reduceMotion {
                hovering = inside
            } else {
                withAnimation(.easeOut(duration: 0.12)) { hovering = inside }
            }
        }
        .tip(url)
    }
}

/// GitHub's mark (SF Symbols has none), drawn from its SVG as a template
/// image so it takes the surrounding colour.
struct GitHubMark: View {
    private static let image: NSImage? = {
        let svg = """
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="#000" d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z"/></svg>
        """
        let image = NSImage(data: Data(svg.utf8))
        image?.isTemplate = true
        return image
    }()

    var body: some View {
        if let image = Self.image {
            Image(nsImage: image).resizable().scaledToFit()
        } else {
            Image(systemName: Icons.github).resizable().scaledToFit()
        }
    }
}

/// "MIT open source", next to the versions: opens the license.
struct LicenseChip: View {
    @State private var hovering = false

    var body: some View {
        Button {
            if let url = URL(string: "https://github.com/larrykoo711/cc-moss/blob/main/LICENSE") {
                NSWorkspace.shared.open(url)
            }
        } label: {
            HStack(spacing: 4) {
                Image(systemName: "checkmark.seal")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(Theme.brand)
                Text(L.t("MIT open source", "MIT 开源")).foregroundStyle(.secondary)
            }
            .font(.system(size: Theme.FontSize.caption))
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(Capsule().fill(Color.primary.opacity(hovering ? 0.10 : 0.06)))
            .contentShape(Capsule())
        }
        .buttonStyle(PressStyle())
        .delayedHover { hovering = $0 }
        .tip(L.t("cc-moss is open source under the MIT license. Not affiliated with Anthropic.",
                 "cc-moss 以 MIT 协议开源，是个人独立项目，与 Anthropic 没有关联。"))
    }
}

/// A row that opens a web page: optional icon, title, and an arrow pointing out.
struct LinkRow: View {
    var icon: String? = nil
    let title: String
    var url = ""
    var divider = true
    /// Something in the app instead of a web page (no outward arrow).
    var perform: (() -> Void)?
    @State private var hovering = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Button {
            if let perform {
                perform()
            } else if let u = URL(string: url) {
                NSWorkspace.shared.open(u)
            }
        } label: {
            VStack(spacing: 0) {
                HStack(spacing: 10) {
                    if let icon {
                        Image(systemName: icon)
                            .font(.system(size: 13))
                            .foregroundStyle(.secondary)
                            .frame(width: 20)
                    }
                    Text(title).font(.system(size: Theme.FontSize.title))
                    Spacer()
                    Image(systemName: perform == nil ? "arrow.up.right" : "chevron.right")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(hovering ? .secondary : .tertiary)
                }
                .padding(.horizontal, 12)
                .frame(minHeight: 44)
                .background(RoundedRectangle(cornerRadius: Theme.Radius.lg, style: .continuous).fill(hovering ? Color.primary.opacity(0.04) : .clear))
                if divider {
                    Rectangle().fill(Color.primary.opacity(0.05)).frame(height: 1).padding(.horizontal, 12)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(RowPressStyle())
        .delayedHover { inside in
            if reduceMotion {
                hovering = inside
            } else {
                withAnimation(.easeOut(duration: 0.12)) { hovering = inside }
            }
        }
    }
}

enum SettingsWindow {
    @MainActor private static var initializedWindows: Set<ObjectIdentifier> = []
    @MainActor private static var closeObservers: [ObjectIdentifier: NSObjectProtocol] = [:]

    /// A menu bar app is never the active app, so a window it opens lands
    /// behind whatever you were using. SwiftUI creates the window a moment
    /// after `openWindow`, so look for it a few times, then raise it.
    @MainActor static func bringToFront(attempt: Int = 0) {
        let window = NSApp.windows.first { $0.identifier?.rawValue.hasPrefix("settings") == true }
        guard let window, window.isVisible || attempt > 3 else {
            if attempt < 20 {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { bringToFront(attempt: attempt + 1) }
            }
            return
        }
        NSApp.activate(ignoringOtherApps: true)
        fitContent(of: window)
        tuckWindowButtons(in: window)
        window.makeKeyAndOrderFront(nil)
        window.orderFrontRegardless()
    }

    /// Configures full-size content, adaptive vertical resize bounds
    /// (`minHeight: 500`, initial `min(680, visible.height - 96)`,
    /// `maxHeight: visible.height - 64`), and preserves user-dragged height.
    @MainActor static func fitContent(of window: NSWindow) {
        if !window.styleMask.contains(.fullSizeContentView) {
            window.styleMask.insert(.fullSizeContentView)
        }
        if !window.styleMask.contains(.resizable) {
            window.styleMask.insert(.resizable)
        }
        window.titlebarAppearsTransparent = true
        window.titleVisibility = .hidden

        let visible = (window.screen ?? NSScreen.main)?.visibleFrame
        let bounds = PanelHeightSpec.settingsHeightBounds(visibleHeight: Double(visible?.height ?? 900))
        let width = SettingsView.size.width
        let minSize = NSSize(width: width, height: CGFloat(bounds.min))
        let maxSize = NSSize(width: width, height: CGFloat(bounds.max))
        if window.contentMinSize != minSize { window.contentMinSize = minSize }
        if window.contentMaxSize != maxSize { window.contentMaxSize = maxSize }

        let id = ObjectIdentifier(window)
        if !initializedWindows.contains(id) {
            initializedWindows.insert(id)
            closeObservers[id] = NotificationCenter.default.addObserver(
                forName: NSWindow.willCloseNotification,
                object: window,
                queue: .main
            ) { _ in
                MainActor.assumeIsolated {
                    initializedWindows.remove(id)
                    if let observer = closeObservers.removeValue(forKey: id) {
                        NotificationCenter.default.removeObserver(observer)
                    }
                }
            }
            window.setContentSize(NSSize(width: width, height: CGFloat(bounds.initial)))
            if let visible {
                var frame = window.frame
                frame.origin.x = min(max(frame.origin.x, visible.minX), visible.maxX - frame.width)
                frame.origin.y = min(max(frame.origin.y, visible.minY), visible.maxY - frame.height)
                if frame != window.frame {
                    window.setFrameOrigin(frame.origin)
                }
            }
        } else {
            let currentHeight = window.contentLayoutRect.height
            let clamped = min(maxSize.height, max(minSize.height, currentHeight))
            if abs(currentHeight - clamped) > 0.5 || abs(window.contentLayoutRect.width - width) > 0.5 {
                window.setContentSize(NSSize(width: width, height: clamped))
            }
        }
    }

    /// Move the close / minimise / zoom buttons inside the floating sidebar,
    /// as Raycast does, instead of on its rounded corner.
    /// The window buttons sit inside the sidebar the way System Settings'
    /// do: an empty unified toolbar makes the title bar tall, and macOS
    /// itself centres the buttons in it. Moving them by hand didn't last:
    /// macOS lays the title bar out again on focus, resize and appearance
    /// changes and put them back.
    @MainActor static func tuckWindowButtons(in window: NSWindow) {
        guard window.toolbar == nil else { return }
        let toolbar = NSToolbar(identifier: "cc-moss.settings")
        toolbar.showsBaselineSeparator = false
        toolbar.displayMode = .iconOnly
        window.toolbar = toolbar
        window.toolbarStyle = .unified
        window.titlebarSeparatorStyle = .none
    }
}

/// An invisible view that re-applies the settings window's chrome and vertical
/// resize bounds without overriding the user's chosen height.
struct WindowLayoutHook: NSViewRepresentable {
    func makeNSView(context: Context) -> NSView { HookView() }
    func updateNSView(_ nsView: NSView, context: Context) {}

    final class HookView: NSView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            apply()
        }

        override func layout() {
            super.layout()
            apply()
        }

        private func apply() {
            guard let window else { return }
            MainActor.assumeIsolated {
                SettingsWindow.fitContent(of: window)
                SettingsWindow.tuckWindowButtons(in: window)
            }
        }
    }
}
