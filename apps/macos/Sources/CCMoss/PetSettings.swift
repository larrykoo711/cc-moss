import MossKit
import SwiftUI

/// Settings › Mo: on or off, how big, and how it
/// gets your attention (DESIGN-pet §6.5).
struct PetSettings: View {
    @AppStorage(PetController.enabledKey) private var enabled = false
    @AppStorage(PetController.sizeKey) private var size = Double(PetController.defaultSize)
    @AppStorage(PetInteraction.key) private var interaction = PetInteraction.everyday.rawValue
    @AppStorage(VoiceMode.key) private var voiceMode = VoiceMode.off.rawValue
    /// Empty: the best installed voice (Automatic).
    @AppStorage(VoicePicker.key) private var voiceId = ""

    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        MoStudio(enabled: $enabled, size: $size, changed: changed)
        if enabled {
            SettingsCard(title: L.t("When Something Needs You", "有事找你时")) {
                CardRow(title: L.t("How chatty", "互动方式"), detail: detail, divider: false) {
                    SlidingPicker(selection: $interaction, options: [
                        (PetInteraction.quiet.rawValue, L.t("Quiet", "安静")),
                        (PetInteraction.everyday.rawValue, L.t("Everyday", "日常")),
                        (PetInteraction.active.rawValue, L.t("Active", "积极")),
                    ])
                    .onChange(of: interaction) { _, _ in changed() }
                }
            }
            .compositingGroup()
            .transition(.opacity)
            voiceCard
                .compositingGroup()
                .transition(.opacity)
        }
    }

    // MARK: - Voice (T3.4)

    private var mode: VoiceMode { VoiceMode(rawValue: voiceMode) ?? .off }

    /// Off, a chime, or Mo reading the message title (DESIGN-pet §6.4).
    private var voiceCard: some View {
        SettingsCard(title: L.t("Voice", "声音")) {
            CardRow(title: L.t("Sound", "出声方式"), detail: voiceDetail, divider: mode != .off) {
                SlidingPicker(selection: $voiceMode.animation(reduceMotion ? nil : .easeOut(duration: 0.2)), options: [
                    (VoiceMode.off.rawValue, L.t("Off", "关")),
                    (VoiceMode.chime.rawValue, L.t("Chime", "提示音")),
                    (VoiceMode.speak.rawValue, L.t("Speak", "说话")),
                ])
            }
            switch mode {
            case .off:
                EmptyView()
            case .chime:
                CardRow(title: L.t("Chime", "提示音"), detail: nil,
                        divider: false) {
                    SoftButton(title: L.t("Preview", "试听"), icon: "play.fill") { Speaker.shared.chime() }
                }
                .compositingGroup()
                .transition(.opacity)
            case .speak:
                VStack(spacing: 0) {
                    voiceRows
                }
                .compositingGroup()
                .transition(.opacity)
            }
        }
    }

    @ViewBuilder private var voiceRows: some View {
        let voices = VoicePicker.installed(Speaker.installedVoices(), for: L.lang)
        let chosen = voices.first { $0.id == voiceId } ?? voices.first
        CardRow(title: L.t("Voice", "嗓音"), detail: voiceCaption(voices)) {
            HStack(spacing: 8) {
                if !voices.isEmpty {
                    Dropdown(options: { voiceOptions(voices) }, selection: voices.contains { $0.id == voiceId } ? voiceId : "",
                             pick: { voiceId = $0 }) {
                        Text(voices.contains { $0.id == voiceId } ? chosen.map(title) ?? "" : L.t("Automatic", "自动"))
                    }
                }
                SoftButton(title: L.t("Preview", "试听"), icon: "play.fill") {
                    Speaker.shared.say(L.t("Hi, I'm Mo. This is how I'll call you when something needs you.",
                                           "你好，我是小莫。有事找你时，我就这样说。"),
                                       voice: chosen?.id, language: VoicePicker.languageCode(L.lang))
                }
            }
        }
        LinkRow(title: L.t("Download Better Voices", "下载更好的声音"),
                url: Speaker.downloadVoicesURL, divider: false)
    }

    private var voiceDetail: String? {
        switch mode {
        case .off: nil
        case .chime: L.t("Plays a soft chime, at most every 30s.", "轻响一声，30 秒最多一次。")
        case .speak: L.t("Reads titles aloud, at most every 30s.", "念出标题，30 秒最多一句。")
        }
    }

    private func voiceCaption(_ voices: [VoiceInfo]) -> String? {
        if voices.isEmpty {
            return L.t("No voice installed yet.", "还没有可用声音，先去下载。")
        }
        return nil
    }

    /// Automatic first (the best one, named), then every installed voice, best first.
    private func voiceOptions(_ voices: [VoiceInfo]) -> [DropdownOption<String>] {
        [DropdownOption(id: "", title: L.t("Automatic", "自动"), symbol: "wand.and.stars", badge: voices.first.map(title))]
            + voices.map { DropdownOption(id: $0.id, title: title($0), badge: $0.quality.tag) }
    }

    /// The voice's name, with its region when it is not the usual one (Meijia · Taiwan).
    private func title(_ voice: VoiceInfo) -> String {
        let parts = voice.language.replacingOccurrences(of: "_", with: "-").split(separator: "-")
        guard voice.language.replacingOccurrences(of: "_", with: "-") != VoicePicker.languageCode(L.lang),
              parts.count > 1,
              let region = Locale(identifier: L.lang == .zh ? "zh_CN" : "en_US").localizedString(forRegionCode: String(parts[1]))
        else { return voice.name }
        return "\(voice.name) · \(region)"
    }

    /// What the chosen mode does when something needs you.
    private var detail: String {
        switch PetInteraction(rawValue: interaction) ?? .everyday {
        case .quiet:
            L.t("Expressions only; click Mo for details.",
                "只做表情，点小莫才看详情。")
        case .everyday:
            L.t("Short murmur; hover to read more.",
                "轻声提示，悬停看详情。")
        case .active:
            L.t("Pops up the full card with actions.",
                "直接弹出完整消息和按钮。")
        }
    }

    private func changed() {
        NotificationCenter.default.post(name: PetController.settingsChanged, object: nil)
    }
}
