import Foundation

/// Steps of the standalone guided Slack setup wizard.
public enum SlackSetupStep: Int, CaseIterable, Equatable, Sendable {
    case createApp = 0
    case credentials = 1
    case verify = 2

    public var number: Int { rawValue + 1 }

    public func title(lang: Lang = L.lang) -> String {
        switch self {
        case .createApp: lang == .zh ? "创建应用" : "Create App"
        case .credentials: lang == .zh ? "填入凭据" : "Credentials"
        case .verify: lang == .zh ? "验证就绪" : "Verify & Ready"
        }
    }
}

/// Editable credential form state for Step 2 of the Slack setup wizard.
/// Enforces mandatory Owner Member ID alongside Bot and App-Level tokens.
public struct SlackSetupDraft: Equatable, Sendable {
    public var botToken: String
    public var appToken: String
    public var ownerUserId: String

    public init(botToken: String = "", appToken: String = "", ownerUserId: String = "") {
        self.botToken = botToken
        self.appToken = appToken
        self.ownerUserId = ownerUserId
    }

    public var trimmedBotToken: String {
        botToken.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    public var trimmedAppToken: String {
        appToken.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    public var trimmedOwnerUserId: String {
        ownerUserId.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    public var isBotTokenValid: Bool {
        SlackPolicyGuard.isValidBotToken(trimmedBotToken)
    }

    public var isAppTokenValid: Bool {
        SlackPolicyGuard.isValidAppToken(trimmedAppToken)
    }

    public var isOwnerIdValid: Bool {
        SlackPolicyGuard.isValidUserId(trimmedOwnerUserId)
    }

    public var canSubmit: Bool {
        isBotTokenValid && isAppTokenValid && isOwnerIdValid
    }

    /// True when an App-Level token (`xapp-`) was pasted into the Bot Token field.
    public var isBotTokenActuallyAppToken: Bool {
        SlackPolicyGuard.isValidAppToken(trimmedBotToken)
    }

    /// True when a Bot token (`xoxb-`) was pasted into the App Token field.
    public var isAppTokenActuallyBotToken: Bool {
        SlackPolicyGuard.isValidBotToken(trimmedAppToken)
    }

    /// True when at least one token field holds the other field's prefix and
    /// swapping would move it into the right place.
    public var areTokensSwapped: Bool {
        isBotTokenActuallyAppToken || isAppTokenActuallyBotToken
    }

    /// Swaps `botToken` and `appToken` in place for one-click recovery.
    public mutating func swapTokens() {
        let oldBot = botToken
        botToken = appToken
        appToken = oldBot
    }

    /// Inline format guidance for Bot Token while typing (returns `nil` when empty or valid).
    public func botTokenFieldHint(lang: Lang = L.lang) -> String? {
        guard !trimmedBotToken.isEmpty, !isBotTokenValid else { return nil }
        if isBotTokenActuallyAppToken {
            return lang == .zh
                ? "这是 App Token（xapp- 开头），放到下一格就行。"
                : "This is an App Token (starts with xapp-). Move it to the next field."
        }
        return lang == .zh
            ? "需要 xoxb- 开头（OAuth & Permissions → Bot User OAuth Token），不是 Signing Secret。"
            : "Needs to start with xoxb- (OAuth & Permissions → Bot User OAuth Token), not Signing Secret."
    }

    /// Inline format guidance for App Token while typing (returns `nil` when empty or valid).
    public func appTokenFieldHint(lang: Lang = L.lang) -> String? {
        guard !trimmedAppToken.isEmpty, !isAppTokenValid else { return nil }
        if isAppTokenActuallyBotToken {
            return lang == .zh
                ? "这是 Bot Token（xoxb- 开头），放到上一格就行。"
                : "This is a Bot Token (starts with xoxb-). Move it to the field above."
        }
        return lang == .zh
            ? "需要 xapp- 开头（Basic Information → App-Level Tokens 生成）。"
            : "Needs to start with xapp- (Basic Information → App-Level Tokens)."
    }

    /// Inline format guidance for Owner Member ID while typing (returns `nil` when empty or valid).
    public func ownerFieldHint(lang: Lang = L.lang) -> String? {
        guard !trimmedOwnerUserId.isEmpty, !isOwnerIdValid else { return nil }
        return lang == .zh
            ? "需要以 U 或 W 开头（8–16 位大写字母或数字），可在 Slack 个人资料右侧菜单复制。"
            : "Starts with U or W (8–16 uppercase letters or digits), found under your Slack Profile menu."
    }

    /// Clears secret tokens from memory while keeping the non-secret Owner ID intact.
    public mutating func clearTokens() {
        botToken = ""
        appToken = ""
    }

    /// Plain, calm validation message for the first invalid field, or `nil` when ready.
    public func validationError(lang: Lang = L.lang) -> String? {
        if areTokensSwapped {
            return lang == .zh
                ? "Bot Token（xoxb-）和 App Token（xapp-）填反了，点一下互换即可。"
                : "Bot Token (xoxb-) and App Token (xapp-) look swapped. Swap them to continue."
        }
        if !isBotTokenValid {
            return lang == .zh
                ? "Bot Token 需要以 xoxb- 开头，且不含空格。"
                : "Bot Token needs to start with xoxb- and contain no spaces."
        }
        if !isAppTokenValid {
            return lang == .zh
                ? "App Token 需要以 xapp- 开头，且不含空格。"
                : "App Token needs to start with xapp- and contain no spaces."
        }
        if !isOwnerIdValid {
            return lang == .zh
                ? "Owner 成员 ID 需要以 U 或 W 开头，共 8–16 位大写字母或数字。"
                : "Owner Member ID needs to start with U or W (8–16 uppercase letters or digits)."
        }
        return nil
    }
}

/// Live verification state machine for Step 3 of the Slack setup wizard.
public struct SlackVerifyChecklist: Equatable, Sendable {
    public enum ItemState: Equatable, Sendable {
        case pending
        case running
        case passed(String)
        case warning(String)
        case failed(String)

        public var isPassed: Bool {
            if case .passed = self { return true }
            return false
        }

        public var isWarning: Bool {
            if case .warning = self { return true }
            return false
        }

        public var isFailed: Bool {
            if case .failed = self { return true }
            return false
        }

        public var isRunning: Bool {
            self == .running
        }

        public var isPendingOrRunning: Bool {
            self == .pending || self == .running
        }

        public var detailText: String? {
            switch self {
            case .pending, .running:
                return nil
            case let .passed(text), let .warning(text), let .failed(text):
                return text
            }
        }
    }

    public var credentialsSaved: ItemState
    public var slackOnline: ItemState
    public var ownerBound: ItemState
    public var fileScopes: ItemState

    public init(
        credentialsSaved: ItemState = .pending,
        slackOnline: ItemState = .pending,
        ownerBound: ItemState = .pending,
        fileScopes: ItemState = .pending
    ) {
        self.credentialsSaved = credentialsSaved
        self.slackOnline = slackOnline
        self.ownerBound = ownerBound
        self.fileScopes = fileScopes
    }

    public static func initial() -> SlackVerifyChecklist {
        SlackVerifyChecklist()
    }

    /// Ready once credentials are saved, Slack is online, Owner is bound,
    /// and the optional file-scopes check has finished (passed or non-blocking warning).
    public var isReady: Bool {
        credentialsSaved.isPassed
            && slackOnline.isPassed
            && ownerBound.isPassed
            && !fileScopes.isPendingOrRunning
            && !fileScopes.isFailed
    }

    public var hasFailure: Bool {
        credentialsSaved.isFailed
            || slackOnline.isFailed
            || ownerBound.isFailed
            || fileScopes.isFailed
    }

    public var isRunning: Bool {
        credentialsSaved.isRunning
            || slackOnline.isRunning
            || ownerBound.isRunning
            || fileScopes.isRunning
    }

    public var canFinish: Bool {
        isReady
    }

    public mutating func beginSavingCredentials() {
        credentialsSaved = .running
        slackOnline = .pending
        ownerBound = .pending
        fileScopes = .pending
    }

    public mutating func markCredentialsSaved(lang: Lang = L.lang) {
        credentialsSaved = .passed(lang == .zh ? "已存入系统钥匙串" : "Saved in Keychain")
        slackOnline = .running
        ownerBound = .pending
        fileScopes = .pending
    }

    public mutating func markCredentialsFailed(_ reason: String) {
        credentialsSaved = .failed(reason)
        slackOnline = .pending
        ownerBound = .pending
        fileScopes = .pending
    }

    public mutating func beginRecheckingConnection() {
        slackOnline = .running
        ownerBound = .pending
        fileScopes = .pending
    }

    public mutating func markConnectionFailed(_ reason: String) {
        slackOnline = .failed(reason)
        ownerBound = .pending
        fileScopes = .pending
    }

    /// Applies a live `SlackStatus` snapshot once credentials have been saved.
    public mutating func applyStatus(
        _ status: SlackStatus,
        submittedOwnerId: String,
        lang: Lang = L.lang
    ) {
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }

        if status.keychainLocked {
            slackOnline = .failed(t(
                "Unlock your login Keychain, then retry.",
                "先解锁本机登录钥匙串，再点重试。"
            ))
            ownerBound = .pending
            fileScopes = .pending
            return
        }

        guard status.connected else {
            let reason = status.lastError ?? t(
                "Slack hasn't come online yet. Check your tokens and network, then retry.",
                "Slack 还没连上，核对凭据和网络后再试一次。"
            )
            markConnectionFailed(reason)
            return
        }

        let onlineSummary: String = {
            let ws = status.workspaceName
            let bot = status.botName.map { "@\($0)" }
            switch (ws, bot) {
            case let (w?, b?): return "\(w) · \(b)"
            case let (w?, nil): return w
            case let (nil, b?): return b
            case (nil, nil): return t("Connected", "已连接")
            }
        }()
        slackOnline = .passed(onlineSummary)

        let cleanSubmitted = submittedOwnerId.trimmingCharacters(in: .whitespacesAndNewlines)
        let effectiveOwner = status.ownerUserId ?? (cleanSubmitted.isEmpty ? nil : cleanSubmitted)
        if let effectiveOwner, SlackPolicyGuard.isValidUserId(effectiveOwner) {
            let display = status.ownerDisplay(fallbackOwnerUserId: cleanSubmitted, lang: lang)
            ownerBound = .passed(display)
        } else {
            ownerBound = .failed(t(
                "Owner Member ID wasn't bound. Check the ID and try again.",
                "Owner 成员 ID 还没绑定好，核对后再试一次。"
            ))
            fileScopes = .pending
            return
        }

        if status.fileScopesReady {
            fileScopes = .passed(t("Ready", "已就绪"))
        } else {
            fileScopes = .warning(t(
                "To send images and long reports, click Reinstall App once in Slack.",
                "发图片和长报告前，在 Slack 后台点一次 Reinstall App。"
            ))
        }
    }
}
