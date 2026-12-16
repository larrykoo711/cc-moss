import AppKit
import MossKit
import SwiftUI

/// Settings › Diagnostics: Debug Mode controls, 24h Flight Recorder health summary,
/// redacted bundle / summary export, Finder log access, and macOS Console integration.
struct DiagnosticsSettings: View {
    let model: AppModel
    /// Optional fixed snapshot for previews or screenshots.
    var demo: DebugStatus?

    @State private var status: DebugStatus?
    @State private var enabled: Bool
    @State private var ttl: DebugTTL
    @State private var includeSnippets: Bool

    @State private var refreshing = false
    @State private var savingToggle = false
    @State private var toggleError: String?

    @State private var exporting = false
    @State private var exportNotice: String?
    @State private var exportError: String?

    @State private var copyingSummary = false
    @State private var copiedSummary = false
    @State private var copySummaryError: String?

    @State private var copiedPredicate = false

    @State private var cleaning = false
    @State private var cleanNotice: String?
    @State private var cleanError: String?

    @Environment(\.colorScheme) private var scheme

    init(model: AppModel, demo: DebugStatus? = nil) {
        self.model = model
        self.demo = demo
        let initial = demo ?? model.settingsCache.debugStatus
        _status = State(initialValue: initial)
        _enabled = State(initialValue: initial?.enabled ?? false)
        _ttl = State(initialValue: initial.map(DebugTTL.inferred(from:)) ?? .days7)
        _includeSnippets = State(initialValue: initial?.includeSnippets ?? false)
    }

    private var shown: DebugStatus? { demo ?? status }
    private var hasEnvOverride: Bool { shown?.envOverride != nil }
    private var controlsDisabled: Bool { demo != nil || model.client == nil || savingToggle }

    var body: some View {
        statusBanner
        recordingCard
        reportsAndLogsCard
            .task(id: model.cliPath) {
                guard demo == nil else { return }
                await refresh()
            }
    }

    // MARK: - Privacy & Status Header

    private var bannerTone: CalloutTone {
        if let shown {
            if shown.enabled { return .info }
            if shown.errors24h > 0 { return .warning }
            return .success
        }
        return .info
    }

    private var bannerSymbol: String {
        if let shown {
            if shown.enabled { return "waveform.path.ecg" }
            if shown.errors24h > 0 { return "exclamationmark.triangle" }
            return "checkmark.shield"
        }
        return "stethoscope"
    }

    private var bannerTitle: String {
        guard let shown else {
            return L.t("Local Diagnostics", "本地诊断与排障")
        }
        if shown.enabled {
            let rem = shown.formattedRemaining()
            if let env = shown.envOverride, !env.isEmpty {
                return L.t(
                    "Debug Mode Active (Env: \(env))",
                    "调试模式已开启（环境变量：\(env)）"
                )
            }
            return L.t(
                "Debug Mode Active · \(rem)",
                "调试模式已开启 · \(rem)"
            )
        }
        return L.t("Always-On Anomaly Guard", "仅运行常驻异常守护")
    }

    private var bannerMessage: String {
        let privacy = L.t(
            "All logs stay locally in ~/Library/Logs/cc-moss/ with credentials and private text automatically redacted. Nothing is uploaded automatically.",
            "日志仅保存在本机 ~/Library/Logs/cc-moss/，凭据与私聊原文自动脱敏，不会自动上传。"
        )
        guard let shown else { return privacy }
        let metrics = L.t(
            "Last 24h: \(shown.events24h) events · \(shown.errors24h) errors · \(shown.warnings24h) warnings · \(shown.formattedBytes)",
            "最近 24 小时：\(shown.events24h) 条事件 · \(shown.errors24h) 错误 · \(shown.warnings24h) 警告 · \(shown.formattedBytes)"
        )
        if let summary = shown.lastErrorSummary, !summary.isEmpty {
            let latest = L.t("Latest anomaly: \(summary)", "最近异常：\(summary)")
            return "\(metrics)\n\(latest)\n\(privacy)"
        }
        return "\(metrics)\n\(privacy)"
    }

    private var statusBanner: some View {
        CalloutBanner(
            tone: bannerTone,
            symbol: bannerSymbol,
            alignment: .top,
            title: bannerTitle,
            message: bannerMessage
        )
    }

