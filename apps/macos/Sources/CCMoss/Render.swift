#if DEBUG
import AppKit
import MossKit
import SwiftUI

/// Off-screen rendering of the panel for screenshots.
///
///   CCMoss --render out.png --demo sessions.json [--dark] [--query q]
///          [--filter working|waiting|interrupted] [--select <id>] [--hover]
///          [--menu full|more|app] [--click x,y [--command key]]
///          [--now 2026-10-16T12:00:00Z]
///          [--terminals terminal,ghostty] [--problem denied|failed]
///          [--update <version> [--changelog <file> --whats-new <version>]] [--update-bubble <version>]
///          [--said <find --json file>] [--expand-older] [--expand-archived] [--provider live|restart [--provider-host h]] [--restarting <id>] [--provider-plan SLOT] [--provider-card-width N] [--restart-result starting|queued|refused|restarted] [--restore working|done|partial] [--failure <id>:<reason>]
///          [--form new|note|close|message|rename|end-archive [--form-name <name>]]
///          [--access-lost] [--folders [query]] [--archive-action unarchive|clean-all|restart-stale [--action-session <id>]]
///          [--settings general|menuBar|mo|notifications|shortcuts|permissions|moss|slack|about [--daemon running|stopped|unknown] [--moss running|restarted|off|failing|nodaemon] [--moss-backend claude|agy] [--moss-mode steward|host] [--moss-tcc-missing] [--slack-connected|--slack-disconnected|--slack-keychain-locked] [--grants mixed|allowed] [--aliases <alias ls --json file>] [--auth allowed|denied|unavailable] [--pet-on [--voice off|chime|speak]] [--height pt]]
///          [--asks <ask list --json file> [--ask <id>[,<id>…]] [--choose <label>]… [--write [text]] [--focus <id>]
///                  [--page queue] [--waiting-input <session id>] [--active-tasks <id>:<bg>,<subagent>,<cron>]… [--bubble <id>] [--hover-option <label>] [--answer answered|late|not-waiting|refused]
///                  [--click x,y]] [--press x,y [--command k]]
///          [--moss-guide] [--host-sheet] [--page moss [--moss-chat <moss chat --json file>] [--moss running|thinking|waiting|queued|stuck|blocked|api|off|offline|failing|nodaemon] [--moss-backend claude|agy] [--moss-mode steward|host] [--moss-tcc-missing] [--moss-typing [text]]]
///
/// `--asks`: the answer area from demo questions (`--ask` keeps one). `--click x,y` clicks the
/// rendered panel at that point (points from its top-left corner) before the picture is taken, and
/// prints every `cc-moss ask answer` the click caused; nothing runs, the commands are only printed.
enum Render {
    /// Synthetic draggable targets for off-screen screenshots where the executable
    /// runs outside a packaged `.app` bundle. Uses public-safe standard paths only.
    static let demoDragTargets: [PermissionDragTarget.Kind: PermissionDragTarget] = [
        .accessibility: PermissionDragTarget(
            kind: .accessibility,
            availability: .draggable(URL(fileURLWithPath: "/Applications/cc-moss.app")),
            isAppBundleTarget: true
        ),
        .fullDiskAccess: PermissionDragTarget(
            kind: .fullDiskAccess,
            availability: .draggable(URL(fileURLWithPath: "/Applications/cc-moss.app")),
            isAppBundleTarget: true
        ),
    ]

    /// `--terminals a,b`: pretend only these are installed (real icons);
    /// the choice is never saved.
    @MainActor static func terminals(_ args: [String]) -> TerminalPrefs {
        let defaults = UserDefaults(suiteName: "cc-moss-render") ?? .standard
        defaults.removeObject(forKey: "terminal")
        guard let i = args.firstIndex(of: "--terminals"), i + 1 < args.count else {
            return TerminalPrefs(defaults: defaults)
        }
        let list = args[i + 1].split(separator: ",").compactMap { Terminal(rawValue: String($0)) }
        return TerminalPrefs(catalog: .only(list), defaults: defaults)
    }

