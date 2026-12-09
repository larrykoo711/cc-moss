import Foundation

/// Decides how much of Moss (`status`, `chat`) to fetch for the current UI
/// visibility and reply state.
///
/// While the menu bar panel is closed (or sitting on another tab) and nothing
/// sent from the panel is awaiting a reply, Slack turns writing `moss/chat.jsonl`
/// should not fork `cc-moss moss status` / `moss chat` or trigger hidden view diffs.
public enum MossReadPolicy {
    public struct Plan: Equatable, Sendable {
        public var status: Bool
        public var chat: Bool

        public init(status: Bool, chat: Bool) {
            self.status = status
            self.chat = chat
        }

        public static let none = Plan(status: false, chat: false)
    }

    /// Which Moss CLI reads should run right now.
    ///
    /// - Parameters:
    ///   - panelShown: whether the menu bar panel is visible on screen.
    ///   - onMossPage: whether the panel's selected page is `.moss`.
    ///   - hasLoaded: whether `mossChat` has been primed at least once (sets the
    ///     initial baseline for `MossReplyWatch` and `readThrough`).
    ///   - hasStatus: whether `mossStatus` has been read at least once.
    ///   - chatDirty: whether `moss/chat.jsonl` changed while chat reads were deferred.
    ///   - awaitingPanelReply: whether the panel sent a message still waiting on an answer.
    ///   - panelJustOpened: true on the `panelShown: false -> true` opening sync so a
    ///     dirty chat refreshes the rail's unread dot once when the user opens the panel.
    ///   - isHostMode: when true, Moss runs as `moss-kube` (Host mode) and the panel
    ///     renders the live status card instead of chat bubbles — `mossChat` is skipped.
    ///   - forceChat: explicit caller demand (Settings, Welcome, "Load earlier", sending
    ///     from the panel, or off-screen `--render`).
    public static func plan(
        panelShown: Bool,
        onMossPage: Bool,
        hasLoaded: Bool,
        hasStatus: Bool = true,
        chatDirty: Bool,
        awaitingPanelReply: Bool,
        panelJustOpened: Bool = false,
        isHostMode: Bool = false,
        forceChat: Bool = false
    ) -> Plan {
        if isHostMode && !forceChat && !awaitingPanelReply {
            return Plan(status: panelShown || !hasStatus, chat: false)
        }
        let needChat: Bool = {
            if forceChat || awaitingPanelReply { return true }
            if !hasLoaded { return true }
            guard panelShown else { return false }
            if onMossPage { return true }
            return panelJustOpened && chatDirty
        }()
        let needStatus = panelShown || !hasStatus || needChat
        return Plan(status: needStatus, chat: needChat)
    }

    /// Whether a `moss/chat.jsonl` FSEvent / poll hit should schedule an immediate
    /// Moss read or just mark the chat dirty for lazy hydration when viewed.
    public static func shouldReadOnChatFileChange(
        panelShown: Bool,
        onMossPage: Bool,
        awaitingPanelReply: Bool,
        isHostMode: Bool = false
    ) -> Bool {
        if awaitingPanelReply { return true }
        if isHostMode { return false }
        return panelShown && onMossPage
    }
}
