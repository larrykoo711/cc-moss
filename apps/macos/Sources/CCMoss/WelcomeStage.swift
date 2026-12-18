import AppKit
import MossKit
import SwiftUI

/// The visual showcase stage for each Welcome step: combines bespoke transparent
/// 3D glass artwork (`WelcomeArtwork`), ambient studio lighting, and live
/// interactive macOS components (keycaps, menu bar notifications, Mo pet).
/// Still under Reduce Motion or off-screen screenshot rendering.
struct WelcomeStage: View {
    let step: WelcomeFlow.Step
    let dark: Bool
    /// How many times the shortcut worked on its step; each one replays.
    var hits = 0
    /// The panel's shortcut, as set.
    var shortcut: PanelShortcut = .default
    /// The terminal is connected.
    var ready = false
    /// Chosen assistant and Moss mode (for `.assistant` preview).
    var agent: AgentKind = .claude
    var mode: MossMode = .steward
    /// Screenshots: one moment, every entrance done.
    var still: Double?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var start = Date()
    @AppStorage(NewSession.workspaceKey) private var workspace = ""
    /// Control presses before this step, so only yours count.
    @State private var keysAtStart = 0
    /// When the shortcut last worked.
    @State private var hitAt: Date?
    @AppStorage(PetController.enabledKey) private var moEnabled = false
    @AppStorage(VoiceMode.key) private var voice = VoiceMode.off.rawValue
    /// When you last changed how Mo speaks up (it answers for a moment).
    @State private var voiceSaidAt: Date?

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 30.0, paused: reduceMotion || still != nil)) { context in
            let t = still ?? (reduceMotion ? 2.0 : context.date.timeIntervalSince(start))
            let sinceHit = still != nil ? (hits > 0 ? 0.6 : .infinity)
                : hitAt.map { context.date.timeIntervalSince($0) } ?? .infinity
            scene(t, sinceHit: sinceHit)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .onChange(of: hits) { _, _ in hitAt = Date() }
    }

    @ViewBuilder private func scene(_ t: Double, sinceHit: Double) -> some View {
        switch step {
        case .welcome: welcome(t)
        case .tools: tools(t)
        case .assistant: assistant(t)
        case .workspace: workspace(t)
        case .shortcut: shortcut(t, sinceHit: sinceHit)
        case .startup: startup(t)
        case .mo: mo(t)
        case .done: done(t)
        }
    }

    // MARK: - Scenes

    /// Warm 3:2 developer + Mo editorial desk vignette with peripheral floating status pills.
    private func welcome(_ t: Double) -> some View {
        ZStack {
            WelcomeTwinkleSparkles(tint: Theme.brand, t: t)
            WelcomeArtImage(
                artwork: .hero,
                maxWidth: 344,
                maxHeight: 230,
                glowColor: Theme.brand,
                glowRadius: 54,
                floatAmplitude: 4,
                t: t
            )
            chip(L.t("Busy", "在忙"), icon: "waveform", tint: Theme.brand)
                .offset(x: -236, y: -56 + sin(t * 1.2) * 3.5)
                .entrance(t, after: 0.25)
            chip(L.t("Waiting for you", "在等你"), icon: "bubble.left.fill", tint: Theme.amber)
                .offset(x: 248, y: -30 + sin(t * 1.1 + 1) * 3.5)
                .entrance(t, after: 0.45)
            chip(L.t("Auto-recovered", "断了可找回"), icon: "arrow.counterclockwise", tint: Color.green)
                .offset(x: -242, y: 48 + sin(t * 1.15 + 2) * 3.5)
                .entrance(t, after: 0.65)
        }
    }

    /// 3:2 terminal-bridge editorial vignette + live ready status pill.
    private func tools(_ t: Double) -> some View {
        let s: ColorScheme = dark ? .dark : .light
        return VStack(spacing: 18) {
            ZStack {
                WelcomeTwinkleSparkles(
                    tint: ready ? Color.green : Theme.brand,
                    t: t
                )
                .scaleEffect(0.88)
                WelcomeArtImage(
                    artwork: .tools,
                    maxWidth: 360,
                    maxHeight: 240,
                    glowColor: ready ? Color.green : Theme.brand,
                    glowRadius: 48,
                    floatAmplitude: 4,
                    t: t
                )
            }
            .frame(height: 248)

            HStack(spacing: 8) {
                Circle()
                    .fill(ready ? Color.green : Theme.brand)
                    .frame(width: 7, height: 7)
                    .shadow(color: (ready ? Color.green : Theme.brand).opacity(0.8), radius: 5)
                Text(ready
                     ? L.t("Session tracking & recovery active", "会话追踪与断线恢复已就绪")
                     : L.t("Ready to enable tracking, skills & recovery", "一键开启会话追踪、技能与断线恢复"))
                    .font(.system(size: Theme.FontSize.caption, weight: .medium))
                    .foregroundStyle(ready ? Theme.okText(s) : .secondary)
            }
            .padding(.horizontal, 14)
            .frame(height: 32)
            .background(Capsule().fill(Theme.raised(s).opacity(dark ? 0.72 : 0.92)))
            .overlay(
                Capsule().strokeBorder(
                    ready ? Color.green.opacity(0.32) : Theme.hairline(s),
                    lineWidth: 0.8
                )
            )
            .shadow(color: .black.opacity(dark ? 0.22 : 0.06), radius: 8, y: 3)
            .animation(reduceMotion ? nil : .spring(response: 0.35, dampingFraction: 0.72), value: ready)
        }
    }

    /// Chosen assistant + 3:2 editorial scene contrast between Steward (calm desk shield)
    /// and Host (Mac mini + remote mobile link), keeping the artwork completely unobstructed.
    private func assistant(_ t: Double) -> some View {
        let s: ColorScheme = dark ? .dark : .light
        let isHost = mode == .host
        return VStack(spacing: 16) {
            ZStack {
                if isHost {
                    ZStack {
                        WelcomeTwinkleSparkles(
                            tint: Theme.brand,
                            secondaryTint: Color(red: 0.54, green: 0.48, blue: 1.0),
                            t: t
                        )
                        .scaleEffect(0.88)
                        WelcomeArtImage(
                            artwork: .hostMac,
                            maxWidth: 356,
                            maxHeight: 238,
                            glowColor: Theme.brand,
                            glowRadius: 50,
                            floatAmplitude: 4,
                            t: t
                        )
                    }
                    .compositingGroup()
                    .transition(.opacity.combined(with: .scale(scale: 0.94)))
                } else {
                    ZStack {
                        WelcomeTwinkleSparkles(
                            tint: Color(red: 0.32, green: 0.58, blue: 1.0),
                            secondaryTint: Theme.brand,
                            t: t
                        )
                        .scaleEffect(0.88)
                        WelcomeArtImage(
                            artwork: .stewardShield,
                            maxWidth: 356,
                            maxHeight: 238,
                            glowColor: Color(red: 0.26, green: 0.54, blue: 1.0),
                            glowRadius: 50,
                            floatAmplitude: 4,
                            t: t
                        )
                    }
                    .compositingGroup()
                    .transition(.opacity.combined(with: .scale(scale: 0.94)))
                }
            }
            .frame(height: 246)

            VStack(spacing: 8) {
                HStack(spacing: 8) {
                    BrandTile(agent, size: 26)
                        .overlay(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .strokeBorder(Color.white.opacity(dark ? 0.18 : 0.85), lineWidth: 0.8)
                        )
                        .shadow(color: .black.opacity(dark ? 0.22 : 0.08), radius: 5, y: 2)

                    if isHost {
                        Image(systemName: "arrow.left.arrow.right")
                            .font(.system(size: 9.5, weight: .semibold))
                            .foregroundStyle(.tertiary)
                        BrandTile(.slack, size: 26)
                            .overlay(
                                RoundedRectangle(cornerRadius: 7, style: .continuous)
                                    .strokeBorder(Color.white.opacity(dark ? 0.18 : 0.85), lineWidth: 0.8)
                            )
                            .shadow(color: .black.opacity(dark ? 0.22 : 0.08), radius: 5, y: 2)
                    }

                    HStack(spacing: 5) {
                        Text(agent.displayName)
                        Text("·").opacity(0.45)
                        Text(mode.shortLabel())
                    }
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundStyle(isHost ? AnyShapeStyle(MossModeTone.hostInk(s)) : AnyShapeStyle(.primary))
                    .padding(.horizontal, 12)
                    .frame(height: 28)
                    .background(Capsule().fill(isHost ? MossModeTone.hostFill(s) : Theme.raised(s).opacity(dark ? 0.78 : 0.94)))
                    .overlay(Capsule().strokeBorder(isHost ? MossModeTone.hostBorder(s) : Theme.hairline(s), lineWidth: 0.8))
                    .shadow(color: .black.opacity(dark ? 0.20 : 0.06), radius: 8, y: 3)
                }

                Text(isHost
                     ? L.t("24/7 Mac control via Slack · auto-recover sessions",
                           "Slack 远程协同 · 适合 24/7 常开主机")
                     : L.t("Calm guardian · always asks before acting",
                           "专注照看会话 · 动手前先征求你的同意"))
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 24)
            }
        }
        .animation(reduceMotion ? nil : .spring(response: 0.42, dampingFraction: 0.84), value: mode)
        .animation(reduceMotion ? nil : .spring(response: 0.34, dampingFraction: 0.85), value: agent)
    }

    /// Warm 3:2 leather workspace folder vignette with animated session pills
    /// settling gently into the open folder on the right (clear of faces).
    private func workspace(_ t: Double) -> some View {
        let s: ColorScheme = dark ? .dark : .light
        return VStack(spacing: 14) {
            ZStack {
                WelcomeArtImage(
                    artwork: .workspace,
                    maxWidth: 348,
                    maxHeight: 232,
                    glowColor: Color(red: 0.96, green: 0.58, blue: 0.18),
                    glowRadius: 48,
                    floatAmplitude: 3.8,
                    t: t
                )
                .offset(y: 12)

                ForEach(0..<3, id: \.self) { i in
                    let cycle = 3.4
                    let p = ((t + Double(i) * cycle / 3).truncatingRemainder(dividingBy: cycle)) / cycle
                    chip(Self.demoNames[i], icon: "bubble.left.fill", tint: Theme.brand)
                        .scaleEffect(0.88 - p * 0.34)
                        .offset(x: 84 + CGFloat(i - 1) * 32 * (1 - p), y: -130 + p * 92)
                        .opacity(p < 0.16 ? p / 0.16 : (p < 0.80 ? 1 : (1 - p) / 0.20))
                }
            }
            .frame(height: 252)

            VStack(spacing: 6) {
                Text(workspace.isEmpty ? L.t("The folder you used last", "上次用的目录") : (workspace as NSString).lastPathComponent)
                    .font(.system(size: 15, weight: .semibold))
                if !workspace.isEmpty {
                    Text(Grouping.tilde(workspace, home: NSHomeDirectory()))
                        .font(.system(size: Theme.FontSize.caption, design: .monospaced))
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                        .lineLimit(2)
                        .truncationMode(.middle)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 5)
                        .background(Capsule().fill(Theme.raised(s).opacity(dark ? 0.72 : 0.92)))
                        .overlay(Capsule().strokeBorder(Theme.hairline(s), lineWidth: 0.6))
                        .frame(maxWidth: 340)
                        .transition(.opacity)
                }
            }
            .animation(reduceMotion ? nil : .spring(response: 0.35, dampingFraction: 0.8), value: workspace)
        }
    }

    /// Physical Raycast-grade interactive keycaps with tactile press depth,
    /// glow ring on hit, and miniature session panel preview sliding in.
    private func shortcut(_ t: Double, sinceHit: Double) -> some View {
        let keys = HotKeyCenter.shared.keys
        let count = keys.presses - keysAtStart
        let tapKey = shortcut.tapKey
        let double = tapKey != nil
        let yours = still == nil && (hits > 0 || (double && (count > 0 || keys.down)))
        let phase = t.truncatingRemainder(dividingBy: 2.2)
        func demo(_ at: Double) -> Bool { !yours && phase > at && phase < at + 0.18 }
        let flash = sinceHit < 0.22
        let caps: [(glyph: String, name: String)] = {
            switch shortcut {
            case let .doubleTap(k): return [(k.glyph, Self.name(k.rawValue)), (k.glyph, Self.name(k.rawValue))]
            case let .combo(c): return Self.caps(c)
            case .none: return []
            }
        }()
        func pressed(_ i: Int) -> Bool {
            if flash { return true }
            if double {
                if yours, keys.down { return count % 2 == i }
                return demo(i == 0 ? 0.4 : 0.75)
            }
            return demo(0.5)
        }
        let succeeded = hits > 0
        return ZStack {
            if sinceHit < 1.2 { burstOnce(sinceHit / 1.2).offset(y: succeeded ? -96 : 0) }
            HStack(spacing: caps.count > 2 ? 12 : 18) {
                ForEach(Array(caps.enumerated()), id: \.offset) { i, cap in
                    keycap(cap.glyph, name: cap.name, pressed: pressed(i), small: caps.count > 2)
                }
            }
            .scaleEffect(succeeded ? 0.74 : 1)
            .offset(y: succeeded ? -96 : 0)
            if succeeded {
                miniPanel
                    .offset(y: 58)
                    .id(hits)
                    .compositingGroup()
                    .transition(reduceMotion ? .opacity : .asymmetric(insertion: .move(edge: .bottom).combined(with: .opacity), removal: .opacity))
            } else if double, yours {
                Text(count % 2 == 1 ? L.t("Once more!", "再按一下！") : L.t("Tap \(tapKey!.glyph) twice", "连按两下 \(tapKey!.glyph)"))
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(.secondary)
                    .offset(y: 90)
            }
        }
        .animation(reduceMotion ? nil : .spring(response: 0.45, dampingFraction: 0.78), value: hits)
        .onAppear { keysAtStart = HotKeyCenter.shared.keys.presses }
    }

    /// A key's name as printed under its symbol, in the interface language.
    static func name(_ key: String) -> String {
        switch key {
        case "control": L.t("control", "控制")
        case "option": L.t("option", "选项")
        case "shift": L.t("shift", "上档")
        default: L.t("command", "命令")
        }
    }

    /// A combination's keys as on a Mac keyboard: ⌃ ⌥ ⇧ ⌘, then the key.
    static func caps(_ k: HotKey) -> [(glyph: String, name: String)] {
        var out: [(glyph: String, name: String)] = []
        if k.modifiers.contains(.control) { out.append(("⌃", name("control"))) }
        if k.modifiers.contains(.option) { out.append(("⌥", name("option"))) }
        if k.modifiers.contains(.shift) { out.append(("⇧", name("shift"))) }
        if k.modifiers.contains(.command) { out.append(("⌘", name("command"))) }
        let key = k.display.drop { "⌃⌥⇧⌘".contains($0) }
        out.append((String(key), ""))
        return out
    }

    /// One burst of dots, `p` from 0 to 1.
    private func burstOnce(_ p: Double) -> some View {
        ZStack {
            ForEach(0..<16, id: \.self) { i in
                let angle = Double(i) / 16 * 2 * .pi
                Circle()
                    .fill([Theme.brand, Theme.amber, Color.green, Color(red: 0.55, green: 0.45, blue: 0.95)][i % 4])
                    .frame(width: 7, height: 7)
                    .offset(x: cos(angle) * (50 + p * 90), y: sin(angle) * (50 + p * 90))
                    .opacity(1 - p)
            }
        }
    }

    /// The panel, in miniature: what the shortcut opens.
    private var miniPanel: some View {
        let s: ColorScheme = dark ? .dark : .light
        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass").font(.system(size: 10))
                Text(L.t("Search sessions…", "搜索会话…")).font(.system(size: Theme.FontSize.caption))
                Spacer()
            }
            .foregroundStyle(.secondary)
            .padding(.horizontal, 12)
            .frame(height: 30)
            Rectangle().fill(Color.primary.opacity(0.06)).frame(height: 1)
            ForEach(Array([(Self.demoNames[0], Theme.brand, L.t("Busy", "在忙")),
                           (Self.demoNames[1], Theme.amber, L.t("Waiting", "在等你")),
                           (Self.demoNames[2], Theme.red, L.t("Stopped", "断了"))].enumerated()), id: \.offset) { i, row in
                HStack(spacing: 8) {
                    Circle().fill(row.1).frame(width: 7, height: 7)
                    Text(row.0).font(.system(size: Theme.FontSize.caption, weight: .medium))
                    Spacer()
                    Text(row.2).font(.system(size: Theme.FontSize.caption)).foregroundStyle(.secondary)
                }
                .padding(.horizontal, 12)
                .frame(height: 32)
                .background(i == 0 ? Theme.selection(s) : .clear)
            }
        }
        .frame(width: 256)
        .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(Theme.raised(s)))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(Color.white.opacity(dark ? 0.14 : 0.8), lineWidth: 0.8)
        )
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .shadow(color: .black.opacity(dark ? 0.40 : 0.16), radius: 18, y: 8)
    }

    /// A refined macOS menu bar mockup with the cc-moss icon & sliding alert banner.
    private func startup(_ t: Double) -> some View {
        let cycle = 4.0
        let p = t.truncatingRemainder(dividingBy: cycle)
        let shown = p > 0.6 && p < 3.4
        return VStack(spacing: 0) {
            HStack(spacing: 10) {
                Spacer()
                Continuum(phase: (t / 2).truncatingRemainder(dividingBy: 1))
                    .stroke(style: StrokeStyle(lineWidth: 2, lineCap: .round))
                    .foregroundStyle(Theme.brand)
                    .frame(width: 16, height: 16)
                Image(systemName: "wifi").font(.system(size: 11))
                Image(systemName: "battery.75percent").font(.system(size: 13))
                Text("9:41").font(.system(size: 12, weight: .medium))
            }
            .foregroundStyle(.primary.opacity(0.76))
            .padding(.horizontal, 16)
            .frame(height: 30)
            .background(.ultraThinMaterial)
            .overlay(alignment: .bottom) {
                Rectangle().fill(Color.primary.opacity(0.08)).frame(height: 0.5)
            }
            HStack {
                Spacer()
                banner
                    .offset(x: (shown || reduceMotion) ? 0 : 340)
                    .animation(reduceMotion ? nil : .spring(response: 0.5, dampingFraction: 0.82), value: shown)
            }
            .padding(16)
            Spacer()
            if mode == .host {
                WelcomeArtImage(
                    artwork: .hostMac,
                    maxWidth: 244,
                    maxHeight: 162,
                    glowColor: Color(red: 0.22, green: 0.68, blue: 0.98),
                    glowRadius: 34,
                    floatAmplitude: 3.5,
                    t: t
                )
                .padding(.bottom, 22)
            }
        }
    }

    /// Mo on a sleek frosted desktop preview, responding live to your left-hand choices.
    private func mo(_ t: Double) -> some View {
        let scenes = Self.moScenes
        let n = Int(t / 3.4)
        var scene = scenes[n % scenes.count]
        if !moEnabled {
            scene = (.sleeping, .none, L.t("Alright, I'll nap then… zzz", "好吧，那我先睡会儿… zzz"))
        } else if let said = voiceSaidAt, Date().timeIntervalSince(said) < 2.6 {
            scene = (.happy, .hop, Self.voiceLine(voice))
        }
        return ZStack(alignment: .bottomTrailing) {
            VStack(spacing: 14) {
                window(width: 236, height: 118).offset(x: -44)
                window(width: 192, height: 94).offset(x: 28)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .padding(.top, 46)
            VStack(alignment: .trailing, spacing: 2) {
                moBubble(scene.2)
                    .id(scene.2)
                    .compositingGroup()
                    .transition(reduceMotion ? .opacity : .scale(scale: 0.72, anchor: .bottomTrailing).combined(with: .opacity))
                Group {
                    if still != nil {
                        LayerPet(pose: scene.0, size: 94, dark: dark)
                    } else {
                        MoLive(pose: scene.0, body: 74, move: scene.1, beat: n + (voiceSaidAt == nil ? 0 : 1000))
                    }
                }
                .padding(.trailing, 8)
            }
            .padding(18)
            .animation(reduceMotion ? nil : .spring(response: 0.38, dampingFraction: 0.7), value: scene.2)
        }
        .onChange(of: voice) { _, _ in voiceSaidAt = Date() }
    }

    static var moScenes: [(PetPose, MoMove, String)] {
        [
            (.idle, .wave, L.t("Hi! I'm Mo.", "嗨！我是小莫。")),
            (.needsYou, .wave, L.t("\(demoNames[1]) is waiting for your OK", "\(demoNames[1]) 在等你点头")),
            (.interrupted, .none, L.t("\(demoNames[2]) stopped… click me to bring it back", "\(demoNames[2]) 断了…点我就能找回")),
            (.happy, .hop, L.t("It's back! Right where you left off.", "找回来啦！从刚才的地方接着来。")),
            (.working, .none, L.t("\(demoNames[0]) is busy; I'm watching", "\(demoNames[0]) 正在忙，我盯着呢")),
        ]
    }

    static func voiceLine(_ raw: String) -> String {
        switch VoiceMode(rawValue: raw) ?? .off {
        case .off: L.t("I'll keep it quiet, promise.", "我会安安静静的，放心。")
        case .chime: L.t("I'll chime when something needs you.", "有事我就叮一声。")
        case .speak: L.t("I'll say it: \(demoNames[1]) needs you!", "我会说出来：\(demoNames[1]) 需要你！")
        }
    }

    /// Mo's speech bubble: a rounded card with a tail toward it.
    private func moBubble(_ text: String) -> some View {
        Text(text)
            .font(.system(size: 13, weight: .medium))
            .foregroundStyle(.primary)
            .fixedSize()
            .padding(.horizontal, 14)
            .padding(.top, 9)
            .padding(.bottom, 9 + BubbleTail.height)
            .background(EndTailBubble().fill(Theme.raised(dark ? .dark : .light)))
            .overlay(EndTailBubble().stroke(Theme.hairline(dark ? .dark : .light)))
            .shadow(color: .black.opacity(dark ? 0.28 : 0.12), radius: 10, y: 4)
    }

    /// Warm 3:2 celebration fist-bump finale with gentle twinkling sparkles.
    private func done(_ t: Double) -> some View {
        ZStack {
            WelcomeTwinkleSparkles(tint: Theme.brand, t: t)
            WelcomeArtImage(
                artwork: .readyFinale,
                maxWidth: 354,
                maxHeight: 236,
                glowColor: Theme.brand,
                glowRadius: 54,
                floatAmplitude: 3.8,
                t: t
            )
        }
    }

    // MARK: - Pieces

    private func chip(_ text: String, icon: String, tint: Color) -> some View {
        let s: ColorScheme = dark ? .dark : .light
        return HStack(spacing: 6) {
            Image(systemName: icon).font(.system(size: 10, weight: .bold)).foregroundStyle(tint)
            Text(text).font(.system(size: 12, weight: .semibold))
        }
        .padding(.horizontal, 11)
        .frame(height: 30)
        .background(Capsule().fill(.ultraThinMaterial))
        .background(Capsule().fill(Theme.raised(s).opacity(dark ? 0.55 : 0.80)))
        .overlay(
            Capsule().strokeBorder(
                LinearGradient(
                    colors: dark
                        ? [Color.white.opacity(0.20), Color.white.opacity(0.06)]
                        : [Color.white.opacity(0.95), Color.black.opacity(0.08)],
                    startPoint: .top,
                    endPoint: .bottom
                ),
                lineWidth: 0.8
            )
        )
        .shadow(color: .black.opacity(dark ? 0.28 : 0.10), radius: 10, y: 4)
    }

    /// Sessions in the scenes, named in the interface language.
    static var demoNames: [String] {
        [L.t("acme-web", "官网改版"), L.t("api-review", "接口评审"), L.t("billing-fix", "账单修复")]
    }

    /// A tactile Raycast-inspired physical Mac keycap with specular rim & press shadow.
    private func keycap(_ key: String, name: String, pressed: Bool, small: Bool = false) -> some View {
        let s: ColorScheme = dark ? .dark : .light
        return VStack(spacing: 6) {
            Text(key).font(.system(size: small ? 28 : 36, weight: .medium))
            if !name.isEmpty {
                Text(name).font(.system(size: small ? Theme.FontSize.badge : Theme.FontSize.caption, weight: .medium)).foregroundStyle(.secondary)
            }
        }
        .frame(width: small ? 74 : 98, height: small ? 74 : 98)
        .background(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .fill(
                    LinearGradient(
                        colors: dark
                            ? [Color(white: pressed ? 0.14 : 0.19), Color(white: pressed ? 0.10 : 0.12)]
                            : [Color.white, Color(white: pressed ? 0.92 : 0.95)],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                )
        )
        .overlay(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .strokeBorder(
                    pressed
                        ? AnyShapeStyle(Theme.brand.opacity(0.85))
                        : AnyShapeStyle(LinearGradient(
                            colors: dark
                                ? [Color.white.opacity(0.22), Color.white.opacity(0.06)]
                                : [Color.white, Theme.hairline(s)],
                            startPoint: .top,
                            endPoint: .bottom
                        )),
                    lineWidth: pressed ? 2 : 1
                )
        )
        .shadow(color: pressed ? Theme.brand.opacity(0.32) : .black.opacity(dark ? 0.45 : 0.14),
                radius: pressed ? 10 : 12,
                y: pressed ? 2 : 7)
        .offset(y: pressed && !reduceMotion ? 4 : 0)
        .animation(reduceMotion ? nil : .spring(response: 0.18, dampingFraction: 0.6), value: pressed)
    }

    private var banner: some View {
        HStack(spacing: 10) {
            AppIconTile(size: 32, animated: false)
            VStack(alignment: .leading, spacing: 2) {
                Text(L.t("\(Self.demoNames[1]) needs you", "\(Self.demoNames[1]) 需要你确认")).font(.system(size: Theme.FontSize.caption, weight: .semibold))
                Text(L.t("It wants to do something and is waiting for your OK.", "它想做一件事，等你点头。"))
                    .font(.system(size: Theme.FontSize.caption)).foregroundStyle(.secondary).lineLimit(1)
            }
        }
        .padding(11)
        .frame(width: 288, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(.regularMaterial))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(Color.white.opacity(dark ? 0.15 : 0.7), lineWidth: 0.8)
        )
        .shadow(color: .black.opacity(dark ? 0.32 : 0.14), radius: 14, y: 6)
    }

    private func window(width: CGFloat, height: CGFloat) -> some View {
        RoundedRectangle(cornerRadius: 12, style: .continuous)
            .fill(Theme.raised(dark ? .dark : .light).opacity(dark ? 0.65 : 0.88))
            .frame(width: width, height: height)
            .overlay(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .strokeBorder(Color.white.opacity(dark ? 0.10 : 0.8), lineWidth: 0.8)
            )
            .overlay(alignment: .topLeading) {
                HStack(spacing: 5) {
                    ForEach(0..<3, id: \.self) { _ in Circle().fill(Color.primary.opacity(0.16)).frame(width: 6, height: 6) }
                }
                .padding(9)
            }
            .shadow(color: .black.opacity(dark ? 0.22 : 0.08), radius: 10, y: 4)
    }
}

private extension View {
    /// Fades and scales in once, `after` seconds into the scene.
    func entrance(_ t: Double, after: Double) -> some View {
        let p = min(max((t - after) / 0.35, 0), 1)
        return self.opacity(p).scaleEffect(0.85 + 0.15 * p)
    }
}

/// Mo's bubble with its tail near the right end, over Mo, whatever the width.
private struct EndTailBubble: Shape {
    func path(in rect: CGRect) -> Path {
        PetBubbleShape(radius: 14, tail: BubbleTail(x: max(rect.width - 40, 20), leansRight: true, onTop: false)).path(in: rect)
    }
}
