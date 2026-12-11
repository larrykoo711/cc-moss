import Foundation

/// Telling you Moss answered (T2.3), by the same rule as every alert (A23):
/// one place, once. Only answers to something you sent from the panel; what
/// was already in the log when the app started is never told.
public struct MossReplyWatch: Sendable {
    /// How many ids each list keeps: far more than a conversation page.
    public static let memory = 500
    /// How long a panel-sent message keeps background chat sync awake waiting
    /// for Moss's reply (just above the 30-minute active reply ceiling).
    public static let awaitingTTL: TimeInterval = 35 * 60

    /// Moss's messages already looked at (the newest `memory`).
    private var seen = RecentSet()
    /// Messages sent from this app, by the id cc-moss gave them.
    private var sentHere = RecentSet()
    /// Panel-sent ids that have not yet received a reply or failed, with send timestamps.
    private var awaiting: [String: Date] = [:]
    /// A first conversation has been read: the history it held is old news.
    private var primed = false

    public init() {}

    /// The panel sent a message and cc-moss gave it this id.
    public mutating func sent(_ id: String, at now: Date = Date()) {
        sentHere.insert(id, keeping: Self.memory)
        awaiting[id] = now
        pruneExpiredAwaiting(at: now)
    }

    /// True while at least one message sent from the panel is still awaiting a reply.
    public func hasAwaiting(at now: Date = Date()) -> Bool {
        awaiting.values.contains { now.timeIntervalSince($0) < Self.awaitingTTL }
    }

    private mutating func pruneExpiredAwaiting(at now: Date) {
        awaiting = awaiting.filter { now.timeIntervalSince($0.value) < Self.awaitingTTL }
    }

    /// How many ids are remembered (tests: it stays small).
    var remembered: (seen: Int, sent: Int) { (seen.count, sentHere.count) }

    /// Mark the watch primed before sending from Host mode (where startup skips `mossChat`).
    /// Only replies whose `replyTo` matches a message sent after priming will surface.
    public mutating func primeIfUnprimed() {
        primed = true
    }

    /// The conversation as just read: Moss's new answers to what you sent
    /// from the panel, each one only once.
    public mutating func arrived(_ messages: [MossMessage], limit: Int? = nil, at now: Date = Date()) -> [MossMessage] {
        let replies = messages.filter { $0.from == .moss }
        defer {
            primed = true
            for id in replies.map(\.id) { seen.insert(id, keeping: Self.memory) }
            for reply in replies {
                if let target = reply.replyTo { awaiting.removeValue(forKey: target) }
            }
            for (index, message) in messages.enumerated() where message.from == .you && awaiting[message.id] != nil {
                if message.delivery == .failed || message.delivery == .replied
                    || messages[(index + 1)...].contains(where: { $0.from == .moss && $0.replyTo == nil }) {
                    awaiting.removeValue(forKey: message.id)
                }
            }
            let pageLimit = limit ?? MossPaging.page
            if messages.count >= pageLimit, let oldestAt = messages.first?.at {
                let present = Set(messages.map(\.id))
                awaiting = awaiting.filter { id, sentAt in
                    present.contains(id) || sentAt >= oldestAt
                }
            }
            pruneExpiredAwaiting(at: now)
        }
        guard primed else { return [] }
        return replies.filter { reply in
            !seen.contains(reply.id) && reply.replyTo.map(sentHere.contains) == true
        }
    }
}

/// A set that keeps only its newest entries.
struct RecentSet: Sendable {
    private var order: [String] = []
    private var members: Set<String> = []

    var count: Int { members.count }

    func contains(_ id: String) -> Bool { members.contains(id) }

    mutating func insert(_ id: String, keeping limit: Int) {
        guard members.insert(id).inserted else { return }
        order.append(id)
        if order.count > limit {
            let drop = order.count - limit
            order.prefix(drop).forEach { members.remove($0) }
            order.removeFirst(drop)
        }
    }
}

/// Where Moss's answer is told: nowhere while you're looking at the Moss
/// page; otherwise where any alert would go (Mo when it's in view, else a
/// notification). Both open the panel on the Moss page.
public enum MossReplyRouter {
    public static func destination(in context: AlertContext, onMossPage: Bool) -> AlertDestination {
        if context.panelOpen && onMossPage { return .none }
        // The panel open on another page doesn't show the answer: tell it as
        // if the panel were closed.
        var elsewhere = context
        elsewhere.panelOpen = false
        return AlertRouter.destination(for: Self.alert, in: elsewhere)
    }

    /// The slot a Moss answer's alert carries: not a session, the Moss page.
    public static let slot = "cc-moss.moss-reply"
    public static let reason = "moss-reply"

    /// Stand-in for the router, which looks only at the context.
    private static let alert = SessionAlert(id: 0, slotId: slot, kind: .mossReply, at: Date(timeIntervalSince1970: 0))

    /// The alert Mo is handed for an answer.
    public static func alert(for reply: MossMessage, id: Int, at: Date) -> SessionAlert {
        SessionAlert(id: id, slotId: slot, kind: .mossReply, name: "Moss", reason: reason, at: at)
    }

    /// The first words of an answer, for a notification.
    public static func excerpt(_ reply: MossMessage, limit: Int = 90, lang: Lang = L.lang) -> String {
        let flat = reply.shownText(lang).split(whereSeparator: \.isNewline)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
            .joined(separator: " ")
        return flat.count > limit ? String(flat.prefix(limit - 1)) + "…" : flat
    }

    /// The notification for an answer: clicking it opens the panel on the Moss page.
    public static func note(for reply: MossMessage, lang: Lang = L.lang) -> AlertNote {
        let title: String = if !reply.buttons.isEmpty {
            lang == .zh ? "Moss 等你确认" : "Moss needs your OK"
        } else {
            lang == .zh ? "Moss 回你了" : "Moss replied"
        }
        return AlertNote(id: "cc-moss.moss.\(reply.id)", title: title,
                         body: excerpt(reply, lang: lang), action: .open, slotId: slot, thread: slot)
    }
}
