import Foundation
import MossKit

/// Talking to Moss from the panel (T2.3). Everything goes through the CLI:
/// `moss status --json` and `moss chat --json` to read, `moss say` to send.
extension AppModel {
    /// Explicit read of Moss's status and conversation (panel send,
    /// "Load earlier", off-screen render): always runs regardless of
    /// whether the panel is currently visible.
    func loadMoss() async {
        mossForceChat = true
        await mossFlight.request()
    }

    /// Explicit status-only refresh (Settings, Welcome, Host mode setup):
    /// always fetches `moss status --json`, and only reads `moss chat` if the
    /// refreshed mode & policy call for it (never unnecessarily forking
    /// `moss chat` in Host mode).
    func refreshMossStatus() async {
        mossForceStatus = true
        await mossFlight.request()
    }

    /// Background/automatic Moss sync (from `load()`, `moss/chat.jsonl`
    /// watcher, tab switch, or the on-screen 3s poll): obeys `MossReadPolicy`
    /// so off-screen Slack chatter does not fork `moss status` / `moss chat`.
    func syncMoss() async {
        await mossFlight.request()
    }

    /// One read of Moss's status and conversation via `MossReadPolicy.execute`.
    /// Runs `mossStatus()` + `mossChat()` concurrently in Steward steady state while
    /// preserving Host zero-chat and mode-transition safety.
    func readMoss() async {
        guard let client else {
            lastMossStatusError = L.t("The app can't find cc-moss in Terminal.", "找不到终端里的 cc-moss。")
            return
        }
        let forceChat = mossForceChat
        mossForceChat = false
        let forceStatus = mossForceStatus || forceChat
        mossForceStatus = false
        let justOpened = panelOpeningMossSync
        panelOpeningMossSync = false
        let limit = mossLimit
        let capturedDirtyVersion = mossChatDirtyVersion
        let input = MossReadInput(
            panelShown: panelShown,
            onMossPage: page == .moss,
            hasLoaded: mossDesk.loaded,
            hasStatus: mossDesk.status != nil,
            chatDirty: mossChatDirty,
            awaitingPanelReply: mossDesk.hasPendingPanelReplies,
            panelJustOpened: justOpened,
            isHostMode: mossDesk.status?.mode == .host,
            forceStatus: forceStatus,
            forceChat: forceChat
        )
        let outcome = await MossReadPolicy.execute(
            input: input,
            fetchStatus: {
                do {
                    return .success(try await client.mossStatus())
                } catch {
                    return .failure(await MainActor.run { Self.describe(error) })
                }
            },
            fetchChat: {
                try? await client.mossChat(limit: limit)
            }
        )
        guard outcome.didRun else { return }
        lastMossLoad = Date()
        if outcome.statusAttempted {
            if let status = outcome.status {
                let previousStatus = mossDesk.status
                lastMossStatusError = nil
                mossDesk.update(status: status)
                if panelShown, page == .moss, previousStatus != status {
                    requestPanelResize()
                }
            } else if let error = outcome.statusError {
                lastMossStatusError = error
            }
        }
        let nextDirty = MossReadPolicy.resolveChatDirty(
            currentDirty: mossChatDirty,
            capturedVersion: capturedDirtyVersion,
            currentVersion: mossChatDirtyVersion,
            outcome: outcome
        )
        if nextDirty {
            if !mossChatDirty {
                markMossChatDirty()
            }
        } else {
            mossChatDirty = false
        }
        guard let chat = outcome.appliedChat else { return }
        mossLoaded = chat.messages.count
        let messageCountBefore = mossDesk.messages.count
        let newestBefore = mossDesk.chat.last { $0.from == .moss }?.id
        let replies = mossDesk.update(chat: chat, limit: limit)
        // Moss said something new: Claude Code has a new guess at your answer.
        if mossOnScreen, !isMossHostMode,
           mossDesk.chat.last(where: { $0.from == .moss })?.id != newestBefore {
            fetchMossSuggestion()
        }
        if mossOnScreen, !isMossHostMode { mossDesk.markRead() }
        if mossOnScreen, mossDesk.messages.count != messageCountBefore {
            requestPanelResize()
        }
        if !replies.isEmpty {
            if isMossHostMode, let latest = replies.last {
                hostReplyBusy = false
                hostPendingReply = latest
                if latest.buttons.isEmpty {
                    // Completion reply (e.g. after confirming an archive purge): refresh list right away.
                    refresh()
                }
            }
            onMossReplies?(replies)
        }
    }

