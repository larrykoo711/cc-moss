import AppKit
import MossKit
import SwiftUI

// MARK: - Archive and restart (T2.5, T2.6)

extension AppModel {
    /// Archived sessions after the state filter: none while one is set (a
    /// filter is about what's running now).
    var archivedShown: [Session] { stateFilter == nil ? archived : [] }

    /// Archived sessions that match the query.
    var archivedHits: [SearchHit] {
        guard stateFilter == nil else { return [] }
        return searchIndexes.archived(archived).search(query)
    }

    /// The provider line at the top, now.
    var providerState: ProviderBanner.State {
        if let id = providerPlanID, recoveryOperations[id] != nil || session(id)?.restartQueued == true { return .hidden }
        return providerBanner.state(sessions: sessions.filter { ProviderRecovery.state($0, confirmations: providerConfirmations) != nil })
    }

    /// Put a session that isn't running away in Archived.
    func archive(_ s: Session) {
        guard let client, permitsRecordTarget(s, action: .archive) else { return }
        Task {
            do {
                let results = try await client.archive([s.target])
                say(Archive.summary(results))
                report(.archive, refusals: results, among: [s])
            } catch {
                report(.archive, s, error: error)
            }
            refresh()
        }
    }

    /// First click on "End and Archive": ask.
    func askToEndAndArchive(_ s: Session) {
        guard Archive.endAllowed(s) else { return }
        form = nil
        closeGate.cancel()
        endArchiveGate.request(s)
    }

    /// Second click: end it, then archive it.
    func confirmEndAndArchive() {
        guard let s = endArchiveGate.confirm(), let client, permitsRecordTarget(s, action: .endAndArchive) else { return }
        Task {
            do {
                let results = try await client.archiveEnding([s.target])
                say(Archive.summary(results))
                report(.endAndArchive, refusals: results, among: [s])
            } catch {
                report(.endAndArchive, s, error: error)
            }
            refresh()
        }
    }

    /// Back into the list, at once.
    func unarchive(_ s: Session) {
        guard let client, permitsRecordTarget(s, action: .unarchive) else { return }
        Task {
            do {
                let results = try await client.unarchive([s.target])
                say(Archive.summary(results))
                report(.unarchive, refusals: results, among: [s])
            } catch {
                report(.unarchive, s, error: error)
            }
            refresh()
        }
    }

    /// Ask Moss to delete one for good; Moss asks you first, on its page (or in Terminal/Slack in Host mode).
    func cleanUp(_ s: Session) {
        handOffToMoss(Archive.cleanUpText(s.title), needsConfirmation: true)
    }

    /// Ask Moss to delete every archived session; Moss asks you first.
    func cleanUpAll() {
        handOffToMoss(Archive.cleanUpAllText, needsConfirmation: true)
    }

    /// Every single-session recovery goes through the same tokened operation.
    func restart(_ s: Session, applyingProvider: Bool = false, cancelling: Bool = false) {
        guard client != nil, let current = session(s.id), current.sessionId == s.sessionId else { return }
        guard permitsRecordTarget(current, action: .restart),
              cancelling || permitsLaunch(current, action: .restart) else { return }
        let intent: RecoveryIntent = cancelling ? .cancelQueue : applyingProvider ? .applyProvider : .restart
        guard let request = recoveryOperations.begin(current, intent: intent) else { return }
        showRecovery(current.id)
        runRecovery(request, session: current)
    }

    private func showRecovery(_ id: String) {
        selectedID = id
        providerPlanID = id
        replyOpenID = nil
    }

    private func runRecovery(_ request: RecoveryRequest, session original: Session) {
        guard let client else { return }
        Task {
            do {
                let results: [BatchResult]
                switch request.intent {
                case .restart: results = try await client.restart([request.target])
                case .applyProvider: results = try await client.applyProvider([request.target])
                case .cancelQueue: results = try await client.cancelRestart([request.target])
                case let .rebuild(plan): results = try await client.rebuildPane(plan)
                }
                recoveryOperations.complete(request, results: results, session: session(request.slotId))
            } catch {
                recoveryOperations.fail(request, notice: FailureNotice(action: .restart, subject: .init(original), error: error),
                    session: session(request.slotId))
            }
            refresh()
        }
    }

    func dismissRecovery(_ id: String) {
        recoveryOperations.dismiss(id)
        if providerPlanID == id { providerPlanID = nil }
    }

    func cancelRebuild() {
        if let id = providerPlanID { recoveryOperations.cancelConfirmation(id) }
        providerPlanID = nil
    }

    func confirmRebuild(_ id: String) {
        guard client != nil, let current = session(id) else {
            recoveryOperations.cancelConfirmation(id)
            return
        }
        guard permitsRecordTarget(current, action: .restart), permitsLaunch(current, action: .restart),
              let request = recoveryOperations.confirm(current) else { return }
        showRecovery(id)
        runRecovery(request, session: current)
    }

