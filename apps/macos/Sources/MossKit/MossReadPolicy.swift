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

    /// Executes a Moss read cycle with conditional parallelization:
    /// - `shouldFetchStatus && prePlan.chat`: runs `fetchStatus` and `fetchChat` concurrently;
    ///   commits status first, then re-evaluates `postPlan.chat` against the fresh mode so
    ///   `steward -> host` silently discards the concurrent chat without clearing `chatDirty`.
    /// - `shouldFetchStatus && !prePlan.chat`: runs `fetchStatus` only; if mode flipped
    ///   `host -> steward` and `postPlan.chat` is now true, hydrates chat in the same tick.
    /// - `!shouldFetchStatus && prePlan.chat`: runs `fetchChat` only.
    /// - Neither needed: zero subprocesses spawned.
    public static func execute(
        input: MossReadInput,
        fetchStatus: @Sendable () async -> MossStatusFetch,
        fetchChat: @Sendable () async -> MossChat?
    ) async -> MossReadOutcome {
        let prePlan = plan(
            panelShown: input.panelShown,
            onMossPage: input.onMossPage,
            hasLoaded: input.hasLoaded,
            hasStatus: input.hasStatus,
            chatDirty: input.chatDirty,
            awaitingPanelReply: input.awaitingPanelReply,
            panelJustOpened: input.panelJustOpened,
            isHostMode: input.isHostMode,
            forceChat: input.forceChat
        )
        let shouldFetchStatus = input.forceStatus || prePlan.status
        guard shouldFetchStatus || prePlan.chat else {
            return MossReadOutcome(
                didRun: false,
                status: nil,
                statusAttempted: false,
                statusError: nil,
                appliedChat: nil,
                nextChatDirty: input.chatDirty
            )
        }

        var fetchedStatus: MossStatus?
        var statusError: String?
        var parallelChat: MossChat?
        var didFetchChat = false

        if shouldFetchStatus && prePlan.chat {
            async let statusTask = fetchStatus()
            async let chatTask = fetchChat()
            let (statusResult, chatResult) = await (statusTask, chatTask)
            switch statusResult {
            case let .success(status): fetchedStatus = status
            case let .failure(message): statusError = message
            }
            parallelChat = chatResult
            didFetchChat = true
        } else if shouldFetchStatus {
            switch await fetchStatus() {
            case let .success(status): fetchedStatus = status
            case let .failure(message): statusError = message
            }
        } else {
            parallelChat = await fetchChat()
            didFetchChat = true
        }

        let effectiveHasStatus = input.hasStatus || fetchedStatus != nil
        let effectiveIsHostMode = fetchedStatus.map { $0.mode == .host } ?? input.isHostMode
        let postPlan = plan(
            panelShown: input.panelShown,
            onMossPage: input.onMossPage,
            hasLoaded: input.hasLoaded,
            hasStatus: effectiveHasStatus,
            chatDirty: input.chatDirty,
            awaitingPanelReply: input.awaitingPanelReply,
            panelJustOpened: input.panelJustOpened,
            isHostMode: effectiveIsHostMode,
            forceChat: input.forceChat
        )

        guard postPlan.chat else {
            return MossReadOutcome(
                didRun: true,
                status: fetchedStatus,
                statusAttempted: shouldFetchStatus,
                statusError: statusError,
                appliedChat: nil,
                nextChatDirty: input.chatDirty
            )
        }

        let finalChat: MossChat? = if didFetchChat {
            parallelChat
        } else {
            await fetchChat()
        }

        if let finalChat {
            return MossReadOutcome(
                didRun: true,
                status: fetchedStatus,
                statusAttempted: shouldFetchStatus,
                statusError: statusError,
                appliedChat: finalChat,
                nextChatDirty: false
            )
        } else {
            return MossReadOutcome(
                didRun: true,
                status: fetchedStatus,
                statusAttempted: shouldFetchStatus,
                statusError: statusError,
                appliedChat: nil,
                nextChatDirty: true
            )
        }
    }

    /// Resolves the next `chatDirty` value after `execute(...)` returns, guarding
    /// against concurrent `moss/chat.jsonl` writes that arrived while the read was
    /// in flight:
    /// - If `outcome.nextChatDirty` is `true` (e.g. chat fetch failed), dirty stays `true`.
    /// - Only clears `chatDirty` when `outcome.appliedChat != nil` AND `currentVersion == capturedVersion`.
    /// - When `postPlan.chat == false` (`appliedChat == nil`, `nextChatDirty == false`),
    ///   never overwrites a concurrent `true` set while the read ran.
    public static func resolveChatDirty(
        currentDirty: Bool,
        capturedVersion: UInt64,
        currentVersion: UInt64,
        outcome: MossReadOutcome
    ) -> Bool {
        if outcome.nextChatDirty {
            return true
        }
        if outcome.appliedChat != nil && currentVersion == capturedVersion {
            return false
        }
        return currentDirty
    }

    /// Activity-aware polling cadence while the Moss page is visible on screen.
    public static func pagePollInterval(
        activity: MossActivity?,
        hasPendingPanelReplies: Bool,
        isHostMode: Bool,
        eventStreamActive: Bool
    ) -> TimeInterval {
        if activity == .thinking || hasPendingPanelReplies { return 3 }
        if activity == .off { return 30 }
        if isHostMode { return 15 }
        return eventStreamActive ? 15 : 10
    }
}