    @MainActor static func run(out: String, args: [String]) {
        func value(_ flag: String) -> String? {
            guard let i = args.firstIndex(of: flag), i + 1 < args.count else { return nil }
            return args[i + 1]
        }
        func values(_ flag: String) -> [String] {
            var out: [String] = []
            var i = 0
            while i + 1 < args.count {
                if args[i] == flag {
                    out.append(args[i + 1])
                    i += 2
                } else {
                    i += 1
                }
            }
            return out
        }
        if let state = value("--icon") {
            icon(state, args: args, out: out)
            return
        }
        if args.contains("--brand-showcase") {
            _ = NSApplication.shared
            NSApp.setActivationPolicy(.prohibited)
            drawBrandShowcase(dark: args.contains("--dark"), out: out)
            exit(0)
        }
        guard let demo = value("--demo"), var data = FileManager.default.contents(atPath: demo) else {
            FileHandle.standardError.write(Data("--render needs --demo <ls --json file>\n".utf8))
            exit(2)
        }
        if args.contains("--mix-agents") {
            data = DemoRunner.withMixedAgents(data)
        }
        if let now = value("--now"), let date = ISO8601DateFormatter().date(from: now) {
            L.clock = { date }
        }
        _ = NSApplication.shared
        NSApp.setActivationPolicy(.prohibited)
        var askData = value("--asks").flatMap { FileManager.default.contents(atPath: $0) }
        if let keep = value("--ask"), let data = askData { askData = DemoRunner.keep(keep, in: data) }
        let mossChat = value("--moss-chat").flatMap { FileManager.default.contents(atPath: $0) }
        let mossBackend = AgentKind(config: value("--moss-backend"))
        let mossMode = MossMode(config: value("--moss-mode"))
        let mossTccAccess: Bool? = args.contains("--moss-tcc-missing") ? false : nil
        let runner = DemoRunner(sessions: value("--page") == "moss" || args.contains("--moss") ? DemoRunner.withMoss(data) : data, asks: askData,
                                answer: value("--answer"), mossChat: mossChat, moss: value("--moss"),
                                mossBackend: mossBackend.rawValue, mossMode: mossMode.rawValue, mossTccAccess: mossTccAccess,
                                restartResult: value("--restart-result"), rebuildResult: value("--rebuild-result"),
                                queueReason: value("--queue-reason"), cancelReason: value("--cancel-reason"),
                                restartDelay: value("--restart-delay").flatMap(Double.init) ?? 0,
                                rebuildDelay: value("--rebuild-delay").flatMap(Double.init) ?? 0,
                                restoreReason: value("--restore-reason"),
                                said: value("--said").flatMap { FileManager.default.contents(atPath: $0) },
                                defaultAgent: value("--default-agent") ?? AgentKind.claude.rawValue)
        ClickTargets.shared.enabled = args.contains("--click")
        let model = AppModel(client: MossClient(executable: "/demo/cc-moss", runner: runner), terminals: terminals(args), providerDefaults: nil)
        let done = DispatchSemaphore(value: 0)
        Task { @MainActor in
            await model.loadNow()
            await model.loadDefaultAgent()
            if let action = value("--directory-action"), let session = value("--action-session").flatMap(model.session) ?? model.sessions.first {
                switch action {
                case "restore": model.restore(session)
                case "restore-all": model.restoreAll()
                case "restart": model.restart(session)
                case "adopt": model.adopt(session)
                default: break
                }
                // `--restore-renew SLOT`: that slot gets a new conversation after the click, before its turn.
                if let slot = value("--restore-renew"), let i = model.sessions.firstIndex(where: { $0.id == slot }) {
                    model.sessions[i].sessionId = "99999999-9999-4999-8999-999999999999"
                }
                try? await Task.sleep(for: .milliseconds(300))
                print("directory-action: \(action); launch-calls=\(await runner.launchCalls.count); why=\(model.failures.current?.why ?? "none")")
                for (id, failure) in model.restoreFlow.failures.sorted(by: { $0.key < $1.key }) {
                    print("restore-failure: \(id) \(failure.reasonCode ?? "none") \(failure.message ?? "")")
                }
                for notice in model.failures.list { print("restore-notice: \(notice.subject?.name ?? "-") \(notice.why)") }
                if let summary = model.restoreSummary { print("restore-summary: \(summary.title)") }
            }
            // `--archive-action unarchive|clean-all|restart-stale [--action-session <id>]`: the
            // archive group's and the provider banner's buttons, pressed in this process; prints
            // the commands they sent and where the panel ended up.
            if let action = value("--archive-action") {
                let archived = { model.archived.count }
                let before = archived()
                switch action {
                case "unarchive":
                    let id = value("--action-session")
                    if let s = model.archived.first(where: { id == nil || $0.id == id }) {
                        model.unarchive(s)
                    }
                case "clean-all": model.cleanUpAll()
                case "restart-stale": model.restartStale()
                default: break
                }
                try? await Task.sleep(for: .milliseconds(600))
                await model.loadNow()
                print("archive-action: \(action); archived=\(before)->\(archived()); page=\(model.page); notice=\(model.notice ?? "none"); failure=\(model.failures.current?.why ?? "none")")
                for s in Restart.stale(model.sessions) {
                    print("recovery: \(s.id) \(model.recoveryOperations[s.id]?.title ?? "none")")
                }
            }
            if let id = value("--waiting-input"), let i = model.sessions.firstIndex(where: { $0.id == id }) {
                model.sessions[i].attention = "input"
            }
            // `--waiting-attention 01A:permission,01B:question`: mark sessions as needing you for triage renders.
            if let spec = value("--waiting-attention") {
                for pair in spec.split(separator: ",") {
                    let parts = pair.split(separator: ":", maxSplits: 1)
                    guard parts.count == 2 else { continue }
                    let id = String(parts[0])
                    let kind = String(parts[1])
                    if let i = model.sessions.firstIndex(where: { $0.id == id }) {
                        model.sessions[i].attention = kind
                    }
                }
            }
            // `--active-tasks 01A:0,2,0`: attach active background/subagent/cron counts for badge renders (repeatable).
            for spec in values("--active-tasks") {
                for entry in spec.split(separator: ";") {
                    let parts = entry.split(separator: ":", maxSplits: 1)
                    guard parts.count == 2 else { continue }
                    let id = String(parts[0])
                    let counts = parts[1].split(separator: ",").compactMap { Int($0) }
                    guard counts.count == 3 else { continue }
                    let tasks = ActiveTasks(background: counts[0], subagent: counts[1], cron: counts[2])
                    if let i = model.sessions.firstIndex(where: { $0.id == id }) {
                        model.sessions[i].activeTasks = tasks
                    } else if let i = model.archived.firstIndex(where: { $0.id == id }) {
                        model.archived[i].activeTasks = tasks
                    }
                }
            }
            prepareAsks(model, args: args)
            OptionButton.renderHovered = value("--hover-option")
            // `--update-bubble 0.3.2`: Mo's message about a newer version.
            if let v = value("--update-bubble") {
                let message = PetMessage(UpdateTips.alert(version: v, id: 1, at: Date()))
                let box = PetMessageBox(message: message, text: message.text(names: [v]), animate: false)
                drawView(box.padding(28).fixedSize(), dark: args.contains("--dark"), out: out)
                exit(0)
            }
            if let id = value("--bubble") {
                // With `--ask <id>` as well, `--choose` works on the bubble's card.
                prepareAsks(model, args: args)
                drawBubble(model: model, askId: id, dark: args.contains("--dark"), out: out)
                exit(0)
            }
            if value("--page") == "queue" { model.showQueue() }
            // `--moss-guide`: Moss's status read on another page, its page never
            // opened, so the rail points at it (F3).
            if args.contains("--moss-guide") {
                model.mossGuideSeen = false
                await model.loadMoss()
            }
            if value("--page") == "moss" {
                model.showMoss()
                // `--moss-limit 100`: as if "Load earlier" had been clicked up to there;
                // `--moss-top`: scrolled up to the oldest message read.
                if let limit = value("--moss-limit").flatMap(Int.init) {
                    model.mossLimit = limit
                    await model.loadMoss()
                }
                model.mossStartAtTop = args.contains("--moss-top")
                // `--moss-new-below N`: scrolled up, N new messages below.
                model.demoNewBelow = value("--moss-new-below").flatMap(Int.init)
                // `--moss-suggestion "<text>"`: Claude Code's guess at your reply to Moss.
                if let guess = value("--moss-suggestion") {
                    model.demoMossSuggestion = guess
                    model.fetchMossSuggestion()
                }
                model.mossTyping = args.contains("--moss-typing")
                // `--moss-typing "/"`: with that typed (a slash shows the command list).
                if let typed = value("--moss-typing"), !typed.hasPrefix("--") { model.mossDraft = typed }
                // `--moss-quick-uses '/usage:5,waiting:2'`: the quick bar as if those were
                // sent that often lately (nothing is saved); `--moss-quick-open`: its "⋯" list.
                model.quickPersist = false
                model.quickUses = Self.quickUses(value("--moss-quick-uses") ?? "")
                model.mossQuickOpen = args.contains("--moss-quick-open")
            }
            model.query = value("--query") ?? ""
            // The closed sessions a search reads come in a moment later: wait for them.
            for _ in 0..<20 where model.searching && (model.closedPool ?? []).isEmpty {
                try? await Task.sleep(nanoseconds: 50_000_000)
            }
            // And what was said (F44), asked a moment after typing stops.
            for _ in 0..<40 where SaidSearch.asks(model.query) && model.saidResult == nil {
                try? await Task.sleep(nanoseconds: 50_000_000)
            }
            switch value("--filter") {
            case "needsYou", "needs-you": model.stateFilter = .needsYou
            case "working": model.stateFilter = .working
            case "waiting": model.stateFilter = .waiting
            case "interrupted": model.stateFilter = .interrupted
            default: break
            }
            if args.contains("--expand-older") { model.olderExpanded = true }
            // `--waiting-receipt N`: the Moss page just after its waiting card's
            // last N requests were handled ("Handled N just now").
            if let n = value("--waiting-receipt").flatMap(Int.init) {
                model.waitingReceipt.update((0..<n).map { .ask("demo-\($0)") })
                model.waitingReceipt.update([])
                model.demoKeepsReceipt = true
            }
            // `--notice <action>:<reason> [--notice-on <id>] [--notice-more N]`: a failed
            // action's notice at the bottom (F25), about that session (else the first
            // interrupted one), with N older ones behind it.
            if let spec = value("--notice"), let cut = spec.firstIndex(of: ":") {
                let action = FailureNotice.Action(rawValue: String(spec[..<cut])) ?? .restore
                let reason = String(spec[spec.index(after: cut)...])
                let s = value("--notice-on").flatMap { id in model.sessions.first { $0.id == id } }
                    ?? model.sessions.first { $0.state == .interrupted }
                for i in 0..<(value("--notice-more").flatMap(Int.init) ?? 0) {
                    model.report(FailureNotice(id: "older-\(i)", action: .archive, subject: s.map(FailureNotice.Subject.init)))
                }
                model.report(FailureNotice(action: action, subject: s.map(FailureNotice.Subject.init), reason: reason,
                                           message: reason == "ambiguous" ? nil : L.t("no such file or directory", "没有那个文件或目录"),
                                           candidates: reason == "ambiguous" ? ["fix-invoice (01c0c1d2)", "fix-invoice (7a3e90b1)"] : []))
            }
            // `--waiting-open <id>`: that session's waiting row opened (the full question).
            if let id = value("--waiting-open") { model.demoWaitingOpen = [id] }
            // `--expand-archived`: the "Archived" group open.
            if args.contains("--expand-archived") { model.archivedExpanded = true }
            // `--provider live|restart [--provider-host h]`: a provider switch a minute ago;
            // `restart`: some sessions can't pick it up without a restart.
            if let kind = value("--provider") {
                let host = value("--provider-host") ?? "api.example.com"
                model.providerBanner.take([SessionEvent(seq: 1, slotId: "", kind: ProviderChange.kind, at: L.clock().addingTimeInterval(-60),
                                                        provider: ProviderChange(host: host, live: kind != "restart"))])
            }
            if let id = value("--provider-plan"), let session = model.session(id) {
                model.toggleProviderPlan(session)
            }
            // `--restarting <id>`: that row restarting right now.
            if let id = value("--restarting"), let session = model.session(id) {
                _ = model.recoveryOperations.begin(session, intent: .restart)
                model.providerPlanID = id
            }
            if let id = value("--provider-plan"), let session = model.session(id), let action = value("--provider-action") {
                switch action {
                case "apply": model.restart(session, applyingProvider: true)
                case "cancel": model.restart(session, cancelling: true)
                case "restart": model.restart(session)
                case "keep": model.keepProviderSelection(session)
                default: break
                }
                try? await Task.sleep(nanoseconds: 200_000_000)
                print("provider-action: \(action); operation: \(model.recoveryOperations[id]?.title ?? "none"); loading: \(model.recoveryOperations[id]?.isSubmitting == true); notice: \(model.notice ?? "none"); global-failure: \(model.failures.current?.message ?? "none")")
                if args.contains("--rebuild-busy"), let index = model.sessions.firstIndex(where: { $0.id == id }) {
                    model.sessions[index].busy = true
                }
                if let rebuild = value("--rebuild-action") {
                    if rebuild == "cancel" { model.cancelRebuild() }
                    if rebuild == "confirm" { model.confirmRebuild(id) }
                    try? await Task.sleep(nanoseconds: 200_000_000)
                    print("rebuild-action: \(rebuild); operation: \(model.recoveryOperations[id]?.title ?? "none"); loading: \(model.recoveryOperations[id]?.isSubmitting == true); pending: \(model.recoveryOperations[id]?.confirmation != nil); notice: \(model.notice ?? "none"); global-failure: \(model.failures.current?.message ?? "none")")
                }
            }
            if args.contains("--recovery-dismiss"), let id = value("--provider-plan") {
                model.dismissRecovery(id)
                print("recovery-dismissed: operation: \(model.recoveryOperations[id]?.title ?? "none")")
            }
            if let width = value("--provider-card-width").flatMap(Double.init),
               let id = value("--provider-plan"), let session = model.session(id) {
                drawView(ProviderRecoveryView(model: model, session: session)
                    .padding(.top, 12).frame(width: width).fixedSize(horizontal: false, vertical: true),
                    dark: args.contains("--dark"), out: out)
                exit(0)
            }
            switch value("--restore") {
            case "working": _ = model.restoreFlow.begin(.all(model.restoreGroups.recent.map(\.id)))
            case "starting": model.restoreSummary = RestoreSummary(restored: 0, failed: 0, starting: 2)
            case "mixed": model.restoreSummary = RestoreSummary(restored: 1, failed: 1, starting: 1)
            case "done": model.restoreSummary = RestoreSummary(restored: 2, failed: 0)
            case "partial": model.restoreSummary = RestoreSummary(restored: 1, failed: 1)
            default: break
            }
            var sourceFixtureID = value("--restore-source-plan")
            if let failure = value("--failure"), let cut = failure.firstIndex(of: ":") {
                let id = String(failure[..<cut])
                let reason = RestoreReason(rawValue: String(failure[failure.index(after: cut)...])) ?? .other
                _ = model.restoreFlow.begin(.one(id))
                model.restoreFlow.finish(.one(id), report: RestoreReport(results: [RestoreResult(id: id, name: id, ok: false, reason: reason)]))
                sourceFixtureID = id
            }
            if let id = sourceFixtureID, let session = model.session(id) {
                let reason = model.restoreFlow.failures[id]?.reason ?? session.restoreSource?.issue
                model.restoreSourceFlow.offer(session, reason: reason)
                model.selectedID = id
                switch value("--restore-source-choice") {
                case "default":
                    if let ticket = model.restoreSourceFlow[id]?.ticket {
                        model.showRestoreSourceOptions(ticket)
                        model.chooseRestoreDefault(ticket)
                    }
                case "directory":
                    if let ticket = model.restoreSourceFlow.beginPicker(current: session, reason: reason) {
                        _ = model.restoreSourceFlow.receiveDirectory(value("--restore-source-path") ?? "/Users/demo/configuration folders/project settings",
                                                                    ticket: ticket, current: session, reason: reason)
                    }
                case "advanced":
                    if let ticket = model.restoreSourceFlow[id]?.ticket { model.showRestoreSourceOptions(ticket) }
                case "cancel": model.cancelRestoreSource(id)
                default: break
                }
                if args.contains("--restore-control-activate") {
                    let target = value("--restore-control-target") ?? "change"
                    let feedback = RestoreControlFeedback(isEnabled: true,
                        preview: value("--restore-control-state").flatMap(RestoreControlState.init(rawValue:)))
                    let activated = feedback.activate {
                        if target == "cancel" { model.cancelRestoreSource(id) }
                        else if target == "change", let ticket = model.restoreSourceFlow[id]?.ticket { model.showRestoreSourceOptions(ticket) }
                    }
                    print("restore-control: target=\(target); activated=\(activated); advanced=\(model.restoreSourceFlow[id]?.advanced == true)")
                }
                if let invalidation = value("--restore-source-invalidate"),
                   let index = model.sessions.firstIndex(where: { $0.id == id }) {
                    if invalidation == "revision" { model.sessions[index].restoreSource?.revision = "fixture-new-revision" }
                    if invalidation == "unavailable" {
                        model.sessions[index].restoreSource?.status = "blocked"
                        model.sessions[index].restoreSource?.issue = .configSourceUnavailable
                        model.sessions[index].restoreSource?.revision = ""
                        model.sessions[index].restoreSource?.displayPath = nil
                        model.sessions[index].restoreSource?.defaultPath = nil
                    }
                    model.restoreSourceFlow.observe(model.sessions)
                }
                if args.contains("--restore-source-recorded") {
                    model.restore(session)
                    try? await Task.sleep(for: .milliseconds(200))
                }
                if args.contains("--restore-source-use-current"), let ticket = model.restoreSourceFlow[id]?.ticket {
                    model.useCurrentRestoreSettings(ticket)
                    try? await Task.sleep(for: .milliseconds(200))
                }
                if args.contains("--restore-source-return") {
                    let action = PanelView(model: model).primaryAction
                    print("restore-source-return: available=\(action != nil)")
                    action?.perform()
                    try? await Task.sleep(for: .milliseconds(200))
                }
                if args.contains("--restore-source-confirm"), let ticket = model.restoreSourceFlow[id]?.ticket {
                    model.confirmRestoreSource(ticket)
                    try? await Task.sleep(for: .milliseconds(200))
                }
                let displayedSession = model.session(id) ?? session
                let choice = model.restoreSourceFlow[id]
                let proposal = choice?.offersDefaultProposal(for: displayedSession) == true
                print("restore-source: choice=\(choice?.source == nil ? "none" : "selected"); calls=\(await runner.restoreCalls.count); failure=\(model.restoreFlow.failures[id]?.reasonCode ?? "none"); card=\(choice != nil); primary-enabled=\(choice?.canConfirm == true || proposal); proposal=\(proposal); notice=\(model.failures.current?.reason ?? "none")")
                if let width = value("--restore-source-width").flatMap(Double.init) {
                    drawView(PanelView(model: model, renderedSession: displayedSession, hoveredID: args.contains("--hover") ? id : nil)
                        .environment(\.restoreControlPreview, value("--restore-control-state").flatMap(RestoreControlState.init(rawValue:)).map {
                            RestoreControlPreview(target: value("--restore-control-target") ?? "change", state: $0)
                        })
                        .frame(width: width).fixedSize(horizontal: false, vertical: true),
                        dark: args.contains("--dark"), out: out)
                    exit(0)
                }
            }
            // `--pinned 01D,01A`: those sessions pinned (newest first); never saved.
            model.pinsPersist = false
            model.folderCollapsePersist = false
            model.pins = Pins(value("--pinned")?.split(separator: ",").map(String.init) ?? [])
            // `--moss-card-rename <message id>/<session id>`: that card's name field open.
            model.mossCardRenaming = value("--moss-card-rename")
            // `--adopt-ask <id> [--adopt-named <name>]`: its "Move into tmux?" line open;
            // `--adopting <id>`: being moved; `--adopt-problem <id>:<words>`: it couldn't be;
            // `--row-note <id>`: the "Not in tmux · Move into tmux →" note under it.
            if let id = value("--adopt-ask") {
                model.selectedID = id
                model.adoptAsk = AdoptAsk(id: id, named: value("--adopt-named"), checking: false)
            }
            if let id = value("--adopting") { model.adopting = [id] }
            // `--mention-hover <id>`: the card of that session's mention in Moss's words.
            if let id = value("--mention-hover") {
                _ = model.mentionMachine.entered(id)
                _ = model.mentionMachine.showFired(id)
                model.mentionHover = MentionHover(id: id, anchor: .zero)
            }
            if let p = value("--adopt-problem"), let cut = p.firstIndex(of: ":") {
                model.adoptProblems[String(p[..<cut])] = String(p[p.index(after: cut)...])
            }
            if let id = value("--row-note") {
                model.selectedID = id
                model.rowNote = (id, L.t("Unmanaged session", "非托管会话"), true)
            }
            // `--sessions-count N`: the panel's size for that many sessions (on a
            // 1000-pt-tall screen, or `--screen-height`); `--panel-height`: exactly that.
            if let n = value("--sessions-count").flatMap(Int.init) {
                let visible = value("--screen-height").flatMap(Double.init) ?? 1000
                model.panelHeight = CGFloat(PanelSize.height(PanelSize.tier(count: n, previous: nil), visible: visible))
            }
            if let h = value("--panel-height").flatMap(Double.init) { model.panelHeight = CGFloat(h) }
            // `--update 0.3.0`: as if a newer cc-moss were out (the gear's dot, its menu,
            // the bar on top of the Sessions page). What was seen or closed is never saved.
            model.updateCheckedAt = Date()
            model.tipsMemory = UpdateTipsMemory(defaults: UserDefaults(suiteName: "cc-moss-render-tips-\(UUID().uuidString)")!)
            // `--changelog <file> --whats-new <version>`: the card after an upgrade to that version.
            if let file = value("--changelog") { model.changelog = Changelog.load(URL(fileURLWithPath: file)) }
            if let v = value("--whats-new") { model.whatsNew = model.changelog?.entry(for: v) }
            if let latest = value("--update") {
                model.update = try? UpdateInfo.decode(Data(#"{"schema":1,"current":"0.2.2","latest":"\#(latest)","available":true}"#.utf8))
            }
            if let id = value("--select") { model.selectedID = id }
            model.demoSuggestion = value("--suggestion")
            // `--reply <id>`: that session's reply line open (with `--suggestion`, prefilled).
            if let id = value("--reply"), let s = model.sessions.first(where: { $0.id == id }) {
                model.selectedID = id
                model.openReply(s)
                try? await Task.sleep(nanoseconds: 100_000_000)
                if args.contains("--sending") { _ = model.replyFlow.begin() }
            }
            switch value("--form") {
            case "new":
                model.startNewSession(workspaceOverride: args.contains("--new-check") ? "" : nil)
                if let name = value("--form-name") { model.newDraft.name = name; model.newDraft.nameEdited = true }
                if let formAgent = value("--form-agent") {
                    model.newDraft.agent = AgentKind(config: formAgent)
                    model.newDraft.agentTouched = true
                }
                for _ in 0..<100 where model.newDraft.checkingDirectory { try? await Task.sleep(for: .milliseconds(20)) }
                if args.contains("--new-submit") {
                    let opened = await model.submitNewSession()
                    print("new-opened: \(opened?.sessionId ?? "none")")
                    if args.contains("--new-submit-twice") { _ = await model.submitNewSession() }
                }
                if args.contains("--new-check") {
                    print("new-check: directory-empty=\(model.newDraft.directory.isEmpty); calls=\(await runner.newCalls.count)")
                    print("directory-checks: \(await runner.directoryCalls.count); error=\(model.newDraft.error ?? "none"); receipt=\(model.newDraft.receipt?.result ?? "none")")
                }
                if let width = value("--new-width").flatMap(Double.init) {
                    drawView(NewSessionForm(model: model, open: { _ in }).frame(width: width).fixedSize(horizontal: false, vertical: true),
                             dark: args.contains("--dark"), out: out)
                    exit(0)
                }
            case "note": if let s = model.selected { model.editNote(s) }
            case "close": if let s = model.selected { model.askToClose([s]) }
            case "message":
                // `--suggestion "<text>"`: what Claude Code suggests typing next.
                model.demoSuggestion = value("--suggestion")
                if let s = model.selected {
                    model.writeMessage(s)
                    // `--sending`: as it looks while the message is on its way.
                    if args.contains("--sending") { _ = model.sendFlow.begin() }
                }
            case "rename": if let s = model.selected { model.startRename(s) }
            case "end-archive": if let s = model.selected { model.askToEndAndArchive(s) }
            default: break
            }
            let command = model.selected.map(model.attachCommand) ?? ""
            // `--access-lost`: the banner an update leaves when it took Accessibility away.
            if args.contains("--access-lost") {
                PermissionCenter.shared.pin(accessibility: .denied, automation: [:], lost: true)
            }
            switch value("--problem") {
            case "denied": model.openProblem = OpenProblem(kind: .denied, terminalName: "Ghostty", command: command)
            case "failed": model.openProblem = OpenProblem(kind: .failed("Connection is invalid (-609)"), terminalName: "Ghostty", command: command)
            default: break
            }
            // `--folders [query]`: the new-session form's folder list, open.
            if let i = args.firstIndex(of: "--folders") {
                let query = i + 1 < args.count && !args[i + 1].hasPrefix("--") ? args[i + 1] : ""
                let workspace = model.sessions.first?.cwd
                var options = NewSession.recentProjects(model.sessions).map { dir in
                    dir == workspace ? FolderChoice.option(dir, symbol: "star", badge: L.t("Workspace", "工作区"))
                                     : FolderChoice.option(dir, symbol: Icons.project)
                }
                options.append(DropdownOption(id: "", title: L.t("Another folder…", "其他文件夹…"), symbol: Icons.chooseFolder))
                let list = DropdownList(options: options, selection: workspace, width: 380,
                                        placeholder: L.t("Search, or type a path…", "搜索，或输入路径…"),
                                        typed: { FolderChoice.typedOption($0) }, initialQuery: query) { _ in }
                drawView(list.fixedSize().glassPanel(cornerRadius: 16).padding(20), dark: args.contains("--dark"), out: out)
                exit(0)
            }
            // `--moss-card <moss chat --json file> [--raw]`: the newest command result on its
            // own, at the Moss page's width and full height (`--raw`: its terminal text).
            if let file = value("--moss-card") {
                guard let data = FileManager.default.contents(atPath: file),
                      let chat = try? MossChat.decode(data),
                      let m = chat.messages.last(where: { $0.from == .moss && $0.command != nil }),
                      let command = m.command else {
                    FileHandle.standardError.write(Data("--moss-card: no command result in \(file)\n".utf8))
                    exit(2)
                }
                let dark = args.contains("--dark")
                let graphic = MossScreenCard.make(command: command, text: m.text)
                let card = MossTerminalCard(command: command, text: m.text, graphic: graphic, raw: args.contains("--raw"))
                    .frame(width: Theme.pageWidth - 58)
                    .padding(16)
                    .background(Theme.surface(dark ? .dark : .light))
                drawView(card.fixedSize(horizontal: false, vertical: true), dark: dark, out: out)
                exit(0)
            }
            if let stepRaw = value("--slack-wizard") {
                let dark = args.contains("--dark")
                let wizardStep: SlackSetupStep = switch stepRaw {
                case "2": .credentials
                case "3": .verify
                default: .createApp
                }
                let demoStatus = SlackStatus(
                    connected: true,
                    workspaceName: "demo-workspace",
                    botUserId: "U0987654321",
                    botName: "moss",
                    ownerUserId: "U0123456789",
                    ownerUsername: "alice",
                    fileScopesReady: true
                )
                var demoChecklist = SlackVerifyChecklist.initial()
                if wizardStep == .verify {
                    demoChecklist.markCredentialsSaved()
                    demoChecklist.applyStatus(demoStatus, submittedOwnerId: "U0123456789")
                }
                let embedded = args.contains("--embedded")
                let swapped = args.contains("--swapped")
                let demoDraft: SlackSetupDraft? = if swapped {
                    SlackSetupDraft(
                        botToken: ["xapp", "0", "000000000000", "000000"].joined(separator: "-"),
                        appToken: ["xoxb", "000000000000", "000000"].joined(separator: "-"),
                        ownerUserId: "U0123456789"
                    )
                } else {
                    nil
                }
                let wizard = Group {
                    if embedded {
                        ZStack {
                            WelcomeAtmosphericBackdrop(mood: .slackSubflow, live: false)
                            SlackSetupWizardView(
                                model: model,
                                initialOwnerId: wizardStep == .credentials ? "U0123456789" : nil,
                                embeddedBreadcrumbTitle: L.t("Host Mode", "开启主人模式"),
                                wideCanvas: true,
                                demoStep: wizardStep,
                                demoDraft: demoDraft,
                                demoChecklist: wizardStep == .verify ? demoChecklist : nil,
                                demoStatus: wizardStep == .verify ? demoStatus : nil
                            )
                        }
                        .frame(width: WelcomeView.size.width, height: WelcomeView.size.height)
                    } else {
                        SlackSetupWizardView(
                            model: model,
                            initialOwnerId: wizardStep == .credentials ? "U0123456789" : nil,
                            demoStep: wizardStep,
                            demoDraft: demoDraft,
                            demoChecklist: wizardStep == .verify ? demoChecklist : nil,
                            demoStatus: wizardStep == .verify ? demoStatus : nil
                        )
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Theme.hairline(dark ? .dark : .light)))
                .padding(20)
                drawView(wizard.fixedSize(), dark: dark, out: out)
                exit(0)
            }
            if args.contains("--host-sheet") {
                let dark = args.contains("--dark")
                let fdaAllowed = args.contains("--fda-allowed")
                let slackConnected = args.contains("--slack-connected")
                let readiness = HostReadiness(
                    mode: .steward,
                    preventSleep: true,
                    autoRestoreOnBoot: true,
                    tuneCommand: "sudo pmset -a sleep 0 autorestart 1 womp 1",
                    checks: [
                        .init(id: "power", status: .warn, summary: "2 pmset flags differ"),
                        .init(id: "daemon_launchd", status: .ok, summary: "LaunchAgent running"),
                        .init(id: "filevault_autologin", status: .ok, summary: "Ready"),
                        .init(id: "full_disk_access", status: fdaAllowed ? .ok : .warn, summary: fdaAllowed ? "Allowed" : "Denied"),
                        .init(id: "documents_access", status: .ok, summary: "Allowed"),
                        .init(id: "agents", status: .ok, summary: "claude, agy", detail: "claude=/usr/local/bin/claude, agy=/opt/homebrew/bin/agy"),
                    ]
                )
                let demoSlack = slackConnected
                    ? SlackStatus(connected: true, workspaceName: "demo-workspace", ownerUserId: "U0123456789", ownerUsername: "alice")
                    : SlackStatus(connected: false)
                let embedded = args.contains("--embedded")
                let sheet = Group {
                    if embedded {
                        ZStack {
                            WelcomeAtmosphericBackdrop(mood: .hostSubflow, live: false)
                            HostModeSetupSheet(
                                model: model,
                                initialPreventSleep: true,
                                initialAutoRestore: true,
                                standalone: true,
                                deferBackgroundService: true,
                                embeddedBreadcrumbTitle: L.t("Welcome", "欢迎引导"),
                                wideCanvas: true,
                                demoReadiness: readiness,
                                demoFullDiskAccess: fdaAllowed ? .allowed : .denied,
                                demoSlackStatus: demoSlack,
                                demoSlackOwnerUserId: slackConnected ? "U0123456789" : nil,
                                fdaDragOverride: Self.demoDragTargets[.fullDiskAccess]
                            )
                        }
                        .frame(width: WelcomeView.size.width, height: WelcomeView.size.height)
                    } else {
                        HostModeSetupSheet(
                            model: model,
                            initialPreventSleep: true,
                            initialAutoRestore: true,
                            standalone: true,
                            deferBackgroundService: false,
                            demoReadiness: readiness,
                            demoFullDiskAccess: fdaAllowed ? .allowed : .denied,
                            demoSlackStatus: demoSlack,
                            demoSlackOwnerUserId: slackConnected ? "U0123456789" : nil,
                            fdaDragOverride: Self.demoDragTargets[.fullDiskAccess]
                        )
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Theme.hairline(dark ? .dark : .light)))
                .padding(20)
                drawView(sheet.fixedSize(), dark: dark, out: out)
                exit(0)
            }
            if let tab = value("--settings") {
                // `--aliases <alias ls --json file>` for the shortcuts page.
                let aliasDemo = value("--aliases").flatMap { FileManager.default.contents(atPath: $0) }
                    .flatMap { try? AliasList.decode($0) }
                let page = SettingsView.Tab(rawValue: tab) ?? .general
                // `--pet-on`: show the Mo page as it looks with Mo switched on. The
                // registration domain lives only in this process; nothing is saved.
                if args.contains("--pet-on") {
                    UserDefaults.standard.register(defaults: [PetController.enabledKey: true])
                }
                // `--voice off|chime|speak`: the voice card's mode, the same way.
                if let voice = value("--voice") {
                    UserDefaults.standard.register(defaults: [VoiceMode.key: voice])
                }
                // `--auth allowed|denied|unavailable`: the notifications page's permission row.
                let renderedAuth: NotificationAuth = switch value("--auth") {
                case "allowed": .allowed
                case "denied": .denied
                case "unavailable": .unavailable
                default: .notDetermined
                }
                NotificationStatus.shared.pin(renderedAuth)
                // `--grants mixed`: the Permissions page with one of each state.
                if value("--grants") == "mixed" {
                    PermissionCenter.shared.pin(accessibility: .denied,
                                                automation: [.terminal(.terminal): .allowed, .systemEvents: .notAsked],
                                                fullDiskAccess: .denied)
                } else if value("--grants") == "allowed" {
                    PermissionCenter.shared.pin(accessibility: .allowed,
                                                automation: [.terminal(.terminal): .allowed, .systemEvents: .allowed],
                                                fullDiskAccess: .allowed)
                }
                // `--daemon running|stopped|unknown`: the Moss page with that status
                // (`unknown`: cc-moss did not answer).
                let daemonDemo: DaemonCheck? = switch value("--daemon") {
                case "running": .known(DaemonStatus(running: true, pid: 4242, version: "0.2.2",
                                                     startedAt: Date().addingTimeInterval(-3 * 3600 - 300)))
                case "stopped": .known(.stopped)
                case "unknown": .failed(AppModel.describe(MossClient.Failure.timedOut))
                default: nil
                }
                // `--moss running|restarted|off|failing|nodaemon`: the Moss card with that status.
                let since = Date().addingTimeInterval(-2 * 3600 - 300)
                let mossDemo: MossCheck? = switch value("--moss") {
                case "running": .known(MossStatus(enabled: true, running: true, since: since, home: "/Users/demo/.local/state/cc-moss/moss",
                                                  backend: mossBackend, mode: mossMode, tccDocumentsAccess: mossTccAccess))
                case "restarted": .known(MossStatus(enabled: true, running: true, since: since, restarts: 1, home: "/Users/demo/.local/state/cc-moss/moss",
                                                    backend: mossBackend, mode: mossMode, tccDocumentsAccess: mossTccAccess))
                case "off": .known(MossStatus(enabled: false, running: false,
                                              backend: mossBackend, mode: mossMode, tccDocumentsAccess: mossTccAccess))
                case "failing": .known(MossStatus(enabled: true, running: false,
                                                  lastError: "Claude Code exited right after it started",
                                                  backend: mossBackend, mode: mossMode, tccDocumentsAccess: mossTccAccess))
                case "nodaemon": .known(MossStatus(enabled: true, running: false, daemonRunning: false,
                                                   backend: mossBackend, mode: mossMode, tccDocumentsAccess: mossTccAccess))
                default: nil
                }
                // `--slack-connected` / `--slack-disconnected` / `--slack-keychain-locked`:
                // demo fixtures for Settings › Slack (public-safe placeholder workspace & IDs only).
                let slackDemo: SlackSettingsDemo? = {
                    if args.contains("--slack-keychain-locked") {
                        return SlackSettingsDemo(
                            status: .known(SlackStatus(
                                connected: false,
                                workspaceName: "demo-workspace",
                                ownerUserId: "U0123456789",
                                ownerUsername: "alice",
                                keychainLocked: true
                            )),
                            config: SlackConfigSnapshot(
                                enabled: true,
                                ownerUserId: "U0123456789",
                                allowDm: true,
                                allowedUserIds: [],
                                allowedChannelIds: [],
                                alertTarget: "",
                                presenceRoute: true,
                                awayAfterMinutes: 10,
                                forwardAsk: true,
                                allowHostCommands: false
                            ),
                            mossMode: mossMode
                        )
                    }
                    if args.contains("--slack-disconnected") {
                        return SlackSettingsDemo(
                            status: .known(SlackStatus(connected: false)),
                            config: SlackConfigSnapshot(
                                enabled: false,
                                ownerUserId: "",
                                allowDm: true,
                                allowedUserIds: [],
                                allowedChannelIds: [],
                                alertTarget: "",
                                presenceRoute: false,
                                awayAfterMinutes: 10,
                                forwardAsk: false,
                                allowHostCommands: false
                            ),
                            mossMode: mossMode
                        )
                    }
                    if args.contains("--slack-connected") || page == .slack {
                        return SlackSettingsDemo(
                            status: .known(SlackStatus(
                                connected: true,
                                workspaceName: "demo-workspace",
                                botUserId: "U0987654321",
                                botName: "moss",
                                ownerUserId: "U0123456789",
                                ownerUsername: "alice",
                                ownerDisplayName: "Alice"
                            )),
                            config: SlackConfigSnapshot(
                                enabled: true,
                                ownerUserId: "U0123456789",
                                allowDm: true,
                                allowedUserIds: [],
                                allowedChannelIds: ["C0123456789"],
                                alertTarget: "",
                                presenceRoute: true,
                                awayAfterMinutes: 10,
                                forwardAsk: true,
                                allowHostCommands: false
                            ),
                            mossMode: mossMode
                        )
                    }
                    return nil
                }()
                let skillsDemo: ToolkitSkillStatus? = switch value("--skills") {
                case "current": .current
                case "needs-update", "needsUpdate": .needsUpdate
                case "custom": .custom
                case "not-applicable", "notApplicable": .notApplicable
                case "unavailable": .unavailable
                default: nil
                }
                drawSettings(model: model, tab: page, aliasDemo: aliasDemo, daemonDemo: daemonDemo, mossDemo: mossDemo,
                             slackDemo: slackDemo, skillsDemo: skillsDemo, dark: args.contains("--dark"),
                             height: value("--height").flatMap(Double.init), out: out)
            } else {
                // `--hover`: the pointer on the selected row; `--menu`: a menu open
                // (that row's "⋯" or everything for it, cc-moss's own, or the command palette).
                let id = model.selected?.id
                let menu: PanelMenu? = switch value("--menu") {
                case "app": .app
                case "more": id.map { .session($0, full: false) }
                case "full": id.map { .session($0, full: true) }
                case "palette": .palette(.global)
                case "context": id.map { .palette(.context(sessionID: $0)) } ?? .palette(.global)
                default: nil
                }
                // `--hover-id <id>`: the pointer on that row instead of the selected one.
                let hover = value("--hover-id") ?? (args.contains("--hover") || value("--menu") == "more" ? id : nil)
                let click = value("--click").flatMap(Self.point)
                await draw(model: model, dark: args.contains("--dark"), menu: menu, hover: hover, click: click, out: out)
            }
            done.signal()
            exit(0)
        }
        RunLoop.main.run()
    }

    /// The menu bar icon on a stand-in menu bar, for reviewing its frames.
    ///
    ///   CCMoss --render out.png --icon working|waiting|needsYou|interrupted|idle|all
    ///          [--frame n | --sheet] [--count n] [--dark] [--scale 1|2]
    ///
    /// `--sheet` lays out every frame of the state left to right; `all` shows
    /// each state's first frame. Template states are drawn in the bar's text colour.
    @MainActor static func icon(_ name: String, args: [String], out: String) {
        func value(_ flag: String) -> String? {
            guard let i = args.firstIndex(of: flag), i + 1 < args.count else { return nil }
            return args[i + 1]
        }
        let states: [String: IconState] = [
            "working": .working, "waiting": .waiting, "needsYou": .needsYou,
            "interrupted": .interrupted, "idle": .idle,
        ]
        let frames: [IconFrame]
        if name == "all" {
            frames = [.needsYou, .interrupted, .working, .waiting, .idle].map { IconFrame(state: $0, index: 0) }
        } else if let state = states[name] {
            if args.contains("--sheet") {
                frames = (0..<IconMotion.frameCount(state)).map { IconFrame(state: state, index: $0) }
            } else {
                let n = Int(value("--frame") ?? "0") ?? 0
                frames = [IconFrame(state: state, index: n % IconMotion.frameCount(state))]
            }
        } else {
            FileHandle.standardError.write(Data("--icon: one of \(states.keys.sorted().joined(separator: ", ")), all\n".utf8))
            exit(2)
        }
        let badge = value("--count").flatMap(Int.init)
        let dark = args.contains("--dark")
        let scale = CGFloat(Double(value("--scale") ?? "2") ?? 2)
        let cell = StatusIcon.size(badge: badge)
        let pad: CGFloat = 8
        let bar: CGFloat = 24
        // `--compare`: system menu bar symbols to the left, to judge weight.
        let neighbours = args.contains("--compare") ? ["wifi", "magnifyingglass", "lock.fill"] : []
        let neighbourWidth: CGFloat = 22
        let lead = CGFloat(neighbours.count) * neighbourWidth
        let width = lead + pad + CGFloat(frames.count) * (cell.width + pad)
        let pixels = NSSize(width: (width * scale).rounded(), height: (bar * scale).rounded())
        guard let rep = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: Int(pixels.width), pixelsHigh: Int(pixels.height),
            bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
            colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
        ), let gc = NSGraphicsContext(bitmapImageRep: rep) else { exit(1) }
        let ctx = gc.cgContext
        // y-down, in points.
        ctx.translateBy(x: 0, y: pixels.height)
        ctx.scaleBy(x: scale, y: -scale)
        let background = dark ? NSColor(red: 0.16, green: 0.16, blue: 0.18, alpha: 1) : NSColor(red: 0.93, green: 0.93, blue: 0.94, alpha: 1)
        ctx.setFillColor(background.cgColor)
        ctx.fill(CGRect(x: 0, y: 0, width: width, height: bar))
        let ink = dark ? NSColor.white : NSColor.black.withAlphaComponent(0.85)
        let symbolConfig = NSImage.SymbolConfiguration(pointSize: 14, weight: .regular)
        for (i, name) in neighbours.enumerated() {
            guard let symbol = NSImage(systemSymbolName: name, accessibilityDescription: nil)?
                .withSymbolConfiguration(symbolConfig) else { continue }
            let size = symbol.size
            let r = NSRect(x: pad + CGFloat(i) * neighbourWidth + (neighbourWidth - size.width) / 2 - 4,
                           y: (bar - size.height) / 2, width: size.width, height: size.height)
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: true)
            let tinted = NSImage(size: size, flipped: false) { rect in
                symbol.draw(in: rect)
                ink.set()
                rect.fill(using: .sourceAtop)
                return true
            }
            tinted.draw(in: r, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
            NSGraphicsContext.restoreGraphicsState()
        }
        for (i, frame) in frames.enumerated() {
            let x = lead + pad + CGFloat(i) * (cell.width + pad)
            StatusIcon.draw(frame, badge: badge, in: ctx, rect: CGRect(x: x, y: 0, width: cell.width, height: bar), ink: ink)
        }
        ctx.flush()
        guard let png = rep.representation(using: .png, properties: [:]) else { exit(1) }
        do {
            try png.write(to: URL(fileURLWithPath: out))
        } catch {
            FileHandle.standardError.write(Data("\(error)\n".utf8))
            exit(1)
        }
        exit(0)
    }

    /// `CCMoss --bench-icon working|needsYou|idle [--seconds n]`: run the icon's
    /// real timer into an off-screen button and print this process's CPU use.
    /// It covers our side of a frame (timer, cache, setting the image), not
    /// the menu bar's own redraw.
    @MainActor static func benchIcon(args: [String]) {
        func value(_ flag: String) -> String? {
            guard let i = args.firstIndex(of: flag), i + 1 < args.count else { return nil }
            return args[i + 1]
        }
        let seconds = Double(value("--seconds") ?? "10") ?? 10
        let state = value("--bench-icon") ?? "working"
        let session: String = switch state {
        case "needsYou": #"{"status":"running","busy":true,"attention":"permission"}"#
        case "idle": #"{"status":"closed","busy":false}"#
        default: #"{"status":"running","busy":true}"#
        }
        let json = #"{"schema":1,"sessions":[{"id":"A","session_id":"s","cwd":"/w","last_active_at":"2026-10-16T12:00:00Z","notes":{}, "#
            + session.dropFirst() + "]}"
        guard let snap = try? Snapshot.decode(Data(json.utf8)) else { exit(1) }
        _ = NSApplication.shared
        NSApp.setActivationPolicy(.prohibited)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 60, height: 24), styleMask: [.borderless], backing: .buffered, defer: false)
        let button = NSButton(frame: window.contentLayoutRect)
        window.contentView = button
        let icon = MenuBarIcon()
        var frames = 0
        icon.onImage = { image in
            button.image = image
            button.display()
            frames += 1
        }
        icon.update(snap.sessions, showCount: false)
        func cpu() -> Double {
            var usage = rusage()
            getrusage(RUSAGE_SELF, &usage)
            return Double(usage.ru_utime.tv_sec + usage.ru_stime.tv_sec)
                + Double(usage.ru_utime.tv_usec + usage.ru_stime.tv_usec) / 1_000_000
        }
        // Let the first frames be drawn and cached before measuring.
        RunLoop.main.run(until: Date().addingTimeInterval(2))
        let start = cpu(), began = Date(), startFrames = frames
        RunLoop.main.run(until: Date().addingTimeInterval(seconds))
        let wall = Date().timeIntervalSince(began)
        let used = cpu() - start
        print(String(format: "%@: %.2f%% CPU over %.1f s, %d frames (%.1f fps)",
                     state, used / wall * 100, wall, frames - startFrames, Double(frames - startFrames) / wall))
        exit(0)
    }

    @MainActor static func preview(args: [String]) {
        func value(_ flag: String) -> String? {
            guard let i = args.firstIndex(of: flag), i + 1 < args.count else { return nil }
            return args[i + 1]
        }
        guard let demo = value("--demo"), let data = FileManager.default.contents(atPath: demo) else { exit(2) }
        if let now = value("--now"), let date = ISO8601DateFormatter().date(from: now) { L.clock = { date } }
        let app = NSApplication.shared
        app.setActivationPolicy(.regular)
        let model = AppModel(client: MossClient(executable: "/demo/cc-moss", runner: CannedRunner(stdout: data)), terminals: terminals(args))
        let settings = args.contains("--settings-window")
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: settings ? 820 : Theme.panelWidth, height: settings ? 560 : Theme.panelHeight),
            styleMask: settings ? [.titled, .closable, .fullSizeContentView] : [.titled, .closable],
            backing: .buffered, defer: false
        )
        window.title = "cc-moss preview"
        if settings {
            window.titlebarAppearsTransparent = true
            window.titleVisibility = .hidden
            window.contentView = NSHostingView(rootView: SettingsView(model: model))
        } else {
            window.contentView = NSHostingView(rootView: PanelView(model: model))
        }
        // Top-left corner of the main screen, so recordings know where to look.
        if let screen = NSScreen.main {
            window.setFrameTopLeftPoint(NSPoint(x: screen.frame.minX + 40, y: screen.frame.maxY - 60))
        }
        window.makeKeyAndOrderFront(nil)
        if settings { SettingsWindow.tuckWindowButtons(in: window) }
        app.activate(ignoringOtherApps: true)
        // `--cycle`: step through the state filter every 1.5 s, hands-free.
        if args.contains("--cycle") {
            Timer.scheduledTimer(withTimeInterval: 1.5, repeats: true) { _ in
                Task { @MainActor in
                    model.stateFilter = StateFilterBar.cycle(model.stateFilter, forward: true)
                }
            }
        }
        app.run()
    }

    /// Direction B visual showcase: optical size ladder (12–32 pt), brand tiles,
    /// monochrome session badges, and both sliding switch styles.
    @MainActor private static func drawBrandShowcase(dark: Bool, out: String) {
        let showcase = BrandIconShowcase()
            .padding(20)
            .background(Theme.surface(dark ? .dark : .light))
            .fixedSize()
        drawView(showcase, dark: dark, out: out)
    }

    /// `height`: a taller window than the default, to see a long page whole.
    @MainActor private static func drawSettings(model: AppModel, tab: SettingsView.Tab, aliasDemo: AliasList?,
                                                daemonDemo: DaemonCheck? = nil, mossDemo: MossCheck? = nil,
                                                slackDemo: SlackSettingsDemo? = nil,
                                                skillsDemo: ToolkitSkillStatus? = nil, dark: Bool,
                                                height: Double?, out: String) {
        let root = SettingsView(model: model, tab: tab, aliasDemo: aliasDemo, daemonDemo: daemonDemo,
                                mossDemo: mossDemo, slackDemo: slackDemo, skillsDemo: skillsDemo)
            .environment(\.demoPermissionDragTargets, Self.demoDragTargets)
            .environment(\.colorScheme, dark ? .dark : .light)
        let host = NSHostingView(rootView: root)
        var size = host.fittingSize
        if let height { size.height = max(size.height, height) }
        host.frame = NSRect(origin: .zero, size: size)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.8))
        if height != nil, window.frame.size != size {
            // The settings window fits itself to its usual size once shown; stretch it back.
            window.setContentSize(size)
            host.layoutSubtreeIfNeeded()
            settle(0.3)
        }
        guard let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) else { exit(1) }
        host.cacheDisplay(in: host.bounds, to: rep)
        try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: out))
    }

    @MainActor private static func drawView<V: View>(_ view: V, dark: Bool, out: String) {
        let host = NSHostingView(rootView: view
            .background(dark ? Color(red: 0.16, green: 0.22, blue: 0.30) : Color(red: 0.55, green: 0.66, blue: 0.75))
            .environment(\.colorScheme, dark ? .dark : .light))
        host.frame = NSRect(origin: .zero, size: host.fittingSize)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        guard let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) else { exit(1) }
        host.cacheDisplay(in: host.bounds, to: rep)
        try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: out))
    }

    /// `--choose`, `--write`, `--focus`: a card part-way through, as you'd see it.
    /// The question flags are applied once (`--type` answers a step: twice
    /// would answer the next one too).
    @MainActor private static var asksPrepared = false

    @MainActor private static func prepareAsks(_ model: AppModel, args: [String]) {
        guard !asksPrepared, !model.askDesk.open.isEmpty else { return }
        asksPrepared = true
        for (i, arg) in args.enumerated() where i + 1 < args.count {
            guard let card = model.askDesk.open.first else { break }
            switch arg {
            case "--choose":
                // Picks without sending: a multiple choice, or a step of several.
                let label = args[i + 1]
                if card.question?.multiSelect == true || card.several {
                    model.act(on: card.id) { $0.choose(label) }
                }
            case "--type":
                // A step of several answered in your own words, then on to the next.
                let text = args[i + 1]
                if card.several {
                    model.act(on: card.id) { $0.startWriting(); $0.draft = text; return $0.sendText() }
                }
            case "--focus":
                model.focusAsk(args[i + 1])
            default:
                break
            }
        }
        if let i = args.firstIndex(of: "--write"), let card = model.askDesk.open.first {
            let text = i + 1 < args.count && !args[i + 1].hasPrefix("--") ? args[i + 1] : ""
            model.act(on: card.id) { $0.writing = true; $0.draft = text; return nil }
        }
    }

    /// "/usage:5,waiting:2" → that many uses of each, an hour apart, ending now.
    static func quickUses(_ spec: String) -> [MossQuickUse] {
        spec.split(separator: ",").flatMap { part -> [MossQuickUse] in
            let bits = part.split(separator: ":")
            guard let token = bits.first, let id = MossQuick.id(fromMoss: String(token)) else { return [] }
            let count = bits.count > 1 ? Int(bits[1]) ?? 1 : 1
            return (0..<count).map { MossQuickUse(id: id, at: L.clock().addingTimeInterval(-Double($0) * 3600)) }
        }
    }

    /// Run the main run loop for a moment (SwiftUI lays out and draws).
    @MainActor private static func settle(_ seconds: TimeInterval) {
        RunLoop.main.run(until: Date().addingTimeInterval(seconds))
    }

    /// "120,340" in points.
    static func point(_ raw: String) -> CGPoint? {
        let parts = raw.split(separator: ",").compactMap { Double($0.trimmingCharacters(in: .whitespaces)) }
        return parts.count == 2 ? CGPoint(x: parts[0], y: parts[1]) : nil
    }

    private static func probeKeyCode(for key: String) -> UInt16 {
        switch key.lowercased() {
        case "p": 35
        case "k": 40
        case "n": 45
        case "r": 15
        case "o": 31
        case ",": 43
        case "e": 14
        case "c": 8
        case "q": 12
        case "1": 18
        case "2": 19
        case "3": 20
        default: 0
        }
    }

    /// Mo's message box for a question, with the question in its detail area.
    @MainActor private static func drawBubble(model: AppModel, askId: String, dark: Bool, out: String) {
        guard let card = model.askDesk.card(askId) else {
            FileHandle.standardError.write(Data("--bubble: no question \(askId) in --asks\n".utf8))
            exit(2)
        }
        let alert = SessionAlert(id: 1, slotId: model.askSlot(card.ask) ?? card.ask.sessionId, kind: .needsYou,
                                 name: model.askTitle(card.ask), reason: card.ask.kind == .permission ? "permission" : "question",
                                 at: Date(), askId: askId)
        let message = PetMessage(alert)
        let box = PetMessageBox(message: message, text: message.text(names: [model.askTitle(card.ask)]).answeringHere(),
                                animate: false, detail: AnyView(AskBubbleDetail(model: model, askId: askId)))
        drawView(box.padding(28).fixedSize(), dark: dark, out: out)
    }

    @MainActor private static func draw(model: AppModel, dark: Bool, menu: PanelMenu?, hover: String?, click: CGPoint? = nil,
                                        out: String) async {
        final class MenuTracker { var current: PanelMenu? }
        let menuTracker = MenuTracker()
        menuTracker.current = menu
        let root = PanelView(model: model, onMenuChange: { menuTracker.current = $0 }, menu: menu, hoveredID: hover)
            // Stand-in for the desktop behind the frosted glass.
            .background(dark ? Color(red: 0.16, green: 0.22, blue: 0.30) : Color(red: 0.55, green: 0.66, blue: 0.75))
            .environment(\.colorScheme, dark ? .dark : .light)
        let host = NSHostingView(rootView: root)
        host.frame = NSRect(x: 0, y: 0, width: Theme.panelWidth, height: model.panelHeight)
        let window = ProbeWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        // Let SwiftUI settle (fonts, lazy rows) before taking the picture.
        settle(0.6)
        if let click {
            // No mouse event at all: the answer control drawn under that point
            // runs its own action, inside this process. Nothing on the real
            // screen moves and no other app sees anything.
            if let target = ClickTargets.shared.target(at: click) {
                FileHandle.standardError.write(Data("--click: pressed \"\(target.name)\"\n".utf8))
                target.action()
            } else {
                FileHandle.standardError.write(Data("--click: nothing to press at \(click.x),\(click.y)\n".utf8))
            }
            // Let go of the main actor so the answer goes out and comes back.
            try? await Task.sleep(nanoseconds: 800_000_000)
            // Draw again with the card as the click left it.
            host.layoutSubtreeIfNeeded()
            settle(0.3)
        }
        // `--events "move:x,y;click:x,y;cmd:p;cmd-shift:p;esc"` (points from the top left):
        // real mouse and keyboard events in order, then state telemetry on stderr.
        if let i = CommandLine.arguments.firstIndex(of: "--events"), i + 1 < CommandLine.arguments.count {
            window.setFrameOrigin(NSPoint(x: -4000, y: -4000))
            window.acceptsMouseMovedEvents = true
            window.makeKeyAndOrderFront(nil)
            settle(0.3)
            for rawStep in CommandLine.arguments[i + 1].split(separator: ";") {
                let step = rawStep.trimmingCharacters(in: .whitespaces)
                if step == "esc" {
                    if let down = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [],
                                                   timestamp: ProcessInfo.processInfo.systemUptime,
                                                   windowNumber: window.windowNumber, context: nil,
                                                   characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}",
                                                   isARepeat: false, keyCode: 53) {
                        window.sendEvent(down)
                    }
                    if let up = NSEvent.keyEvent(with: .keyUp, location: .zero, modifierFlags: [],
                                                 timestamp: ProcessInfo.processInfo.systemUptime,
                                                 windowNumber: window.windowNumber, context: nil,
                                                 characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}",
                                                 isARepeat: false, keyCode: 53) {
                        window.sendEvent(up)
                    }
                    settle(0.4)
                    continue
                }
                let parts = step.split(separator: ":")
                guard parts.count == 2 else { continue }
                // `cmd:p` / `cmd-shift:p`: ⌘ (and optionally ⇧) + key through `KeyPanel.performKeyEquivalent`.
                if parts[0] == "cmd" || parts[0] == "cmd-shift" {
                    let key = String(parts[1])
                    let mods: NSEvent.ModifierFlags = parts[0] == "cmd-shift" ? [.command, .shift] : .command
                    let code = Self.probeKeyCode(for: key)
                    if let down = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: mods,
                                                   timestamp: ProcessInfo.processInfo.systemUptime,
                                                   windowNumber: window.windowNumber, context: nil, characters: key,
                                                   charactersIgnoringModifiers: key, isARepeat: false, keyCode: code) {
                        if !window.performKeyEquivalent(with: down) {
                            window.sendEvent(down)
                        }
                    }
                    if let up = NSEvent.keyEvent(with: .keyUp, location: .zero, modifierFlags: mods,
                                                 timestamp: ProcessInfo.processInfo.systemUptime,
                                                 windowNumber: window.windowNumber, context: nil, characters: key,
                                                 charactersIgnoringModifiers: key, isARepeat: false, keyCode: code) {
                        window.sendEvent(up)
                    }
                    settle(0.4)
                    continue
                }
                let xy = parts[1].split(separator: ",").compactMap { Double($0) }
                guard xy.count == 2 else { continue }
                let at = NSPoint(x: xy[0], y: model.panelHeight - xy[1])
                let types: [NSEvent.EventType] = parts[0] == "click" ? [.mouseMoved, .leftMouseDown, .leftMouseUp] : [.mouseMoved]
                for type in types {
                    if let e = NSEvent.mouseEvent(with: type, location: at, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                  windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) {
                        window.sendEvent(e)
                    }
                    settle(0.08)
                }
                settle(0.35)
            }
            FileHandle.standardError.write(Data("pins: \(model.pins.ids), selected: \(model.selectedID ?? "none"), menu: \(menuTracker.current?.probeDescription ?? "none")\n".utf8))
        }
        // `--press x,y` (points from the top left): a real click on the panel, and
        // which session is selected after it.
        if let i = CommandLine.arguments.firstIndex(of: "--press"), i + 1 < CommandLine.arguments.count {
            let xy = CommandLine.arguments[i + 1].split(separator: ",").compactMap { Double($0) }
            let at = NSPoint(x: xy[0], y: model.panelHeight - xy[1])
            // A window takes clicks only once it is on screen: put it far off to the side.
            window.setFrameOrigin(NSPoint(x: -4000, y: -4000))
            window.makeKeyAndOrderFront(nil)
            settle(0.3)
            for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                if let e = NSEvent.mouseEvent(with: type, location: at, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                              windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) {
                    window.sendEvent(e)
                }
                settle(0.1)
            }
            settle(0.3)
            // `--command n`: then press ⌘ and that key, as you would.
            if let j = CommandLine.arguments.firstIndex(of: "--command"), j + 1 < CommandLine.arguments.count {
                let key = CommandLine.arguments[j + 1]
                for type in [NSEvent.EventType.keyDown, .keyUp] {
                    if let e = NSEvent.keyEvent(with: type, location: .zero, modifierFlags: .command, timestamp: ProcessInfo.processInfo.systemUptime,
                                                windowNumber: window.windowNumber, context: nil, characters: key,
                                                charactersIgnoringModifiers: key, isARepeat: false, keyCode: 45) {
                        window.sendEvent(e)
                    }
                }
                settle(0.6)
            }
            let editor = window.firstResponder as? NSTextView
            let field = (editor?.delegate as? NSTextField)?.placeholderString ?? "none"
            // Work queued on the main queue (a deferred focus) doesn't run here.
            FileHandle.standardError.write(Data("selected: \(model.selected?.id ?? "none"), keyboard: \(field)\n".utf8))
        }
        guard let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) else { exit(1) }
        host.cacheDisplay(in: host.bounds, to: rep)
        guard let png = rep.representation(using: .png, properties: [:]) else { exit(1) }
        try? png.write(to: URL(fileURLWithPath: out))
    }
}