    /// Batch transport still gives each target exactly one operation state.
    func restartStale() {
        let targets = Restart.restartable(sessions)
        guard let client, !restartingAll, ProviderRecovery.canApplyAll(sessions, confirmations: providerConfirmations),
              targets.allSatisfy({ recoveryOperations[$0.id]?.isSubmitting != true }) else { return }
        guard targets.allSatisfy({ permitsLaunch($0, action: .restart) }) else { return }
        var requests: [(Session, RecoveryRequest)] = []
        for target in targets {
            if let request = recoveryOperations.begin(target, intent: .applyProvider) { requests.append((target, request)) }
        }
        guard !requests.isEmpty else { return }
        restartingAll = true
        if let first = requests.first { showRecovery(first.0.id) }
        Task {
            do {
                let results = try await client.restartStale()
                for (target, request) in requests {
                    let matching = results.filter {
                        $0.sessionId == target.sessionId
                            || ($0.sessionId == nil && ($0.name == target.target || $0.name == target.title))
                    }
                    recoveryOperations.complete(request, results: matching, session: session(target.id))
                }
            } catch {
                for (target, request) in requests {
                    recoveryOperations.fail(request, notice: FailureNotice(action: .restart, subject: .init(target), error: error),
                        session: session(request.slotId))
                }
            }
            restartingAll = false
            refresh()
        }
    }

}

/// "End “name” and put it in Archived?" with End and Archive / Cancel.
struct EndArchiveConfirmCard: View {
    @Bindable var model: AppModel
    let session: Session

    var body: some View {
        FormCard(title: Archive.endQuestion(session.title), icon: Icons.archive) {
            FormHint(text: Archive.endHint)
            HStack(spacing: 8) {
                Spacer()
                SoftButton(title: L.t("Cancel", "取消"), icon: "xmark", shortcut: "esc") { model.endArchiveGate.cancel() }
                SoftButton(title: L.t("End and Archive", "结束并归档"), icon: Icons.archive, prominent: true, shortcut: "↵") {
                    model.confirmEndAndArchive()
                }
            }
        }
    }
}

/// Native confirmation / reply card surfaced in Host mode when Moss replies to a
/// panel hand-off (e.g. `[[confirm: purge ...]]` + `[[buttons: 先留着]]`),
/// eliminating Terminal popups and dead jumps to the chatless Host dashboard.
struct HostMossReplyCard: View {
    @Bindable var model: AppModel
    let reply: MossMessage
    let inline: Bool
    @Environment(\.colorScheme) private var scheme

    init(model: AppModel, reply: MossMessage, inline: Bool = false) {
        self.model = model
        self.reply = reply
        self.inline = inline
    }

    private var needsDecision: Bool { !reply.buttons.isEmpty }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Image(systemName: needsDecision ? "questionmark.bubble.fill" : "checkmark.bubble.fill")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(Theme.brand)
                Text(needsDecision
                     ? L.t("Moss needs your OK", "Moss 等你确认")
                     : L.t("Moss replied", "Moss 回复"))
                    .font(.system(size: 13.5, weight: .semibold))
                    .lineLimit(1)
                Spacer(minLength: 8)
                Button {
                    model.dismissHostReply()
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 10, weight: .bold))
                        .foregroundStyle(.tertiary)
                        .frame(width: 22, height: 22)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PressStyle())
                .focusable(false)
                .accessibilityLabel(L.t("Dismiss", "关闭"))
            }

            Text(reply.shownText())
                .font(.system(size: 12.5))
                .foregroundStyle(.primary)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)

            HStack(spacing: 8) {
                Spacer(minLength: 0)
                if needsDecision {
                    // Secondary options first (e.g. "先留着"), primary confirm action last (prominent).
                    let buttons = reply.buttons
                    ForEach(Array(buttons.enumerated().reversed()), id: \.offset) { idx, label in
                        let isPrimary = idx == 0
                        SoftButton(
                            title: label,
                            icon: isPrimary ? "checkmark" : "xmark",
                            prominent: isPrimary
                        ) {
                            model.chooseHostReply(label, on: reply.id)
                        }
                    }
                } else {
                    SoftButton(title: L.t("Got it", "知道了"), icon: "checkmark", prominent: true, shortcut: "esc") {
                        model.dismissHostReply()
                    }
                }
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(inline ? (scheme == .dark ? Color.white.opacity(0.055) : Theme.raised(scheme)) : Theme.surface(scheme))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(
                    needsDecision ? Theme.brand.opacity(scheme == .dark ? 0.35 : 0.28) : Theme.hairline(scheme),
                    lineWidth: 1
                )
        )
        .shadow(color: .black.opacity(inline ? 0.04 : 0.16), radius: inline ? 6 : 16, y: inline ? 2 : 6)
        .padding(.horizontal, inline ? 0 : 12)
    }
}

// MARK: - Archived group