/// Result of one `mossStatus` probe passed into `MossReadPolicy.execute`.
public enum MossStatusFetch: Equatable, Sendable {
    case success(MossStatus)
    case failure(String)
}

/// Snapshot of panel visibility, dirtiness, and force flags for one Moss read cycle.
public struct MossReadInput: Equatable, Sendable {
    public var panelShown: Bool
    public var onMossPage: Bool
    public var hasLoaded: Bool
    public var hasStatus: Bool
    public var chatDirty: Bool
    public var awaitingPanelReply: Bool
    public var panelJustOpened: Bool
    public var isHostMode: Bool
    public var forceStatus: Bool
    public var forceChat: Bool

    public init(
        panelShown: Bool,
        onMossPage: Bool,
        hasLoaded: Bool,
        hasStatus: Bool,
        chatDirty: Bool,
        awaitingPanelReply: Bool,
        panelJustOpened: Bool,
        isHostMode: Bool,
        forceStatus: Bool,
        forceChat: Bool
    ) {
        self.panelShown = panelShown
        self.onMossPage = onMossPage
        self.hasLoaded = hasLoaded
        self.hasStatus = hasStatus
        self.chatDirty = chatDirty
        self.awaitingPanelReply = awaitingPanelReply
        self.panelJustOpened = panelJustOpened
        self.isHostMode = isHostMode
        self.forceStatus = forceStatus
        self.forceChat = forceChat
    }
}

/// Outcome returned by `MossReadPolicy.execute` for the caller to commit cleanly.
public struct MossReadOutcome: Equatable, Sendable {
    public var didRun: Bool
    public var status: MossStatus?
    public var statusAttempted: Bool
    public var statusError: String?
    public var appliedChat: MossChat?
    public var nextChatDirty: Bool

    public init(
        didRun: Bool,
        status: MossStatus?,
        statusAttempted: Bool,
        statusError: String?,
        appliedChat: MossChat?,
        nextChatDirty: Bool
    ) {
        self.didRun = didRun
        self.status = status
        self.statusAttempted = statusAttempted
        self.statusError = statusError
        self.appliedChat = appliedChat
        self.nextChatDirty = nextChatDirty
    }
}

/// Dynamic polling cadence for `HostModeSetupSheet` so ready or unfocused sheets
/// stop hammering `cc-moss host check`.
public enum HostSetupPollPolicy {
    /// Returns the next sleep interval in seconds, or `nil` when polling should pause
    /// until the app regains focus.
    public static func interval(hasLoaded: Bool, gateReady: Bool, appActive: Bool) -> TimeInterval? {
        if hasLoaded && gateReady {
            return appActive ? 15 : nil
        }
        return appActive ? 3 : 5
    }
}