    // MARK: - Group 1: Debug Recording

    private var debugToggleDetail: String {
        if let toggleError { return toggleError }
        if let env = shown?.envOverride, !env.isEmpty {
            return L.t(
                "Controlled by CC_MOSS_DEBUG=\(env) in your shell environment.",
                "当前由环境变量 CC_MOSS_DEBUG=\(env) 接管。"
            )
        }
        return L.t(
            "Record detailed decision traces and timings to help diagnose issues and improve cc-moss.",
            "记录关键决策链路与耗时，方便定位异常并持续改进产品。"
        )
    }

    private var ttlDetail: String {
        if let shown, shown.enabled {
            let rem = shown.formattedRemaining()
            return L.t("Remaining: \(rem)", "剩余时长：\(rem)")
        }
        return L.t(
            "Turns off automatically so logs stay compact.",
            "到期自动关闭，避免持续占用磁盘空间。"
        )
    }

    private var recordingCard: some View {
        SettingsCard(title: L.t("Debug Recording", "调试与诊断记录")) {
            CardRow(
                title: L.t("Debug Mode", "调试模式"),
                detail: debugToggleDetail,
                divider: true
            ) {
                if savingToggle {
                    ProgressView().controlSize(.small)
                } else {
                    Toggle("", isOn: Binding(
                        get: { enabled },
                        set: { setDebugEnabled($0) }
                    ))
                    .toggleStyle(.switch)
                    .cursor(.pointingHand)
                    .labelsHidden()
                    .controlSize(.small)
                    .disabled(controlsDisabled || hasEnvOverride)
                    .accessibilityLabel(L.t("Debug Mode", "调试模式"))
                }
            }
            CardRow(
                title: L.t("Auto-turn off after", "自动关闭时长"),
                detail: ttlDetail,
                divider: true
            ) {
                SlidingPicker(
                    selection: Binding(
                        get: { ttl },
                        set: { setTTL($0) }
                    ),
                    options: DebugTTL.allCases.map { ($0, $0.title()) }
                )
                .disabled(!enabled || controlsDisabled || hasEnvOverride)
                .opacity(enabled && !hasEnvOverride ? 1 : 0.5)
            }
            CardRow(
                title: L.t("Include redacted snippets", "附带脱敏片段"),
                detail: L.t(
                    "Off by default. Keeps short redacted summaries for routing debugging.",
                    "默认关闭；开启后仅保留截断脱敏摘要用于排查会话路由。"
                ),
                divider: false
            ) {
                Toggle("", isOn: Binding(
                    get: { includeSnippets },
                    set: { setIncludeSnippets($0) }
                ))
                .toggleStyle(.switch)
                .cursor(.pointingHand)
                .labelsHidden()
                .controlSize(.small)
                .disabled(!enabled || controlsDisabled || hasEnvOverride)
                .opacity(enabled && !hasEnvOverride ? 1 : 0.5)
                .accessibilityLabel(L.t("Include redacted snippets", "附带脱敏片段"))
            }
        }
    }

    // MARK: - Group 2: Reports & Logs

    private var exportDetail: String {
        if let exportError { return exportError }
        if let exportNotice { return exportNotice }
        return L.t(
            "Packages the last 24 hours of local diagnostics and app logs into a redacted ZIP.",
            "打包最近 24 小时脱敏诊断记录与 App 系统日志为 ZIP 压缩包。"
        )
    }

    private var copySummaryDetail: String {
        if let copySummaryError { return copySummaryError }
        return L.t(
            "Copies a redacted Markdown digest ready to paste into a bug report.",
            "复制脱敏后的 Markdown 摘要，可直接粘贴到反馈或 Issue。"
        )
    }

    private var logsFolderDisplay: String {
        let raw = shown?.logDir ?? model.defaultLogsDirectoryURL.path
        return Grouping.tilde(raw, home: NSHomeDirectory())
    }

