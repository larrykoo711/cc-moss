import AppKit
import MossKit
import SwiftUI

/// A saved preference is only a candidate; the backend approves it again at launch.
struct WorkspaceRow: View {
    @Bindable var model: AppModel
    var divider = false
    @AppStorage(NewSession.workspaceKey) private var workspace = ""
    @State private var request = UUID()
    @State private var checking = false
    @State private var error: String?
    @Environment(\.colorScheme) private var scheme

    private static let folderTileColors = [
        Color(red: 0.30, green: 0.64, blue: 1.0),
        Color(red: 0.14, green: 0.48, blue: 0.92),
    ]

    private var folderName: String {
        let name = URL(fileURLWithPath: workspace).lastPathComponent
        return name.isEmpty ? workspace : name
    }

    private var tildePath: String {
        Grouping.tilde(workspace, home: NSHomeDirectory())
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(alignment: .center, spacing: 12) {
                IconTile(symbol: "folder.fill", colors: Self.folderTileColors, size: 22)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2.5) {
                    if !workspace.isEmpty {
                        Text(folderName)
                            .font(.system(size: 14, weight: .semibold))
                            .lineLimit(1)
                            .truncationMode(.tail)
                    } else {
                        Text(L.t("Start new sessions in", "新会话从这里开始"))
                            .font(.system(size: 14))
                    }
                    Text(detail)
                        .font(.system(size: 12))
                        .foregroundStyle(error != nil ? AnyShapeStyle(Theme.amberText(scheme)) : AnyShapeStyle(Theme.caption))
                        .lineLimit(2)
                        .truncationMode(.middle)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 10)
                HStack(spacing: 6) {
                    if !workspace.isEmpty {
                        SoftButton(title: L.t("Reveal", "显示"), icon: "folder") {
                            NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: workspace)])
                        }
                        .tip(L.t("Reveal in Finder", "在 Finder 中显示"))
                        SoftButton(title: L.t("Last Used", "用最近的"), icon: "clock.arrow.circlepath") {
                            request = UUID(); workspace = ""; checking = false; error = nil
                        }
                        .tip(L.t("Use the most recent approved folder", "使用最近通过检查的工作目录"))
                    }
                    SoftButton(title: L.t("Choose…", "选择…"), icon: Icons.chooseFolder) { choose() }
                        .disabled(checking)
                }
            }
            .padding(12)
            .frame(minHeight: 46)
            if divider {
                Rectangle().fill(Color.primary.opacity(0.05)).frame(height: 1).padding(.horizontal, 12)
            }
        }
        .tip(workspace.isEmpty ? "" : tildePath)
        .onDisappear { request = UUID() }
    }

    private var detail: String {
        if let error { return error }
        if checking { return L.t("Checking working folder…", "正在检查工作目录…") }
        guard !workspace.isEmpty else {
            return L.t("The most recent approved folder, or choose a project folder.", "使用最近通过检查的工作目录；没有合适目录时需要手动选择。")
        }
        return tildePath
    }

    private func choose() {
        guard let client = model.client, model.cliCapabilities.checksWorkingDirectory else {
            error = WorkingDirectoryPolicy.updateRequired
            return
        }
        let token = UUID()
        request = token
        let capabilities = model.cliCapabilities
        FilePicker.choose(.folder, from: NSApp.keyWindow, startingAt: workspace.isEmpty ? nil : workspace,
                          message: L.t("New sessions will start here.", "以后新会话都从这里开始。"),
                          prompt: L.t("Use This Folder", "用这个目录")) { path in
            guard request == token else { return }
            checking = true
            error = nil
            Task { @MainActor in
                do {
                    let checks = try await client.checkDirectories([path], capabilities: capabilities)
                    guard request == token else { return }
                    checking = false
                    guard let check = checks.first, check.approvedForNewSession, let canonical = check.canonical else {
                        error = checks.first?.explanation ?? WorkingDirectoryReason.unavailable.explanation
                        return
                    }
                    workspace = canonical
                } catch {
                    guard request == token else { return }
                    checking = false
                    self.error = AppModel.describe(error)
                }
            }
        }
    }
}