    /// What the top of the conversation offers.
    var mossTop: MossPaging.Top { MossPaging.top(limit: mossLimit, loaded: mossLoaded) }

    /// "Load earlier": 20 more, up to 100.
    func loadEarlierMoss() async {
        guard let next = MossPaging.next(after: mossLimit) else { return }
        mossLimit = next
        await loadMoss()
    }

    /// You're looking at the Moss page right now.
    var mossOnScreen: Bool { panelShown && page == .moss }

    /// True when Moss is running in Host mode (`moss-kube`), where the panel
    /// renders the operational dashboard instead of inline chat bubbles.
    var isMossHostMode: Bool { mossDesk.status?.mode == .host }

    /// The rail's "Moss", and where an answer's alert leads.
    func showMoss() {
        page = .moss
        if panelShown && !isMossHostMode { mossDesk.markRead() }
        if !mossGuideSeen {
            mossGuideSeen = true
            if quickPersist { MossGuide.markSeen() }
        }
    }

    /// Hand a prompt from a panel action (`askMossToFind`, `askMossToFix`,
    /// `cleanUp`, `cleanUpAll`) to Moss. In Steward mode this switches to
    /// the Moss chat; in Host mode it delegates silently to Moss in the
    /// background (never popping open Terminal) and surfaces Moss's reply /
    /// confirmation buttons in a native panel card as soon as Moss answers.
    func handOffToMoss(_ text: String, needsConfirmation: Bool = false) {
        guard !interactionFrozen else {
            if let hint = networkFreezeHint { say(hint) }
            return
        }
        if isMossHostMode {
            // Host mode skips startup `mossChat`, so prime the reply watch before sending
            // so even a fast reply on the first fetch surfaces to the confirmation card.
            mossDesk.watch.primeIfUnprimed()
            hostPendingReply = nil
            hostReplyBusy = true
            sayToMoss(text)
            if needsConfirmation {
                say(L.t("Sent to Moss — a confirmation card will appear shortly…",
                        "已交给 Moss 分析，稍后会弹出确认卡片…"))
            } else {
                say(L.t("Sent to Moss — reply will appear shortly…",
                        "已交给 Moss 处理，稍后会返回结果…"))
            }
        } else {
            sayToMoss(text)
            showMoss()
        }
    }

    /// Answer a Host-mode Moss confirmation card button (`[[confirm:]]` / `[[buttons:]]`),
    /// sending the exact button label via `cc-moss moss say` so `act.rs` consent checks pass.
    func chooseHostReply(_ reply: String, on messageID: String) {
        hostPendingReply = nil
        hostReplyBusy = true
        say(L.t("Confirmed — Moss is handling it…", "已确认，Moss 正在处理…"))
        chooseForMoss(reply, on: messageID)
    }

    /// Dismiss the current Host-mode Moss confirmation / reply card without replying.
    func dismissHostReply() {
        hostPendingReply = nil
        hostReplyBusy = false
    }

    /// Send something to Moss; the conversation is read again once cc-moss
    /// has it, so the message shows as logged.
    func sayToMoss(_ text: String) {
        guard !interactionFrozen else {
            if let hint = networkFreezeHint { say(hint) }
            return
        }
        noteQuickUse(text)
        // The guess was for what you'd say now; you've said something, and
        // an answer still on its way is for the old turn.
        mossGuess.sent()
        Task {
            await mossDesk.send(text)
            // Only Moss changed: read it, not the sessions and questions too.
            await loadMoss()
        }
    }

    func chooseForMoss(_ reply: String, on message: String) {
        guard !interactionFrozen else {
            if let hint = networkFreezeHint { say(hint) }
            return
        }
        noteQuickUse(reply)
        Task {
            await mossDesk.choose(reply, on: message)
            await loadMoss()
        }
    }

    func doMoss(_ action: MossAction) {
        noteQuickUse(action.text())
        Task {
            await mossDesk.perform(action)
            await loadMoss()
        }
    }

    /// Ask Claude Code (through cc-moss) what you'd likely say to Moss next:
    /// off the main thread, 1.5 s at most; nothing if it has no guess.
    func fetchMossSuggestion() {
        // Moss's turn is its newest reply; mid-turn there's nothing to ask.
        let marker = mossDesk.chat.last { $0.from == .moss }?.id ?? "none"
        let ticket = mossGuess.begin(marker: marker)
        if let demo = demoMossSuggestion {
            mossGuess.offer(demo, for: ticket)
            return
        }
        guard panelShown, !isMossHostMode, let moss else { return }
        let busy = mossDesk.activity == .thinking
        let handle = moss.handle
        Task { mossGuess.offer(await suggestion(key: "moss", marker: marker, busy: busy, handle: handle), for: ticket) }
    }