    private var clearLogsDetail: String {
        if let cleanError { return cleanError }
        if let cleanNotice { return cleanNotice }
        if let shown {
            return L.t(
                "\(shown.fileCount) files · \(shown.formattedBytes) on disk",
                "当前占用 \(shown.formattedBytes)（\(shown.fileCount) 个文件）"
            )
        }
        return L.t(
            "Removes local flight-recorder logs and exported diagnostic bundles.",
            "清理本地飞行记录仪日志与已导出的诊断包。"
        )
    }

    private var reportsAndLogsCard: some View {
        SettingsCard(title: L.t("Reports & Logs", "诊断报告与日志")) {
            CardRow(
                title: L.t("Export Diagnostic Bundle…", "导出诊断包…"),
                detail: exportDetail,
                divider: true
            ) {
                if exporting {
                    ProgressView().controlSize(.small)
                } else {
                    SoftButton(
                        title: L.t("Export…", "导出…"),
                        icon: "archivebox",
                        prominent: true
                    ) {
                        exportBundle()
                    }
                    .disabled(demo != nil || model.client == nil)
                }
            }
            CardRow(
                title: L.t("Copy 24h Summary", "复制 24 小时诊断摘要"),
                detail: copySummaryDetail,
                divider: true
            ) {
                if copyingSummary {
                    ProgressView().controlSize(.small)
                } else {
                    SoftButton(
                        title: copiedSummary ? L.t("Copied", "已复制") : L.t("Copy Summary", "复制摘要"),
                        icon: copiedSummary ? Icons.copied : "doc.on.clipboard"
                    ) {
                        copySummary()
                    }
                    .disabled(demo != nil || model.client == nil)
                }
            }
            CardRow(
                title: L.t("Logs Folder", "日志目录"),
                detail: logsFolderDisplay,
                divider: true
            ) {
                SoftButton(
                    title: L.t("Reveal in Finder", "在访达中打开"),
                    icon: "folder"
                ) {
                    model.openLogsFolder()
                }
                .disabled(demo != nil)
            }
            CardRow(
                title: L.t("macOS Console", "系统「控制台」"),
                detail: MossLog.consolePredicate,
                divider: true
            ) {
                HStack(spacing: 8) {
                    SoftButton(
                        title: copiedPredicate ? L.t("Copied", "已复制") : L.t("Copy Filter", "复制过滤条件"),
                        icon: copiedPredicate ? Icons.copied : Icons.copy
                    ) {
                        copyConsolePredicate()
                    }
                    SoftButton(
                        title: L.t("Open Console", "打开控制台"),
                        icon: Icons.open
                    ) {
                        model.openConsoleApp()
                    }
                    .disabled(demo != nil)
                }
            }
            CardRow(
                title: L.t("Clear Local Logs", "清理本地诊断日志"),
                detail: clearLogsDetail,
                divider: false
            ) {
                if cleaning {
                    ProgressView().controlSize(.small)
                } else {
                    SoftButton(
                        title: L.t("Clear Logs", "清理日志"),
                        icon: Icons.cleanUp
                    ) {
                        clearLogs()
                    }
                    .disabled(demo != nil || model.client == nil || (shown?.fileCount == 0 && shown?.totalBytes == 0))
                }
            }
        }
    }

    // MARK: - Actions

    private func refresh() async {
        guard !refreshing, let client = model.client else { return }
        refreshing = true
        defer { refreshing = false }
        do {
            let latest = try await client.debugStatus()
            applyStatus(latest)
            toggleError = nil
        } catch {
            MossLog.settings.error("failed to read debug status: \(String(describing: error), privacy: .private)")
            if status == nil {
                toggleError = AppModel.describe(error)
            }
        }
    }

    private func applyStatus(_ latest: DebugStatus) {
        withTransaction(Transaction(animation: nil)) {
            status = latest
            model.settingsCache.debugStatus = latest
            enabled = latest.enabled
            ttl = DebugTTL.inferred(from: latest)
            includeSnippets = latest.includeSnippets
        }
    }

