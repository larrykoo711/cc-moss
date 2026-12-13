import Foundation
import MossKit

/// Answering a session's question from the panel or Mo (T1.4). Everything
/// goes through the CLI: `ask list --json` to read, `ask answer … --by
/// desktop` to answer, `ask take --name desktop` to say the app is here.
extension AppModel {
    /// How long a card stays to say how it went.
    static let answeredFor: TimeInterval = 2
    static let lateFor: TimeInterval = 4

    /// Read the questions again: on every refresh (the state folder changed,
    /// the panel opened). One failed read changes nothing (a draft, the
    /// alerts given, Mo's bubble all stay); several in a row, or the
    /// feature switched off, and the questions count as gone.
    func loadAsks() async {
        guard askEnabled, let client else {
            asks = []
            askFeed = AskFeed()
            let change = askDesk.reset()
            if !change.isEmpty { onAsks?(change) }
            return
        }
        let list = try? await client.asks()
        guard let change = askFeed.apply(list, to: &askDesk) else { return }
        asks = list ?? []
        if !change.isEmpty { onAsks?(change) }
    }

    /// Sessions waiting for you without an active or recently-submitted Ask card.
    var waitingForInput: [Session] {
        AskDesk.waitingForInput(sessions, asks: askDesk.cards.map(\.ask))
    }

    /// Every session, Moss included, for naming the one that asked.
    private var everySession: [Session] { (moss.map { [$0] } ?? []) + sessions }

    func askTitle(_ ask: Ask) -> String {
        AskDesk.sessionTitle(ask, sessions: everySession)
    }

    func askSlot(_ ask: Ask) -> String? {
        AskDesk.slot(ask, sessions: everySession)
    }

    func askAgent(_ ask: Ask) -> AgentKind {
        everySession.first(where: { $0.sessionId == ask.sessionId })?.agentKind ?? .claude
    }

    /// The open question of the session in `slot`, if it has one.
    func openAsk(forSlot slot: String) -> AskCard? {
        guard let s = everySession.first(where: { $0.id == slot }) else { return nil }
        return askDesk.open.first { $0.ask.sessionId == s.sessionId }
    }

    /// Change a card (a click, a keystroke); when that makes an answer,
    /// send it. The card stays disabled until cc-moss says how it went.
    func act(on id: String, _ body: (inout AskCard) -> AskReply?) {
        guard let reply = askDesk.edit(id, body), let client else { return }
        Task {
            let outcome = await client.answer(id, with: reply)
            askDesk.finish(id, outcome)
            if case let .failed(message) = outcome, let ask = askDesk.card(id)?.ask {
                report(FailureNotice(action: .answer, subject: .init(name: askTitle(ask), id: ask.sessionId, folder: ask.cwd),
                                     message: message))
            }
            if case .failed = outcome {} else {
                let wait = outcome == .answered ? Self.answeredFor : Self.lateFor
                Task {
                    try? await Task.sleep(nanoseconds: UInt64(wait * 1_000_000_000))
                    askDesk.clear(id)
                }
            }
            refresh()
        }
    }

    /// From a notification or Mo: the panel, on this question.
    func focusAsk(_ id: String) {
        guard askDesk.card(id) != nil else { return }
        askDesk.focused = id
        page = .queue
        askQueue.show(.ask(id), in: queueItems)
    }

    /// The rail's "To Do": open on the next thing waiting.
    func showQueue() {
        page = .queue
        if !queueItems.isEmpty { askQueue.expanded = true }
    }

    /// The "To Do" page's items, in order.
    var queueItems: [AskQueue.Item] {
        AskQueue.items(cards: askDesk.cards, replies: waitingForInput)
    }

    /// How many still wait on you (the rail's badge): sent and answered
    /// cards don't count.
    var queueCount: Int { askDesk.open.count + waitingForInput.count }

    // MARK: - "The app is here"

    /// Start the heartbeat once, with the switch as the CLI's config has it.
    func startTaking() {
        guard taker == nil else { return }
        let taker = AskTaker(enabled: askEnabled) { [weak self] in
            guard let client = self?.client else { return }
            try? await client.take(name: AskTaker.name)
        }
        self.taker = taker
        Task {
            if let value = try? await client?.config("ask.enabled") { askEnabled = value != "false" }
            taker.enabled = askEnabled
            taker.start()
        }
    }

    /// Settings › Notifications: save it for the CLI (and the hook), then
    /// start or stop saying "here".
    func setAskEnabled(_ on: Bool) async throws {
        try await client?.setConfig("ask.enabled", on ? "true" : "false")
        askEnabled = on
        taker?.enabled = on
        refresh()
    }
}
