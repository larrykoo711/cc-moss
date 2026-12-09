import Foundation
import Observation

/// A reply is on its way: the thinking bubble at the end of the
/// conversation, from the moment you send (a command never opens a turn,
/// and status polls lag behind).
public struct MossWaiting: Equatable, Sendable {
    /// "/usage" when what you sent is a command: "Running /usage…".
    public var command: String?
    /// Still in line behind something else Moss is doing.
    public var queued: Bool

    public init(command: String? = nil, queued: Bool = false) {
        self.command = command
        self.queued = queued
    }

    /// Waiting when your newest message has no reply yet and didn't fail;
    /// otherwise only while Moss is in a turn of its own.
    public static func of(_ messages: [MossMessage], activity: MossActivity?) -> MossWaiting? {
        if let i = messages.lastIndex(where: { $0.from == .you }) {
            let mine = messages[i]
            // A reply to it, or anything Moss said after it (a reply cc-moss couldn't tie back).
            let answered = messages.contains { $0.from == .moss && $0.replyTo == mine.id }
                || messages[(i + 1)...].contains { $0.from == .moss && $0.replyTo == nil }
            let open = mine.delivery == nil || mine.delivery == .sending || mine.delivery == .queued || mine.delivery == .sent
            if open && !answered {
                let text = mine.text.trimmingCharacters(in: .whitespacesAndNewlines)
                let command = MossCommand.looksLikeCommand(text)
                    ? text.split(whereSeparator: \.isWhitespace).first.map { String($0).lowercased() } : nil
                // In line only when Moss is busy with something else; queued with
                // Moss free means it's being handed over right now.
                let queued = mine.delivery == .queued
                    && (activity == .thinking || activity == .waiting || activity == .blocked)
                return MossWaiting(command: command, queued: queued)
            }
        }
        return activity == .thinking ? MossWaiting() : nil
    }
}

/// The Moss page's state: the conversation cc-moss keeps, what the panel
/// sent that cc-moss hasn't logged yet, and Moss's status. Sending goes
/// through `say` (`cc-moss moss say`); nothing here touches Moss itself.
@MainActor @Observable
public final class MossDesk {
    /// The conversation as `moss chat --json` last said.
    public private(set) var chat: [MossMessage] = []
    /// Moss's newest quick-bar pin, when cc-moss says.
    public private(set) var pin: MossChat.Pin?
    /// Sent from here and not in `chat` yet: on its way, or refused.
    public private(set) var pending: [MossMessage] = []
    public private(set) var status: MossStatus?
    /// A conversation has been read at least once.
    public private(set) var loaded = false
    /// Failed messages already sent again: no second "Resend".
    public private(set) var resent: Set<String> = []
    /// Moss's newest answer you have seen on the page.
    public private(set) var readThrough: String?
    /// Moss's messages whose suggested replies were used: one per message.
    public private(set) var answered: Set<String> = []
    @ObservationIgnored public var watch = MossReplyWatch()
    /// How a message reaches Moss: `cc-moss moss say`, or a stand-in.
    @ObservationIgnored public var say: @MainActor (String) async throws -> String
    @ObservationIgnored private var serial = 0

    public init(say: @escaping @MainActor (String) async throws -> String) {
        self.say = say
    }

    /// Everything to show, oldest first.
    /// Everything to show, oldest first: the conversation without the
    /// session digests, then what's still on its way.
    public var messages: [MossMessage] {
        let logged = Set(chat.map(\.id))
        return Self.visible(chat) + pending.filter { !logged.contains($0.id) }
    }

    public var activity: MossActivity? { status?.activity }

    /// What the conversation's end shows while a reply is on its way, if anything.
    public var waiting: MossWaiting? { MossWaiting.of(messages, activity: activity) }

    /// Moss can take a message now. Unknown status: let cc-moss decide.
    public var canTalk: Bool { status?.activity.canTalk ?? true }

    /// True when the user sent a message from the panel that has not yet
    /// settled (still in-flight locally, or logged and waiting for Moss's reply).
    public var hasPendingPanelReplies: Bool {
        hasPendingPanelReplies(at: Date())
    }

