import MossKit
import SwiftUI

/// Settings › Menu Bar: what the status item shows (A18).
struct MenuBarSettings: View {
    let model: AppModel
    @AppStorage(AppModel.showCountKey) private var showCount = false
    @AppStorage(MenuBarIcon.motionKey) private var motion = true

    var body: some View {
        SettingsCard(title: L.t("Icon", "图标")) {
            CardRow(
                title: L.t("Show in menu bar", "菜单栏里显示"),
                detail: showCount
                    ? L.t("Prioritizes sessions waiting on you.", "优先计数在等你的会话。")
                    : nil
            ) {
                SlidingPicker(selection: $showCount, options: [
                    (false, L.t("Icon only", "只显示图标")),
                    (true, L.t("Icon and count", "图标加数字")),
                ])
                .onChange(of: showCount) { _, _ in model.syncIcon() }
            }
            CardRow(
                title: L.t("Animation", "动态效果"),
                detail: L.t("Subtle motion while sessions work.", "会话在忙时图标轻轻动。"),
                divider: false
            ) {
                Toggle("", isOn: $motion)
                    .toggleStyle(.switch)
                    .cursor(.pointingHand)
                    .labelsHidden()
                    .controlSize(.small)
                    .onChange(of: motion) { _, _ in model.syncIcon() }
            }
        }
    }
}