    /// Claude Code's suggestion for a session, through the cache: asked only
    /// when its turn changed or the last answer lapsed; "none" asked again
    /// at 2 s and 6 s after the turn's first try.
    func suggestion(key: String, marker: String, busy: Bool, handle: String) async -> String? {
        guard let client, cliCapabilities.resolvesRecordTargets else { return nil }
        return await SuggestionAsk.run(
            lookup: { suggestionCache.lookup(key, marker: marker, busy: busy, now: Date()) },
            ask: { await client.suggest(handle) },
            store: { suggestionCache.store(key, marker: marker, value: $0, now: Date()) },
            forget: { suggestionCache.forget(key) },
            waitUntil: { due in try? await Task.sleep(for: .seconds(max(0, due.timeIntervalSinceNow))) })
    }

    /// A session's turn marker: its last activity.
    func suggestion(for s: Session) async -> String? {
        await suggestion(key: s.id, marker: "\(s.lastActiveAt.timeIntervalSince1970)", busy: ReplyLine.busy(s), handle: s.handle)
    }

    /// One of the quick bar's items.
    func doQuick(_ item: MossQuickItem) {
        mossQuickOpen = false
        sayToMoss(item.text())
    }

    /// Something was sent: if it's a quick-bar item (by button, the "⋯"
    /// list, a typed slash command or a suggested reply), count the use.
    func noteQuickUse(_ text: String) {
        defer { quickSends += 1 }
        guard let item = MossQuick.item(sent: text) else { return }
        quickUses = MossQuickLog.adding(item.id, at: Date(), to: quickUses)
        if quickPersist { MossQuickLog.save(quickUses) }
    }

    /// What's going on right now, for the quick bar's order.
    var quickContext: MossQuick.Context {
        let messages = mossDesk.messages
        return MossQuick.Context(queueHasItems: queueCount > 0,
                                 anyInterrupted: sessions.contains { $0.state == .interrupted },
                                 usageHot: MossQuick.usageHot(in: messages),
                                 mossPicks: MossQuick.mossPicks(pin: mossDesk.pin, in: messages, now: L.clock()))
    }

    /// The quick bar's items for this account and backend, everything included.
    var quickItems: [MossQuickItem] {
        MossQuick.items(account: mossDesk.status?.account ?? .unknown,
                        backend: mossDesk.status?.backend ?? .claude)
    }

    func resendToMoss(_ id: String) {
        Task {
            await mossDesk.resend(id)
            refresh()
        }
    }

    /// Moss's terminal, opened like any session's; false when it can't be.
    var canOpenMoss: Bool {
        guard let moss else { return false }
        return moss.inTmux && moss.state != .interrupted
    }

    func openMoss(done: (@MainActor (Bool) -> Void)? = nil) {
        guard let moss, canOpenMoss else { done?(false); return }
        open(moss, done: done)
    }

    /// Moss's own tmux window (`cc-moss moss attach`), in the chosen terminal:
    /// it works before Moss is in the session list too, as when it is stuck
    /// on a choice while it starts (F59).
    func openMossWindow(done: (@MainActor (Bool) -> Void)? = nil) {
        let command = MossBlockedNotice.command(cli: client?.executable ?? "cc-moss")
        let terminal = terminals.current, style = terminals.openStyle
        Task {
            if let failure = await Opener.run(command: command, in: terminal, style: style) {
                copy(failure.command)
                say(L.t("Couldn't open \(failure.terminalName). The command is on your clipboard.",
                        "没能打开\(failure.terminalName)。命令已经复制好了。"))
                done?(false)
            } else {
                done?(true)
            }
        }
    }

    /// Launches the chosen coding assistant in the user's terminal so they can
    /// finish signing in before switching Moss over to it.
    func openAgentLogin(_ agent: AgentKind) {
        let command = agent == .agy ? "agy" : "claude"
        let terminal = terminals.current, style = terminals.openStyle
        Task {
            if let failure = await Opener.run(command: command, in: terminal, style: style) {
                copy(failure.command)
                say(L.t("Couldn't open \(failure.terminalName). The command is on your clipboard.",
                        "没能打开\(failure.terminalName)。命令已经复制好了。"))
            }
        }
    }
}