    public func hasPendingPanelReplies(at now: Date) -> Bool {
        pending.contains {
            $0.delivery != .failed
                && ($0.at.map { now.timeIntervalSince($0) < MossReplyWatch.awaitingTTL } ?? false)
        } || watch.hasAwaiting(at: now)
    }

    /// An answer from Moss you haven't seen on the page.
    public var unread: Bool {
        guard let last = chat.last(where: { $0.from == .moss })?.id else { return false }
        return readThrough.map { last > $0 } ?? true
    }

    /// You're looking at the page: everything Moss said so far is read.
    public func markRead() {
        if let last = chat.last(where: { $0.from == .moss })?.id { readThrough = last }
    }

    public func update(status: MossStatus?) {
        if status != self.status { self.status = status }
    }

    /// A fresh read of the conversation. Returns Moss's new answers to what
    /// you sent from the panel (for the alert); the first read returns none
    /// and counts as read.
    @discardableResult
    public func update(chat new: MossChat, limit: Int? = nil, at now: Date = Date()) -> [MossMessage] {
        let first = !loaded
        loaded = true
        if new.messages != chat { chat = new.messages }
        if new.pin != pin { pin = new.pin }
        let logged = Set(chat.map(\.id))
        let pageLimit = limit ?? MossPaging.page
        let evictedBefore: Date? = chat.count >= pageLimit ? chat.first?.at : nil
        let shouldPrune: (MossMessage) -> Bool = { message in
            if logged.contains(message.id) { return true }
            if message.delivery != .failed,
               let at = message.at,
               now.timeIntervalSince(at) >= MossReplyWatch.awaitingTTL {
                return true
            }
            if message.delivery != .sending && message.delivery != .failed,
               let evictedBefore,
               let at = message.at,
               at < evictedBefore {
                return true
            }
            return false
        }
        if pending.contains(where: shouldPrune) {
            pending.removeAll(where: shouldPrune)
        }
        if first { markRead() }
        return watch.arrived(chat, limit: limit, at: now)
    }

    /// Send `text` to Moss. It shows at once as "sending"; cc-moss's answer
    /// turns it into "queued", or "failed" with cc-moss's reason.
    public func send(_ text: String, at now: Date = Date()) async {
        let text = MossMarkdown.normalised(text).trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        serial += 1
        let local = "local-\(serial)"
        pending.append(MossMessage(id: local, at: now, from: .you, text: text, delivery: .sending))
        do {
            let id = try await say(text)
            watch.sent(id, at: now)
            replace(local) { $0.id = id; $0.delivery = .queued }
        } catch {
            replace(local) { $0.delivery = .failed; $0.error = Self.describe(error) }
        }
    }

    /// One of the replies Moss suggested under `message`: sends it, and the
    /// rest of that row can't be sent any more.
    public func choose(_ reply: String, on message: MessageID) async {
        guard !answered.contains(message) else { return }
        answered.insert(message)
        await send(reply)
    }

    /// One of Moss's abilities: sends its words.
    public func perform(_ action: MossAction, lang: Lang = L.lang) async {
        await send(action.text(lang))
    }

    /// "Resend" under a failed message: the same words again, as a new
    /// message. One refused before reaching cc-moss is replaced.
    public func resend(_ message: MessageID) async {
        guard let m = messages.first(where: { $0.id == message }), m.delivery == .failed else { return }
        if pending.contains(where: { $0.id == message }) {
            pending.removeAll { $0.id == message }
        } else {
            resent.insert(message)
        }
        await send(m.text)
    }

    public typealias MessageID = String

    private func replace(_ id: String, _ change: (inout MossMessage) -> Void) {
        guard let i = pending.firstIndex(where: { $0.id == id }) else { return }
        change(&pending[i])
    }

    static func describe(_ error: Error) -> String {
        switch error {
        case MossClient.Failure.command(let line): line
        case MossClient.Failure.timedOut: L.t("cc-moss took too long to answer.", "cc-moss 太久没回话了。")
        default: L.t("cc-moss couldn't take it.", "cc-moss 没接住这条。")
        }
    }
}