    private func setDebugEnabled(_ next: Bool) {
        guard !controlsDisabled, next != enabled, let client = model.client else { return }
        let previous = enabled
        enabled = next
        savingToggle = true
        toggleError = nil
        let targetTTL = ttl
        let targetSnippets = includeSnippets
        Task {
            defer { savingToggle = false }
            do {
                let updated: DebugStatus
                if next {
                    updated = try await client.enableDebugMode(ttl: targetTTL, includeSnippets: targetSnippets)
                } else {
                    updated = try await client.disableDebugMode()
                }
                applyStatus(updated)
            } catch {
                withTransaction(Transaction(animation: nil)) {
                    enabled = previous
                    toggleError = L.t(
                        "Couldn't update Debug Mode: \(AppModel.describe(error))",
                        "切换调试模式失败：\(AppModel.describe(error))"
                    )
                }
            }
        }
    }

    private func setTTL(_ next: DebugTTL) {
        guard !controlsDisabled, enabled, next != ttl, let client = model.client else { return }
        let previous = ttl
        ttl = next
        savingToggle = true
        toggleError = nil
        let targetSnippets = includeSnippets
        Task {
            defer { savingToggle = false }
            do {
                let updated = try await client.enableDebugMode(ttl: next, includeSnippets: targetSnippets)
                applyStatus(updated)
            } catch {
                withTransaction(Transaction(animation: nil)) {
                    ttl = previous
                    toggleError = L.t(
                        "Couldn't update duration: \(AppModel.describe(error))",
                        "更新自动关闭时长失败：\(AppModel.describe(error))"
                    )
                }
            }
        }
    }

    private func setIncludeSnippets(_ next: Bool) {
        guard !controlsDisabled, enabled, next != includeSnippets, let client = model.client else { return }
        let previous = includeSnippets
        includeSnippets = next
        savingToggle = true
        toggleError = nil
        let targetTTL = ttl
        Task {
            defer { savingToggle = false }
            do {
                let updated = try await client.enableDebugMode(ttl: targetTTL, includeSnippets: next)
                applyStatus(updated)
            } catch {
                withTransaction(Transaction(animation: nil)) {
                    includeSnippets = previous
                    toggleError = L.t(
                        "Couldn't update snippet option: \(AppModel.describe(error))",
                        "更新脱敏片段选项失败：\(AppModel.describe(error))"
                    )
                }
            }
        }
    }

    private func exportBundle() {
        guard !exporting else { return }
        exporting = true
        exportError = nil
        exportNotice = nil
        Task {
            defer { exporting = false }
            switch await model.exportDiagnosticsBundle() {
            case .success(let res):
                exportNotice = L.t(
                    "Saved \(res.filename) (\(res.formattedBytes)) and revealed in Finder.",
                    "已导出 \(res.filename)（\(res.formattedBytes)），并在访达中显示。"
                )
                await refresh()
            case .failure(let error):
                exportError = L.t(
                    "Couldn't export bundle: \(AppModel.describe(error))",
                    "导出诊断包失败：\(AppModel.describe(error))"
                )
            }
        }
    }

    private func copySummary() {
        guard !copyingSummary else { return }
        copyingSummary = true
        copySummaryError = nil
        Task {
            defer { copyingSummary = false }
            switch await model.copyDiagnosticsSummary() {
            case .success:
                copiedSummary = true
                try? await Task.sleep(for: .seconds(2))
                copiedSummary = false
            case .failure(let error):
                copySummaryError = L.t(
                    "Couldn't copy summary: \(AppModel.describe(error))",
                    "复制诊断摘要失败：\(AppModel.describe(error))"
                )
            }
        }
    }

    private func copyConsolePredicate() {
        model.copy(MossLog.consolePredicate)
        copiedPredicate = true
        Task {
            try? await Task.sleep(for: .seconds(2))
            copiedPredicate = false
        }
    }

    private func clearLogs() {
        guard !cleaning, let client = model.client else { return }
        cleaning = true
        cleanError = nil
        cleanNotice = nil
        Task {
            defer { cleaning = false }
            do {
                let res = try await client.cleanDebugLogs(includeBundles: true)
                cleanNotice = L.t(
                    "Cleared \(res.removedFiles) files (freed \(res.formattedFreedBytes)).",
                    "已清理 \(res.removedFiles) 个文件（释放 \(res.formattedFreedBytes)）。"
                )
                await refresh()
            } catch {
                cleanError = L.t(
                    "Couldn't clear logs: \(AppModel.describe(error))",
                    "清理本地日志失败：\(AppModel.describe(error))"
                )
            }
        }
    }
}
