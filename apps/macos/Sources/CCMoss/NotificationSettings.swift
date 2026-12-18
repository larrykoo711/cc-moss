import MossKit
import SwiftUI

/// Settings › Notifications: where alerts go (A23), which events count
/// (A9), and a word when macOS won't let cc-moss use Notification Center
/// (the full picture is on the Permissions page).
struct NotificationSettings: View {
    var model: AppModel?
    var status: NotificationStatus = .shared
    @AppStorage(AlertMode.key) private var mode = AlertMode.auto.rawValue
    @AppStorage(PetController.enabledKey) private var petEnabled = false

    var body: some View {
        SettingsCard(title: L.t("Delivery", "提醒方式")) {
            CardRow(title: L.t("Who lets you know", "谁来提醒你"), detail: modeDetail, divider: status.auth != .allowed) {
                SlidingPicker(selection: $mode, options: [
                    (AlertMode.auto.rawValue, L.t("Automatic", "自动")),
                    (AlertMode.notificationsOnly.rawValue, L.t("Notifications", "系统通知")),
                    (AlertMode.petOnly.rawValue, L.t("Mo", "小莫")),
                ])
            }
            if status.auth != .allowed {
                PermissionRow(kind: .notifications, divider: false)
            }
        }
        .task { await status.refresh() }
        if let model { AnswerHereCard(model: model) }
        VStack(alignment: .leading, spacing: 6) {
            SettingsCard(title: L.t("What to Tell You", "提醒哪些事")) {
                KindRow(kind: .needsYou,
                        title: L.t("Waiting for you", "在等你"),
                        detail: L.t("Needs your approval or answer.", "需要确认或回答问题时。"))
                KindRow(kind: .interrupted,
                        title: L.t("Session stopped", "会话断了"),
                        detail: L.t("Stopped unexpectedly; progress is safe.", "意外停下时提醒，进度都在。"))
                KindRow(kind: .finished,
                        title: L.t("Turn finished", "这一轮做完了"),
                        detail: L.t("Fires after every reply; off by default.", "每轮都响，默认关闭。"))
                KindRow(kind: .restored,
                        title: L.t("Back again", "找回来了"),
                        detail: nil,
                        divider: false)
            }
            Text(L.t("Repeats within 30s count once. Quiet while the panel is open.",
                     "同会话 30 秒内只提醒一次；面板开着时不打扰。"))
                .font(.system(size: Theme.FontSize.caption))
                .foregroundStyle(Theme.caption)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 12)
        }
    }

    private var modeDetail: String? {
        switch AlertMode(rawValue: mode) ?? .auto {
        case .auto:
            petEnabled
                ? L.t("Uses Mo when visible, else Notification Center.",
                      "小莫在时由它提醒，否则发通知。")
                : L.t("Mo is off; uses Notification Center.",
                      "小莫未开，改发系统通知。")
        case .notificationsOnly:
            nil
        case .petOnly:
            petEnabled
                ? nil
                : L.t("Mo is off; falls back to Notification Center.",
                      "小莫未开，先由系统通知代班。")
        }
    }
}

/// One kind of alert, on or off.
private struct KindRow: View {
    let kind: AlertKind
    let title: String
    let detail: String?
    var divider = true
    @AppStorage private var on: Bool

    init(kind: AlertKind, title: String, detail: String?, divider: Bool = true) {
        self.kind = kind
        self.title = title
        self.detail = detail
        self.divider = divider
        _on = AppStorage(wrappedValue: kind.defaultOn, AlertToggles.key(kind))
    }

    var body: some View {
        CardRow(title: title, detail: detail, divider: divider) {
            Toggle("", isOn: $on)
                .toggleStyle(.switch)
                .cursor(.pointingHand)
                .labelsHidden()
                .controlSize(.small)
                .accessibilityLabel(title)
        }
    }
}

/// "Answer questions here" (T1.4): sessions wait a while for an answer from
/// the panel or Mo. Shared with the CLI as `[ask] enabled`.
private struct AnswerHereCard: View {
    @Bindable var model: AppModel
    @State private var on = true
    @State private var busy = false
    @State private var problem: String?

    var body: some View {
        SettingsCard(title: L.t("Answering", "回答问题")) {
            CardRow(title: L.t("Answer questions here", "替会话接住问题"),
                    detail: problem ?? L.t("Reply to session prompts from the panel or Mo.",
                                           "在面板或小莫里直接回答。"),
                    divider: false) {
                if busy {
                    ProgressView().controlSize(.small)
                } else {
                    Toggle("", isOn: $on)
                        .toggleStyle(.switch)
                        .cursor(.pointingHand)
                        .labelsHidden()
                        .controlSize(.small)
                        .disabled(model.client == nil)
                        .accessibilityLabel(L.t("Answer questions here", "替会话接住问题"))
                        .onChange(of: on) { _, value in
                            if value != model.askEnabled { set(value) }
                        }
                }
            }
            .tip(L.t("The terminal can still answer too; whichever answers first counts.",
                     "终端里照样能答，谁先答算谁的。"))
        }
        .onAppear { on = model.askEnabled }
        .onChange(of: model.askEnabled) { _, value in on = value }
    }

    private func set(_ value: Bool) {
        busy = true
        Task {
            defer { busy = false }
            do {
                try await model.setAskEnabled(value)
                problem = nil
            } catch {
                on = model.askEnabled
                problem = L.t("Couldn't save it: \(AppModel.describe(error))", "没存上：\(AppModel.describe(error))")
            }
        }
    }
}