/// "Archived · 12" at the bottom of the list, folded by default. Open, each
/// row can be brought back or cleaned up; "Clean Up All" asks Moss.
struct ArchivedGroupHeader: View {
    @Bindable var model: AppModel
    let count: Int
    @State private var hovering = false
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(spacing: 6) {
            Button {
                model.archivedExpanded.toggle()
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: Icons.expand)
                        .font(.system(size: 9, weight: .bold))
                        .foregroundStyle(.tertiary)
                        .frame(width: 10)
                        .rotationEffect(.degrees(model.archivedExpanded ? 90 : 0))
                        .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: model.archivedExpanded)
                    Image(systemName: Icons.archive)
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(.tertiary)
                    Text(L.t("Archived", "已归档"))
                        .font(.system(size: Theme.FontSize.caption, weight: .medium))
                        .foregroundStyle(hovering ? .primary : .secondary)
                    CountChip(count: count)
                    Spacer(minLength: 4)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .frame(maxWidth: .infinity, minHeight: 30, alignment: .leading)
                .background(
                    RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous)
                        .fill(hovering ? Theme.hover(scheme) : .clear)
                )
                .contentShape(Rectangle())
            }
            .buttonStyle(RowPressStyle())
            .focusable(false)
            .delayedHover { hovering = $0 }
            .tip(L.t("Sessions put away. Bring one back any time.", "收起来的会话，随时可以拿回来。"))
            .accessibilityLabel(L.t("Archived, \(count)", "已归档 \(count) 个"))
            if model.archivedExpanded {
                QuietButton(title: L.t("Clean Up All", "全部清理"), icon: Icons.cleanUp) { model.cleanUpAll() }
                    .tip(L.t("Moss lists what goes and asks you first. Chats go to the Trash.",
                             "Moss 会列出要删的、先问你；对话记录进废纸篓。"))
                    .padding(.trailing, 4)
            }
        }
        .padding(.top, 6)
        .padding(.bottom, 2)
    }
}

/// While searching: above the archived sessions that match.
struct ArchivedResultsHeader: View {
    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: Icons.archive)
                .font(.system(size: 10, weight: .semibold))
                .foregroundStyle(.tertiary)
            Text(L.t("Archived", "已归档"))
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(.secondary)
        }
        .padding(.horizontal, 10)
        .padding(.top, 12)
        .padding(.bottom, 4)
    }
}

/// The small rounded count after a group's name, with an optional state dot.
struct CountChip: View {
    let count: Int
    var dot: Color? = nil

    var body: some View {
        HStack(spacing: 4) {
            if let dot {
                Circle()
                    .fill(dot)
                    .frame(width: 5.5, height: 5.5)
            }
            Text("\(count)")
                .font(.system(size: 11, weight: .semibold, design: .rounded))
                .monospacedDigit()
                .foregroundStyle(.secondary)
        }
        .padding(.horizontal, 6.5)
        .frame(height: 17)
        .background(Capsule().fill(Color.primary.opacity(0.07)))
    }
}

// MARK: - Provider banner

/// After a provider switch: changed settings, pending application, or queued work. Closes with ×,
/// and goes by itself 10 minutes after the switch.
struct ProviderBannerView: View {
    @Bindable var model: AppModel
    let state: ProviderBanner.State
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var restart: Bool { if case .needsRestart = state { true } else { false } }
    /// "Restart All" only while something can be restarted from here.
    private var restartable: Bool {
        guard case let .needsRestart(n, _) = state, n > 0 else { return false }
        return ProviderRecovery.canApplyAll(model.sessions, confirmations: model.providerConfirmations)
    }
    private var tint: Color { restart ? Theme.amber : .blue }

    var body: some View {
        HStack(spacing: 10) {
            ZStack {
                RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous).fill(tint.opacity(scheme == .dark ? 0.22 : 0.14))
                Image(systemName: restart ? Icons.providerRestart : Icons.provider)
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(tint)
            }
            .frame(width: 24, height: 24)
            .accessibilityHidden(true)
            Text(ProviderBanner.text(state) ?? "")
                .font(.system(size: 12.5, weight: .medium))
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 6)
            if restartable {
                if model.restartingAll {
                    Text(L.t("Working…", "处理中…")).font(.system(size: 12))
                } else {
                    SoftButton(title: L.t("Apply and Restart All", "全部应用并重开"), icon: Icons.restart, prominent: true) {
                        model.restartStale()
                    }
                    .tip(L.t("Each one restarts where it is and carries on. Busy ones wait for their turn to end.",
                              "每个都在原地重开、接着聊；在忙的等这一轮结束。"))
                }
            }
            Button {
                if reduceMotion { model.providerBanner.dismiss() } else { withAnimation(.easeOut(duration: 0.15)) { model.providerBanner.dismiss() } }
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 9.5, weight: .bold))
                    .foregroundStyle(.tertiary)
                    .frame(width: 20, height: 20)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PressStyle())
            .focusable(false)
            .accessibilityLabel(L.t("Close", "关闭"))
        }
        .padding(.leading, 10)
        .padding(.trailing, 6)
        .padding(.vertical, 8)
        .frame(minHeight: 44)
        .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(tint.opacity(scheme == .dark ? 0.14 : 0.08)))
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(tint.opacity(0.18)))
    }
}