/// cc-moss as the demo files say it would answer: `ls --json` from the
/// sessions file, `ask list --json` from the questions file. `ask answer` is
/// printed, not run, and answers as `--answer` says (answered by default).
actor DemoRunner: CommandRunner {
    var sessions: Data
    var asks: Data?
    var answer: String?
    /// `moss chat --json`; none: an empty conversation.
    var mossChat: Data?
    /// `--moss <state>`: what `moss status --json` says (Moss up 2 hours, idle, by default).
    var moss: String?
    var restartResult: String?
    var rebuildResult: String?
    var queueReason: String?
    var cancelReason: String?
    var restartDelay: Double = 0
    var rebuildDelay: Double = 0
    private(set) var restoreCalls: [[String]] = []
    private(set) var newCalls: [[String]] = []
    private(set) var directoryCalls: [[String]] = []
    private(set) var launchCalls: [[String]] = []
    var restoreReason: String?
    /// `--said <file>`: what `find --json` answers (F44); none: nothing found.
    var said: Data?
    /// `--default-agent claude|agy`: what `config get sessions.default_agent` answers.
    var defaultAgent: String = AgentKind.claude.rawValue
    /// `--moss-backend claude|agy`: what `config get moss.backend` and `moss status` answer.
    var mossBackend: String = AgentKind.claude.rawValue
    /// `--moss-mode steward|host`: what `config get moss.mode` and `moss status` answer.
    var mossMode: String = MossMode.steward.rawValue
    /// `--moss-tcc-missing`: optional `tcc_documents_access` flag in `moss status --json`.
    var mossTccAccess: Bool?

    init(sessions: Data, asks: Data? = nil, answer: String? = nil, mossChat: Data? = nil,
         moss: String? = nil, mossBackend: String = AgentKind.claude.rawValue,
         mossMode: String = MossMode.steward.rawValue, mossTccAccess: Bool? = nil,
         restartResult: String? = nil, rebuildResult: String? = nil,
         queueReason: String? = nil, cancelReason: String? = nil,
         restartDelay: Double = 0, rebuildDelay: Double = 0, restoreReason: String? = nil,
         said: Data? = nil, defaultAgent: String = AgentKind.claude.rawValue) {
        self.sessions = sessions
        self.said = said
        self.asks = asks
        self.answer = answer
        self.mossChat = mossChat
        self.moss = moss
        self.mossBackend = mossBackend
        self.mossMode = mossMode
        self.mossTccAccess = mossTccAccess
        self.restartResult = restartResult
        self.rebuildResult = rebuildResult
        self.queueReason = queueReason
        self.cancelReason = cancelReason
        self.restartDelay = restartDelay
        self.rebuildDelay = rebuildDelay
        self.restoreReason = restoreReason
        self.defaultAgent = defaultAgent
    }

    func run(_ executable: String, _ arguments: [String], timeout: Double) async throws -> CommandResult {
        func ok(_ text: String) -> CommandResult { CommandResult(status: 0, stdout: Data(text.utf8), stderr: "") }
        if let command = arguments.first, ["new", "restore", "restart", "adopt"].contains(command) { launchCalls.append(arguments) }
        if arguments.first == "find" {
            return ok(said.map { String(decoding: $0, as: UTF8.self) }
                ?? #"{"schema":1,"query":"","partial":false,"indexing":false,"matches":[]}"#)
        }
        if arguments.first == "check-directory" {
            directoryCalls.append(arguments)
            let top = try JSONSerialization.jsonObject(with: sessions) as? [String: Any] ?? [:]
            let rows = top["sessions"] as? [[String: Any]] ?? []
            let explicit = top["directory_checks"] as? [[String: Any]] ?? []
            let paths = arguments.drop(while: { $0 != "--" }).dropFirst()
            let results: [[String: Any]] = paths.map { path in
                var result = explicit.first(where: { $0["path"] as? String == path })
                    ?? rows.first(where: { $0["cwd"] as? String == path })?["working_directory"] as? [String: Any]
                    ?? ["ok": false, "canonical": NSNull(), "reason": "cwd_unavailable", "source_resolved": false]
                result["path"] = path
                return result
            }
            return CommandResult(status: 0, stdout: try JSONSerialization.data(withJSONObject: ["schema": 1, "results": results]), stderr: "")
        }
        if arguments.first == "new" {
            newCalls.append(arguments)
            print("cc-moss " + arguments.map(Self.quoted).joined(separator: " "))
            let directory = arguments.firstIndex(of: "-C").flatMap { arguments.indices.contains($0 + 1) ? arguments[$0 + 1] : nil } ?? "/demo/project"
            let agent = arguments.firstIndex(of: "--agent").flatMap { arguments.indices.contains($0 + 1) ? arguments[$0 + 1] : nil } ?? defaultAgent
            let name = arguments.count > 1 ? arguments[1] : "demo"
            var top = try JSONSerialization.jsonObject(with: sessions) as? [String: Any] ?? [:]
            let mode = top["new_mode"] as? String ?? "starting"
            if mode == "failed" { return CommandResult(status: 1, stdout: Data(), stderr: "cwd_changed: working directory changed") }
            let identity = "00000000-0000-4000-8000-000000000123"
            let connection = ["session_id": "$123", "pane_id": "%123", "socket": "/demo/isolated-socket"]
            if mode == "registered" {
                var rows = top["sessions"] as? [[String: Any]] ?? []
                rows.append(["id": "FRESH", "agent": agent, "session_id": identity, "name": name + "-2", "cwd": directory,
                             "status": "running", "busy": false, "last_active_at": "2026-10-22T12:01:00Z", "notes": [:], "tmux": connection])
                top["sessions"] = rows
                sessions = try JSONSerialization.data(withJSONObject: top)
            }
            let receipt: [String: Any] = ["schema": 1, "result": mode == "unconfirmed" ? "unconfirmed" : "starting", "session_id": identity,
                                           "agent": agent, "name": name + "-2", "cwd": directory, "slot_id": NSNull(),
                                           "tmux": mode == "unconfirmed" ? NSNull() : connection as Any]
            return CommandResult(status: 0, stdout: try JSONSerialization.data(withJSONObject: receipt), stderr: "")
        }
        if arguments.first == "restore" {
            restoreCalls.append(arguments)
            print("cc-moss " + arguments.map(Self.quoted).joined(separator: " "))
            let list = (try? Snapshot.decode(sessions).sessions) ?? []
            let session = list.first { $0.target == arguments.last }
            var result: [String: Any] = ["id": session?.id ?? "demo", "name": session?.title ?? "demo", "ok": restoreReason == nil]
            if let restoreReason { result["reason"] = restoreReason }
            else { result["result"] = "starting" }
            // `--restore-reason empty-results`: the exact target is no longer restorable.
            let results = restoreReason == "empty-results" ? [] : [result]
            return CommandResult(status: 0, stdout: try JSONSerialization.data(withJSONObject: ["schema": 1, "results": results]), stderr: "")
        }
        if arguments.first == "restart" {
            print("cc-moss " + arguments.map(Self.quoted).joined(separator: " "))
            fflush(stdout)
            let list = (try? Snapshot.decode(sessions).sessions) ?? []
            // `restart --stale`: one line per flagged session, as the CLI answers.
            if arguments.contains("--stale") {
                let results: [[String: Any]] = Restart.stale(list).map {
                    ["name": $0.title, "session_id": $0.sessionId, "result": $0.busy ? "queued" : "starting"]
                }
                return CommandResult(status: 0, stdout: try JSONSerialization.data(withJSONObject: ["schema": 1, "results": results]), stderr: "")
            }
            let target = arguments.last
            let session = list.first { $0.id == target || $0.target == target || $0.name == target }
            let rebuilding = arguments.contains("--rebuild-pane")
            let delay = rebuilding ? rebuildDelay : restartDelay
            if delay > 0 { try await Task.sleep(for: .seconds(delay)) }
            let proxy = ["pty-proxy", "pty-proxy-missing", "confirmation-stale"].contains(restartResult ?? "")
            let forced = rebuilding ? rebuildResult : restartResult
            let typedFailures = ["quit-timeout", "signal-failed", "process-unknown", "unsafe-terminal", "confirmation-stale", "busy", "in-progress"]
            let terminalFailure = forced.flatMap { typedFailures.contains($0) ? $0 : nil }
            let stale = rebuilding && restartResult == "confirmation-stale"
            let reason = terminalFailure != nil && (rebuilding || !proxy) ? terminalFailure
                : proxy && (!rebuilding || stale) ? (stale ? "confirmation-stale" : "pty-proxy") : nil
            let outcome = reason != nil ? "refused" : arguments.contains("--cancel") ? "cancelled"
                : proxy && rebuilding ? (rebuildResult ?? "starting")
                : forced ?? (session?.busy == true ? "queued" : "starting")
            var result: [String: Any] = ["name": session?.title ?? "demo", "result": outcome]
            if outcome == "queued", let queueReason { result["reason"] = queueReason }
            if outcome == "cancelled", let cancelReason {
                result["reason"] = cancelReason
                result["message"] = "No queued operation."
            }
            if outcome == "refused" {
                result["reason"] = reason ?? "model-unresolved"
                result["message"] = "Demo detail: \(reason ?? "model-unresolved"). The operation did not complete."
                if proxy, restartResult != "pty-proxy-missing", let session, let socket = session.tmux?.socket, let pane = session.tmux?.paneId {
                    result["rebuild_identity"] = ["slot_id": session.id, "session_id": session.sessionId,
                                                  "claude_pid": 123, "claude_start": "demo-start-a", "tmux_socket": socket,
                                                  "pane_id": pane, "pane_pid": 100, "pane_start": "demo-start-b"] as [String: Any]
                }
            }
            if ["queued", "cancelled"].contains(outcome), let session,
               var top = try JSONSerialization.jsonObject(with: sessions) as? [String: Any],
               var rows = top["sessions"] as? [[String: Any]], let index = rows.firstIndex(where: { $0["id"] as? String == session.id }) {
                rows[index]["restart_queued"] = outcome == "queued"
                top["sessions"] = rows
                sessions = try JSONSerialization.data(withJSONObject: top)
            }
            let data = try JSONSerialization.data(withJSONObject: ["schema": 1, "results": [result]])
            return CommandResult(status: outcome == "refused" ? 1 : 0, stdout: data, stderr: "")
        }
        if arguments.first == "unarchive" {
            // Back into the list: the next `ls` shows it unarchived.
            print("cc-moss " + arguments.map(Self.quoted).joined(separator: " "))
            fflush(stdout)
            let targets = Set(arguments.drop(while: { $0 != "--" }).dropFirst())
            var results: [[String: Any]] = []
            if var top = try JSONSerialization.jsonObject(with: sessions) as? [String: Any],
               var rows = top["sessions"] as? [[String: Any]] {
                for i in rows.indices where targets.contains(rows[i]["id"] as? String ?? "") {
                    rows[i]["archived_at"] = NSNull()
                    results.append(["name": rows[i]["name"] ?? "demo", "result": "unarchived"])
                }
                top["sessions"] = rows
                sessions = try JSONSerialization.data(withJSONObject: top)
            }
            return ok(String(decoding: try JSONSerialization.data(withJSONObject: ["schema": 1, "results": results]), as: UTF8.self))
        }
        switch Array(arguments.prefix(2)) {
        case ["config", "get"] where arguments.count >= 3 && arguments[2] == AgentKind.defaultAgentConfigKey:
            return ok(#"{"schema":1,"ok":true,"key":"sessions.default_agent","value":"\#(defaultAgent)"}"#)
        case ["config", "set"] where arguments.count >= 4 && arguments[2] == AgentKind.defaultAgentConfigKey:
            defaultAgent = arguments[3]
            return ok(#"{"schema":1,"ok":true,"key":"sessions.default_agent","value":"\#(defaultAgent)"}"#)
        case ["config", "get"] where arguments.count >= 3 && arguments[2] == AgentKind.mossBackendConfigKey:
            return ok(#"{"schema":1,"ok":true,"key":"moss.backend","value":"\#(mossBackend)"}"#)
        case ["config", "set"] where arguments.count >= 4 && arguments[2] == AgentKind.mossBackendConfigKey:
            mossBackend = arguments[3]
            return ok(#"{"schema":1,"ok":true,"key":"moss.backend","value":"\#(mossBackend)"}"#)
        case ["config", "get"] where arguments.count >= 3 && arguments[2] == MossMode.configKey:
            return ok(#"{"schema":1,"ok":true,"key":"moss.mode","value":"\#(mossMode)"}"#)
        case ["config", "set"] where arguments.count >= 4 && arguments[2] == MossMode.configKey:
            mossMode = arguments[3]
            return ok(#"{"schema":1,"ok":true,"key":"moss.mode","value":"\#(mossMode)"}"#)
        case ["ask", "list"]:
            return CommandResult(status: 0, stdout: asks ?? Data(#"{"schema":1,"asks":[]}"#.utf8), stderr: "")
        case ["ask", "take"]:
            return ok("")
        case ["moss", "chat"]:
            let all = mossChat ?? Data(#"{"schema":1,"messages":[]}"#.utf8)
            // `--limit N`: the newest N, as cc-moss reads them.
            guard let i = arguments.firstIndex(of: "--limit"), i + 1 < arguments.count, let n = Int(arguments[i + 1]),
                  var top = try? JSONSerialization.jsonObject(with: all) as? [String: Any],
                  let list = top["messages"] as? [Any] else {
                return CommandResult(status: 0, stdout: all, stderr: "")
            }
            top["messages"] = Array(list.suffix(n))
            return CommandResult(status: 0, stdout: (try? JSONSerialization.data(withJSONObject: top)) ?? all, stderr: "")
        case ["moss", "status"]:
            return ok(Self.mossStatus(moss, backend: mossBackend, mode: mossMode, tccAccess: mossTccAccess))
        case ["moss", "restart"]:
            return ok("")
        case ["moss", "say"]:
            print("cc-moss " + arguments.map(Self.quoted).joined(separator: " "))
            fflush(stdout)
            return ok(#"{"schema":1,"id":"1760608999000-000000"}"#)
        case ["ask", "answer"]:
            print("cc-moss " + arguments.map(Self.quoted).joined(separator: " "))
            fflush(stdout)
            func line(_ result: String) -> Data { Data(#"{"schema":1,"result":"\#(result)","session":"demo"}"#.utf8) }
            switch answer {
            case "late": return CommandResult(status: 1, stdout: line("too-late"), stderr: "cc-moss: too late: it already moved on\n")
            case "not-waiting": return CommandResult(status: 0, stdout: line("not-waiting"), stderr: "")
            case "refused": return CommandResult(status: 1, stdout: Data(), stderr: "cc-moss: the session could not use that answer\n")
            default: return CommandResult(status: 0, stdout: line("answered"), stderr: "")
            }
        default:
            // `ls --json --all`: the same, plus two sessions closed a few days ago.
            if arguments.contains("--all") { return CommandResult(status: 0, stdout: Self.withClosed(sessions), stderr: "") }
            return CommandResult(status: 0, stdout: sessions, stderr: "")
        }
    }

    /// Copies of the second and fourth sessions, named "…-v1", closed 3 days before `L.clock()`.
    static func withClosed(_ data: Data) -> Data {
        guard var top = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              var list = top["sessions"] as? [[String: Any]], list.count >= 4 else { return data }
        let when = ISO8601DateFormatter().string(from: L.clock().addingTimeInterval(-3 * 86_400))
        for (i, source) in [list[1], list[3]].enumerated() {
            var s = source
            s["id"] = "0CL\(i)"
            s["name"] = ((source["name"] as? String) ?? "session") + "-v1"
            s["status"] = "closed"
            s["busy"] = false
            s["last_active_at"] = when
            s["ended_at"] = when
            list.append(s)
        }
        top["sessions"] = list
        return (try? JSONSerialization.data(withJSONObject: top)) ?? data
    }

    /// `moss status --json` for a demo state, Moss started 2 hours 5 minutes before `L.clock()`.
    static func mossStatus(_ state: String?, backend: String = AgentKind.claude.rawValue,
                           mode: String = MossMode.steward.rawValue, tccAccess: Bool? = nil) -> String {
        let f = ISO8601DateFormatter()
        let since = f.string(from: L.clock().addingTimeInterval(-2 * 3600 - 300))
        let patrolAt = f.string(from: L.clock().addingTimeInterval(-4 * 60))
        let tccField = tccAccess.map { #","tcc_documents_access":\#($0 ? "true" : "false")"# } ?? ""
        let kubeField: String = {
            guard mode == MossMode.host.rawValue else { return "" }
            let approvals = state == "waiting" ? 2 : 0
            let connected = state != "offline" && state != "off" && state != "nodaemon" && state != "failing"
            let workers = connected ? 1 : 0
            return #","kube":{"bot_name":"Moss","slack_enabled":true,"slack_connected":\#(connected ? "true" : "false"),"slack_workspace":"Acme Workspace","slack_file_scopes_ready":true,"slack_keychain_locked":false,"todos_doing":2,"todos_open":5,"pending_approvals":\#(approvals),"warm_workers":\#(workers),"warm_worker_max_mins":14,"patrol_last_at":"\#(patrolAt)","patrol_quiet_hours":false,"patrol_quiet_window":"23:00-08:00","patrol_quota_state":"ok","tracked_sessions":13,"nudged_count":148,"archived_count":32,"hourly_activity":[4,6,2,1,0,0,2,5,9,14,20,16,12,18,11,8,13,9,6,10,12,8,5,3],"has_memory_file":true,"memory_pct":34,"indexed_docs":27,"journal_entries":19}"#
        }()
        let meta = #","backend":"\#(backend)","mode":"\#(mode)"\#(tccField)\#(kubeField)"#
        let up = #""schema":1,"enabled":true,"running":true,"since":"\#(since)","restarts":0,"daemon_running":true,"account":"subscription"\#(meta)"#
        return switch state {
        case "thinking": "{\(up),\"activity\":\"thinking\",\"queued\":0}"
        case "queued": "{\(up),\"activity\":\"thinking\",\"queued\":2}"
        case "waiting": "{\(up),\"activity\":\"waiting\",\"queued\":1}"
        case "api": "{\(up.replacingOccurrences(of: "subscription", with: "api")),\"activity\":\"idle\",\"queued\":0}"
        case "stuck": "{\(up),\"activity\":\"idle\",\"queued\":1,\"input_busy\":true}"
        case "blocked": "{\(up),\"activity\":\"blocked\",\"blocked\":{\"kind\":\"bypass_warning\",\"since\":\"\(since)\"},\"queued\":2}"
        case "off": #"{"schema":1,"enabled":false,"running":false,"activity":"off","queued":0\#(meta)}"#
        case "offline": #"{"schema":1,"enabled":true,"running":false,"activity":"offline","queued":0\#(meta)}"#
        case "failing": #"{"schema":1,"enabled":true,"running":false,"last_error":"Claude Code exited right after it started","activity":"offline","queued":0\#(meta)}"#
        case "nodaemon": #"{"schema":1,"enabled":true,"running":false,"daemon_running":false,"activity":"offline","queued":0\#(meta)}"#
        default: "{\(up),\"activity\":\"idle\",\"queued\":0}"
        }
    }

    /// The demo sessions plus a running Moss, so the Moss page can offer its terminal.
    static func withMoss(_ data: Data) -> Data {
        guard var top = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              var list = top["sessions"] as? [[String: Any]], var moss = list.first else { return data }
        moss["id"] = "0MOSS"
        moss["name"] = "moss"
        moss["role"] = "moss"
        moss["status"] = "running"
        moss["busy"] = false
        moss["attention"] = NSNull()
        moss["last_prompt"] = "[Update] release-notes finished its turn" // never shown: Moss isn't in the list
        moss["cwd"] = "/Users/demo/.local/state/cc-moss/moss"
        if var tmux = moss["tmux"] as? [String: Any] {
            tmux["session_name"] = "moss"
            moss["tmux"] = tmux
        }
        list.append(moss)
        top["sessions"] = list
        return (try? JSONSerialization.data(withJSONObject: top)) ?? data
    }

    /// Only question `id` of an `ask list --json` file.
    /// `--ask a,b`: only those questions (one id, or several).
    static func keep(_ ids: String, in data: Data) -> Data {
        guard var top = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let list = top["asks"] as? [[String: Any]] else { return data }
        let wanted = Set(ids.split(separator: ",").map(String.init))
        top["asks"] = list.filter { ($0["id"] as? String).map(wanted.contains) ?? false }
        return (try? JSONSerialization.data(withJSONObject: top)) ?? data
    }

    /// Mixes Claude Code and Antigravity (`agy`) sessions into a demo snapshot and enables
    /// new-session capabilities so `--mix-agents` renders both mixed rows and the `+ New Session` form.
    static func withMixedAgents(_ data: Data) -> Data {
        guard var top = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              var list = top["sessions"] as? [[String: Any]] else { return data }
        for i in list.indices {
            list[i]["agent"] = i.isMultiple(of: 2) ? AgentKind.claude.rawValue : AgentKind.agy.rawValue
            if list[i]["working_directory"] == nil, let cwd = list[i]["cwd"] as? String {
                list[i]["working_directory"] = ["ok": true, "canonical": cwd, "source_resolved": true]
            }
        }
        top["sessions"] = list
        if top["capabilities"] == nil {
            top["capabilities"] = [
                "working_directory": 1,
                "new_receipt": 1,
                "exact_restore": 1,
                "record_target": 1,
                "agents": [AgentKind.claude.rawValue, AgentKind.agy.rawValue],
            ] as [String: Any]
        }
        return (try? JSONSerialization.data(withJSONObject: top)) ?? data
    }

    /// As a shell would need it.
    static func quoted(_ arg: String) -> String {
        let plain = arg.allSatisfy { $0.isLetter || $0.isNumber || "-_./:=,".contains($0) }
        return plain && !arg.isEmpty ? arg : "'" + arg.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }
}

/// Off-screen showcase for Direction B vector icons, tiles, monochrome badges, and sliding switches.
private struct BrandIconShowcase: View {
    @State private var formAgent: AgentKind = .agy
    @State private var settingsAgent: AgentKind = .claude
    private let sizes: [CGFloat] = [12, 14, 16, 18, 22, 32]

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            Text("Direction B · Official Fill Vector Assets")
                .font(.system(size: 14, weight: .semibold))

            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 16) {
                    Text("Glyph").font(.system(size: 11, design: .monospaced)).foregroundStyle(.tertiary).frame(width: 56, alignment: .leading)
                    ForEach(sizes, id: \.self) { size in
                        Text("\(Int(size))pt").font(.system(size: 10, design: .monospaced)).foregroundStyle(.tertiary).frame(width: 36)
                    }
                    Text("22pt Tile").font(.system(size: 10, design: .monospaced)).foregroundStyle(.tertiary).frame(width: 58)
                }
                ForEach(BrandGlyph.allCases, id: \.self) { glyph in
                    HStack(spacing: 16) {
                        Text(glyph.rawValue).font(.system(size: 12, weight: .medium)).foregroundStyle(.secondary).frame(width: 56, alignment: .leading)
                        ForEach(sizes, id: \.self) { size in
                            BrandGlyphMark(glyph: glyph, size: size)
                                .foregroundStyle(.primary)
                                .frame(width: 36, height: 34)
                        }
                        BrandTile(glyph, size: 22)
                            .frame(width: 58, height: 34)
                    }
                }
            }
            .padding(12)
            .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(Color.primary.opacity(0.03)))

            HStack(spacing: 10) {
                Text("Row Badges").font(.system(size: 12, weight: .medium)).foregroundStyle(.secondary)
                AgentMicroBadge(agent: .claude)
                AgentMicroBadge(agent: .agy)
                AgentMicroBadge(agent: .claude, showLabel: false)
                AgentMicroBadge(agent: .agy, showLabel: false)
            }

            VStack(alignment: .leading, spacing: 10) {
                Text("New Session Sliding Switch").font(.system(size: 12, weight: .medium)).foregroundStyle(.secondary)
                AgentSlidingSwitch(selection: $formAgent, style: .form)
                    .frame(width: 280)
                Text("Settings › General Compact Switch").font(.system(size: 12, weight: .medium)).foregroundStyle(.secondary)
                AgentSlidingSwitch(selection: $settingsAgent, style: .compact)
            }
        }
        .frame(width: 440, alignment: .leading)
    }
}

/// Takes the keyboard like the real panel (`KeyPanel`), so a probe's clicks and root shortcuts land.
private final class ProbeWindow: KeyPanel {}
#endif
