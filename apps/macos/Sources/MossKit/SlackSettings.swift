import Foundation

/// The answer of `cc-moss slack status --json` (schema 1, backwards-compatible).
public struct SlackStatus: Equatable, Sendable {
    public var connected: Bool
    public var workspaceName: String?
    public var botUserId: String?
    public var botName: String?
    public var botDisplayName: String?
    public var botAvatarPath: String?
    public var ownerUserId: String?
    public var ownerUsername: String?
    public var ownerDisplayName: String?
    public var ownerAvatarPath: String?
    public var lastError: String?
    /// Explicitly distinguishes macOS Keychain locked state (exit 36 / errSecInteractionNotAllowed)
    /// from an unconfigured or disconnected Slack setup.
    public var keychainLocked: Bool
    /// Whether Slack file upload/download permissions (`files:write` / `files:read`) are verified ready.
    public var fileScopesReady: Bool
    /// Number of pending `skills-user/` proposals waiting for Owner approval.
    public var pendingSkillProposals: Int
    /// Number of active Step-Up confirmations waiting for Owner approval.
    public var pendingStepUpCount: Int

    /// Total number of pending items waiting for Owner confirmation in Slack.
    public var pendingApprovalCount: Int {
        pendingSkillProposals + pendingStepUpCount
    }

    public init(
        connected: Bool = false,
        workspaceName: String? = nil,
        botUserId: String? = nil,
        botName: String? = nil,
        ownerUserId: String? = nil,
        ownerUsername: String? = nil,
        ownerDisplayName: String? = nil,
        lastError: String? = nil,
        keychainLocked: Bool = false,
        fileScopesReady: Bool = false,
        pendingSkillProposals: Int = 0,
        pendingStepUpCount: Int = 0,
        botDisplayName: String? = nil,
        botAvatarPath: String? = nil,
        ownerAvatarPath: String? = nil
    ) {
        self.connected = connected
        self.workspaceName = Self.clean(workspaceName)
        self.botUserId = Self.clean(botUserId)
        self.botName = Self.clean(botName)
        self.botDisplayName = Self.clean(botDisplayName)
        self.botAvatarPath = Self.clean(botAvatarPath)
        self.ownerUserId = Self.clean(ownerUserId)
        self.ownerUsername = Self.clean(ownerUsername)
        self.ownerDisplayName = Self.clean(ownerDisplayName)
        self.ownerAvatarPath = Self.clean(ownerAvatarPath)
        self.lastError = Self.clean(lastError)
        self.keychainLocked = keychainLocked
        self.fileScopesReady = fileScopesReady
        self.pendingSkillProposals = max(0, pendingSkillProposals)
        self.pendingStepUpCount = max(0, pendingStepUpCount)
    }

    private struct Wire: Decodable {
        var schema: Int?
        var connected: Bool?
        var workspace_name: String?
        var bot_user_id: String?
        var bot_name: String?
        var bot_display_name: String?
        var bot_avatar_path: String?
        var owner_user_id: String?
        var owner_username: String?
        var owner_display_name: String?
        var owner_avatar_path: String?
        var last_error: String?
        var keychain_locked: Bool?
        var keychain_status: String?
        var file_scopes_ready: Bool?
        var pending_skill_proposals: Int?
        var pending_step_up_count: Int?
    }

    public static func decode(_ data: Data) throws -> SlackStatus {
        let wire: Wire
        do {
            wire = try JSONDecoder().decode(Wire.self, from: data)
        } catch {
            throw MossClient.Failure.unreadable("\(error)")
        }
        if let schema = wire.schema, schema > 1 {
            throw MossClient.Failure.newerSchema(schema)
        }
        let locked = wire.keychain_locked ?? (wire.keychain_status?.lowercased() == "locked")
        return SlackStatus(
            connected: wire.connected ?? false,
            workspaceName: wire.workspace_name,
            botUserId: wire.bot_user_id,
            botName: wire.bot_name,
            ownerUserId: wire.owner_user_id,
            ownerUsername: wire.owner_username,
            ownerDisplayName: wire.owner_display_name,
            lastError: wire.last_error,
            keychainLocked: locked,
            fileScopesReady: wire.file_scopes_ready ?? false,
            pendingSkillProposals: wire.pending_skill_proposals ?? 0,
            pendingStepUpCount: wire.pending_step_up_count ?? 0,
            botDisplayName: wire.bot_display_name,
            botAvatarPath: wire.bot_avatar_path,
            ownerAvatarPath: wire.owner_avatar_path
        )
    }

    /// Formats the bound Owner combining status metadata and optional configured `owner_user_id`.
    /// Only pairs the resolved username when the effective ID matches `ownerUserId`.
    public func ownerDisplay(fallbackOwnerUserId: String? = nil, lang: Lang = L.lang) -> String {
        let configured = Self.clean(fallbackOwnerUserId)
        let effectiveId = configured ?? ownerUserId
        let matchesStatus = effectiveId != nil && effectiveId == ownerUserId
        return SlackOwnerDisplay.formatted(
            userId: effectiveId,
            username: matchesStatus ? ownerUsername : nil,
            displayName: matchesStatus ? ownerDisplayName : nil,
            lang: lang
        )
    }

    private static func clean(_ value: String?) -> String? {
        guard let trimmed = value?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else {
            return nil
        }
        return trimmed
    }
}

/// What Settings › Slack knows right now: checking, a decoded status, or an error.
public enum SlackCheck: Equatable, Sendable {
    case checking
    case known(SlackStatus)
    case failed(String)

    public var status: SlackStatus? {
        if case .known(let s) = self { s } else { nil }
    }
}

/// Formatting for the `Owner` row in Settings › Slack.
public enum SlackOwnerDisplay: Sendable {
    /// Formats a Slack Owner for display:
    /// - Bound with display name and a distinct username: `Alice Chen · @alice`
    /// - Bound with display name only (or matching username): `Alice Chen`
    /// - Bound with username only: `@alice · U0123456789`
    /// - Bound with ID only: `U0123456789`
    /// - Unbound: `Not set` / `未设置`
    public static func formatted(
        userId: String?,
        username: String?,
        displayName: String? = nil,
        lang: Lang = L.lang
    ) -> String {
        guard let cleanId = userId?.trimmingCharacters(in: .whitespacesAndNewlines), !cleanId.isEmpty else {
            return lang == .zh ? "未设置" : "Not set"
        }
        let cleanDisplay = displayName?.trimmingCharacters(in: .whitespacesAndNewlines)
        let handle: String? = {
            guard let rawUser = username?.trimmingCharacters(in: .whitespacesAndNewlines), !rawUser.isEmpty else {
                return nil
            }
            let stripped = rawUser.hasPrefix("@") ? String(rawUser.dropFirst()) : rawUser
            return stripped.isEmpty ? nil : stripped
        }()

        if let display = cleanDisplay, !display.isEmpty {
            if let handle, handle.caseInsensitiveCompare(display) != .orderedSame {
                return "\(display) · @\(handle)"
            }
            return display
        }
        if let handle {
            return "@\(handle) · \(cleanId)"
        }
        return cleanId
    }
}

/// One workspace member returned by `cc-moss slack directory [--refresh] --json`.
public struct SlackDirectoryMember: Equatable, Identifiable, Sendable {
    public var userId: String
    public var displayName: String
    public var username: String?
    public var avatarPath: String?
    public var isOwner: Bool
    public var isBot: Bool
    public var isWhitelisted: Bool

    public var id: String { userId }

    /// Normalized `@`-stripped handle when `username` is non-empty.
    public var handle: String? {
        guard let raw = username?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else {
            return nil
        }
        let stripped = raw.hasPrefix("@") ? String(raw.dropFirst()) : raw
        return stripped.isEmpty ? nil : stripped
    }

    public init(
        userId: String,
        displayName: String,
        username: String? = nil,
        avatarPath: String? = nil,
        isOwner: Bool = false,
        isBot: Bool = false,
        isWhitelisted: Bool = false
    ) {
        let cleanId = userId.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanUser = Self.clean(username)
        let cleanDisplay = Self.clean(displayName) ?? cleanUser ?? cleanId
        self.userId = cleanId
        self.displayName = cleanDisplay
        self.username = cleanUser
        self.avatarPath = Self.clean(avatarPath)
        self.isOwner = isOwner
        self.isBot = isBot
        self.isWhitelisted = isWhitelisted
    }

    private static func clean(_ value: String?) -> String? {
        guard let trimmed = value?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else {
            return nil
        }
        return trimmed
    }
}

/// One workspace channel returned by `cc-moss slack directory [--refresh] --json`.
public struct SlackDirectoryChannel: Equatable, Identifiable, Sendable {
    public var channelId: String
    public var name: String
    public var isPrivate: Bool
    public var isWhitelisted: Bool

    public var id: String { channelId }

    public init(
        channelId: String,
        name: String,
        isPrivate: Bool = false,
        isWhitelisted: Bool = false
    ) {
        let cleanId = channelId.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        self.channelId = cleanId
        self.name = cleanName.isEmpty ? cleanId : cleanName
        self.isPrivate = isPrivate
        self.isWhitelisted = isWhitelisted
    }
}

/// The answer of `cc-moss slack directory [--refresh] --json` (schema 1).
public struct SlackDirectory: Equatable, Sendable {
    public var connected: Bool
    public var refreshed: Bool
    public var workspaceName: String?
    public var botUserId: String?
    public var botName: String?
    public var botDisplayName: String?
    public var botAvatarPath: String?
    public var ownerUserId: String?
    public var members: [SlackDirectoryMember]
    public var channels: [SlackDirectoryChannel]

    public init(
        connected: Bool = false,
        refreshed: Bool = false,
        workspaceName: String? = nil,
        botUserId: String? = nil,
        botName: String? = nil,
        botDisplayName: String? = nil,
        botAvatarPath: String? = nil,
        ownerUserId: String? = nil,
        members: [SlackDirectoryMember] = [],
        channels: [SlackDirectoryChannel] = []
    ) {
        self.connected = connected
        self.refreshed = refreshed
        self.workspaceName = Self.clean(workspaceName)
        self.botUserId = Self.clean(botUserId)
        self.botName = Self.clean(botName)
        self.botDisplayName = Self.clean(botDisplayName)
        self.botAvatarPath = Self.clean(botAvatarPath)
        self.ownerUserId = Self.clean(ownerUserId)
        self.members = members
        self.channels = channels
    }

    public func member(for userId: String) -> SlackDirectoryMember? {
        let cleanId = userId.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanId.isEmpty else { return nil }
        return members.first { $0.userId == cleanId }
    }

    public func channel(for channelId: String) -> SlackDirectoryChannel? {
        let cleanId = channelId.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanId.isEmpty else { return nil }
        return channels.first { $0.channelId == cleanId }
    }

    private struct MemberWire: Decodable {
        var user_id: String?
        var display_name: String?
        var username: String?
        var avatar_path: String?
        var is_owner: Bool?
        var is_bot: Bool?
        var is_whitelisted: Bool?
    }

    private struct ChannelWire: Decodable {
        var channel_id: String?
        var name: String?
        var is_private: Bool?
        var is_whitelisted: Bool?
    }

    private struct Wire: Decodable {
        var schema: Int?
        var connected: Bool?
        var refreshed: Bool?
        var workspace_name: String?
        var bot_user_id: String?
        var bot_name: String?
        var bot_display_name: String?
        var bot_avatar_path: String?
        var owner_user_id: String?
        var members: [MemberWire]?
        var channels: [ChannelWire]?
    }

    public static func decode(_ data: Data) throws -> SlackDirectory {
        let wire: Wire
        do {
            wire = try JSONDecoder().decode(Wire.self, from: data)
        } catch {
            throw MossClient.Failure.unreadable("\(error)")
        }
        if let schema = wire.schema, schema > 1 {
            throw MossClient.Failure.newerSchema(schema)
        }
        let members: [SlackDirectoryMember] = (wire.members ?? []).compactMap { m in
            guard let uid = Self.clean(m.user_id) else { return nil }
            let resolvedDisplay = Self.clean(m.display_name) ?? Self.clean(m.username) ?? uid
            return SlackDirectoryMember(
                userId: uid,
                displayName: resolvedDisplay,
                username: m.username,
                avatarPath: m.avatar_path,
                isOwner: m.is_owner ?? false,
                isBot: m.is_bot ?? false,
                isWhitelisted: m.is_whitelisted ?? false
            )
        }
        let channels: [SlackDirectoryChannel] = (wire.channels ?? []).compactMap { c in
            guard let cid = Self.clean(c.channel_id) else { return nil }
            let resolvedName = Self.clean(c.name) ?? cid
            return SlackDirectoryChannel(
                channelId: cid,
                name: resolvedName,
                isPrivate: c.is_private ?? false,
                isWhitelisted: c.is_whitelisted ?? false
            )
        }
        return SlackDirectory(
            connected: wire.connected ?? false,
            refreshed: wire.refreshed ?? false,
            workspaceName: wire.workspace_name,
            botUserId: wire.bot_user_id,
            botName: wire.bot_name,
            botDisplayName: wire.bot_display_name,
            botAvatarPath: wire.bot_avatar_path,
            ownerUserId: wire.owner_user_id,
            members: members,
            channels: channels
        )
    }

    private static func clean(_ value: String?) -> String? {
        guard let trimmed = value?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else {
            return nil
        }
        return trimmed
    }
}

/// Snapshot of `config.toml` `[slack]` keys with fail-closed defaults.
public struct SlackConfigSnapshot: Equatable, Sendable {
    public static let enabledKey = "slack.enabled"
    public static let ownerUserIdKey = "slack.owner_user_id"
    public static let allowDmKey = "slack.allow_dm"
    public static let allowedUserIdsKey = "slack.allowed_user_ids"
    public static let allowedChannelIdsKey = "slack.allowed_channel_ids"
    public static let alertTargetKey = "slack.alert_target"
    public static let homeChannelIdKey = "slack.home_channel_id"
    public static let quietHoursKey = "slack.quiet_hours"
    public static let presenceRouteKey = "slack.presence_route"
    public static let awayAfterMinutesKey = "slack.away_after_minutes"
    public static let forwardAskKey = "slack.forward_ask"
    public static let allowHostCommandsKey = "slack.allow_host_commands"

    public var enabled: Bool
    public var ownerUserId: String
    /// Default `true`, enforced fail-closed to Owner / allowlist by the Rust runtime.
    public var allowDm: Bool
    public var allowedUserIds: [String]
    public var allowedChannelIds: [String]
    /// Empty string routes alerts to Owner DM; otherwise a Slack Channel ID (`C...`/`G...`).
    public var alertTarget: String
    public var presenceRoute: Bool
    public var awayAfterMinutes: Int
    public var forwardAsk: Bool
    /// Independent remote Host-mode kill switch (always defaults to `false`).
    public var allowHostCommands: Bool
    /// Optional Slack Channel / Group ID (`C...`/`G...`) for routine updates, daily briefs, and alerts.
    /// Empty string falls back to `alertTarget` -> Owner DM.
    public var homeChannelId: String
    /// Optional local quiet hours window (`HH:MM-HH:MM`, e.g. `23:00-08:00`) holding routine check-ins overnight.
    public var quietHours: String

    public init(
        enabled: Bool = false,
        ownerUserId: String = "",
        allowDm: Bool = true,
        allowedUserIds: [String] = [],
        allowedChannelIds: [String] = [],
        alertTarget: String = "",
        presenceRoute: Bool = true,
        awayAfterMinutes: Int = SlackPresenceEvaluator.defaultAwayAfterMinutes,
        forwardAsk: Bool = true,
        allowHostCommands: Bool = false,
        homeChannelId: String = "",
        quietHours: String = ""
    ) {
        self.enabled = enabled
        self.ownerUserId = ownerUserId.trimmingCharacters(in: .whitespacesAndNewlines)
        self.allowDm = allowDm
        self.allowedUserIds = allowedUserIds
        self.allowedChannelIds = allowedChannelIds
        self.alertTarget = alertTarget.trimmingCharacters(in: .whitespacesAndNewlines)
        self.presenceRoute = presenceRoute
        self.awayAfterMinutes = max(1, awayAfterMinutes)
        self.forwardAsk = forwardAsk
        self.allowHostCommands = allowHostCommands
        self.homeChannelId = homeChannelId.trimmingCharacters(in: .whitespacesAndNewlines)
        self.quietHours = quietHours.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    public static func parseBool(_ raw: String?, default fallback: Bool) -> Bool {
        guard let v = raw?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased(), !v.isEmpty else {
            return fallback
        }
        switch v {
        case "true", "1", "yes", "on": return true
        case "false", "0", "no", "off": return false
        default: return fallback
        }
    }

    public static func parseIdList(_ raw: String?) -> [String] {
        guard let trimmed = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else {
            return []
        }
        // Accept JSON arrays (e.g. `["U0123456789"]`) as well as comma/whitespace-separated strings.
        if trimmed.hasPrefix("["), let data = trimmed.data(using: .utf8),
           let decoded = try? JSONDecoder().decode([String].self, from: data) {
            return deduplicated(decoded)
        }
        let tokens = trimmed
            .split(whereSeparator: { $0 == "," || $0 == ";" || $0.isWhitespace })
            .map(String.init)
        return deduplicated(tokens)
    }

    public static func formatIdList(_ ids: [String]) -> String {
        deduplicated(ids).joined(separator: ",")
    }

    private static func deduplicated(_ items: [String]) -> [String] {
        var seen = Set<String>()
        var result: [String] = []
        for item in items {
            let clean = item.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !clean.isEmpty, seen.insert(clean).inserted else { continue }
            result.append(clean)
        }
        return result
    }
}

/// Fail-closed validation and policy rules for Slack settings.
public enum SlackPolicyGuard: Sendable {
    /// Valid Slack User ID: starts with `U` or `W`, 8–16 uppercase ASCII alphanumeric characters total.
    public static func isValidUserId(_ raw: String) -> Bool {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.count >= 8 && trimmed.count <= 16 else { return false }
        guard let first = trimmed.first, first == "U" || first == "W" else { return false }
        return trimmed.dropFirst().allSatisfy(isUpperAlnum)
    }

    /// Valid Slack Channel / Conversation ID: starts with `C`, `D`, or `G`, 8–16 uppercase ASCII alphanumeric characters total.
    public static func isValidChannelId(_ raw: String) -> Bool {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.count >= 8 && trimmed.count <= 16 else { return false }
        guard let first = trimmed.first, first == "C" || first == "D" || first == "G" else { return false }
        return trimmed.dropFirst().allSatisfy(isUpperAlnum)
    }

    /// Valid Slack home channel / private group ID (`C...` or `G...`, 8–16 uppercase ASCII alnum).
    /// Matches Rust `config::is_valid_slack_home_channel_id` (DMs are rejected because blank already falls back to DM).
    public static func isValidHomeChannelId(_ raw: String) -> Bool {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let first = trimmed.first, first == "C" || first == "G" else { return false }
        return isValidChannelId(trimmed)
    }

    /// Validates an optional `slack.home_channel_id` input (blank clears the setting).
    public static func validateHomeChannelId(_ raw: String, lang: Lang = L.lang) -> (value: String, error: String?) {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty || isValidHomeChannelId(trimmed) {
            return (trimmed, nil)
        }
        return (
            trimmed,
            lang == .zh
                ? "频道 ID 需以 C 或 G 开头（8–16 位大写字母或数字），留空则发到私信。"
                : "Use a channel ID starting with C or G (8–16 uppercase letters or digits), or leave it blank."
        )
    }

    /// Parses a 24-hour `HH:MM-HH:MM` quiet hours range into `(startMinutes, endMinutes)`.
    /// Matches Rust `config::parse_quiet_hours_hhmm` (`00..=23`, `00..=59`, `start != end`).
    public static func parseQuietHours(_ raw: String) -> (startMinutes: Int, endMinutes: Int)? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        let bytes = Array(trimmed.utf8)
        guard bytes.count == 11, bytes[5] == 0x2D else { return nil } // '-'
        guard let start = parseHHMM(bytes[0..<5]), let end = parseHHMM(bytes[6..<11]) else {
            return nil
        }
        guard start != end else { return nil }
        return (start, end)
    }

    /// Valid `slack.quiet_hours` value: `HH:MM-HH:MM` (24-hour, `start != end`).
    public static func isValidQuietHours(_ raw: String) -> Bool {
        parseQuietHours(raw) != nil
    }

    /// Validates an optional `slack.quiet_hours` input (blank turns quiet hours off).
    public static func validateQuietHours(_ raw: String, lang: Lang = L.lang) -> (value: String, error: String?) {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty || isValidQuietHours(trimmed) {
            return (trimmed, nil)
        }
        return (
            trimmed,
            lang == .zh
                ? "按 24 小时制填写 HH:MM-HH:MM（如 23:00-08:00），起止时间不能相同，留空则关闭。"
                : "Use 24-hour HH:MM-HH:MM (like 23:00-08:00) with different start and end times, or leave it blank."
        )
    }

    /// Basic sanity check for a Slack Bot OAuth token (`xoxb-...`, no whitespace).
    public static func isValidBotToken(_ raw: String) -> Bool {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.hasPrefix("xoxb-") && trimmed.count >= 15 && !trimmed.contains(where: \.isWhitespace)
    }

    /// Basic sanity check for a Slack App-Level Socket Mode token (`xapp-...`, no whitespace).
    public static func isValidAppToken(_ raw: String) -> Bool {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.hasPrefix("xapp-") && trimmed.count >= 15 && !trimmed.contains(where: \.isWhitespace)
    }

    /// Splits and validates a comma-separated user ID list.
    public static func validateUserIdList(_ raw: String) -> (valid: [String], invalid: [String]) {
        let ids = SlackConfigSnapshot.parseIdList(raw)
        var valid: [String] = []
        var invalid: [String] = []
        for id in ids {
            if isValidUserId(id) { valid.append(id) } else { invalid.append(id) }
        }
        return (valid, invalid)
    }

    /// Splits and validates a comma-separated channel ID list.
    public static func validateChannelIdList(_ raw: String) -> (valid: [String], invalid: [String]) {
        let ids = SlackConfigSnapshot.parseIdList(raw)
        var valid: [String] = []
        var invalid: [String] = []
        for id in ids {
            if isValidChannelId(id) { valid.append(id) } else { invalid.append(id) }
        }
        return (valid, invalid)
    }

    /// Fail-closed gate for `slack.allow_host_commands`:
    /// Refuses enabling unless a valid `ownerUserId` is bound AND Moss is currently in `.host` mode.
    public static func canEnableHostCommands(
        ownerUserId: String?,
        mossMode: MossMode,
        lang: Lang = L.lang
    ) -> (allowed: Bool, reason: String?) {
        let hasValidOwner = ownerUserId.map(isValidUserId) ?? false
        let isHost = mossMode == .host
        if hasValidOwner && isHost {
            return (true, nil)
        }
        if !hasValidOwner && !isHost {
            return (
                false,
                lang == .zh
                    ? "需先在上方设置 Owner，并在设置 › Moss 开启主人模式。"
                    : "Set Owner above and turn on Host mode in Settings › Moss first."
            )
        }
        if !hasValidOwner {
            return (
                false,
                lang == .zh
                    ? "需先在上方设置 Owner。"
                    : "Set Owner above first."
            )
        }
        return (
            false,
            lang == .zh
                ? "需先在设置 › Moss 开启主人模式。"
                : "Turn on Host mode in Settings › Moss first."
        )
    }

    private static func isUpperAlnum(_ ch: Character) -> Bool {
        guard let ascii = ch.asciiValue else { return false }
        return (ascii >= 0x30 && ascii <= 0x39) || (ascii >= 0x41 && ascii <= 0x5A)
    }

    private static func parseHHMM(_ bytes: ArraySlice<UInt8>) -> Int? {
        guard bytes.count == 5 else { return nil }
        let i0 = bytes.startIndex
        let b0 = bytes[i0]
        let b1 = bytes[i0 + 1]
        let b2 = bytes[i0 + 2]
        let b3 = bytes[i0 + 3]
        let b4 = bytes[i0 + 4]
        guard b2 == 0x3A else { return nil } // ':'
        guard isAsciiDigit(b0), isAsciiDigit(b1), isAsciiDigit(b3), isAsciiDigit(b4) else {
            return nil
        }
        let hour = Int(b0 - 0x30) * 10 + Int(b1 - 0x30)
        let minute = Int(b3 - 0x30) * 10 + Int(b4 - 0x30)
        guard hour <= 23, minute <= 59 else { return nil }
        return hour * 60 + minute
    }

    private static func isAsciiDigit(_ byte: UInt8) -> Bool {
        byte >= 0x30 && byte <= 0x39
    }
}

/// Built-in fallback Slack App Manifest (used only if an older CLI lacks `cc-moss slack manifest`).
/// Uses Slack's modern `agent_view` experience, keeps `bot_user.display_name` strictly ASCII,
/// keeps `is_mcp_enabled: false`, and disables read-only Messages tab.
public enum SlackManifestFallback {
    public static let yaml = """
    display_information:
      name: cc-moss
      description: Local Moss assistant bridge for cc-moss via Socket Mode.
    features:
      app_home:
        home_tab_enabled: true
        messages_tab_enabled: true
        messages_tab_read_only_enabled: false
        agent_tasks_enabled: false
      agent_view:
        agent_description: Local Moss assistant for cc-moss.
        suggested_prompts: []
      bot_user:
        display_name: Moss
        always_online: true
    oauth_config:
      pkce_enabled: false
      scopes:
        bot:
          - app_mentions:read
          - assistant:write
          - canvases:write
          - channels:history
          - channels:read
          - chat:write
          - files:read
          - files:write
          - groups:history
          - groups:read
          - im:history
          - im:read
          - im:write
          - mpim:history
          - mpim:read
          - reactions:write
          - users:read
    settings:
      app_level_token_rotation_enabled: false
      event_subscriptions:
        bot_events:
          - agent_session_stopped
          - app_home_opened
          - app_mention
          - assistant_thread_context_changed
          - assistant_thread_started
          - message.channels
          - message.groups
          - message.im
          - message.mpim
          - reaction_added
      interactivity:
        is_enabled: true
      is_mcp_enabled: false
      org_deploy_enabled: false
      socket_mode_enabled: true
      token_rotation_enabled: false
    """
}

extension MossClient {
    /// `cc-moss slack status --json`.
    public func slackStatus() async throws -> SlackStatus {
        let out = try await plain(["slack", "status", "--json"])
        return try SlackStatus.decode(Data(out.utf8))
    }

    /// `cc-moss slack manifest`.
    public func slackManifest() async throws -> String {
        try await plain(["slack", "manifest"])
    }

    private struct SlackConnectPayload: Encodable {
        var bot_token: String
        var app_token: String
        var owner_user_id: String?
    }

    /// `cc-moss slack connect --stdin-json`.
    /// Security invariant: tokens are ALWAYS piped via stdin JSON and NEVER passed in CLI argv.
    public func connectSlack(botToken: String, appToken: String, ownerUserId: String? = nil) async throws {
        let cleanBot = botToken.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanApp = appToken.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanOwner = ownerUserId?.trimmingCharacters(in: .whitespacesAndNewlines)
        let payload = SlackConnectPayload(
            bot_token: cleanBot,
            app_token: cleanApp,
            owner_user_id: (cleanOwner?.isEmpty == false) ? cleanOwner : nil
        )
        let encoded: Data
        do {
            encoded = try JSONEncoder().encode(payload)
        } catch {
            throw Failure.unreadable("\(error)")
        }
        _ = try await plain(["slack", "connect", "--stdin-json"], stdin: encoded, timeout: 20)
    }

    /// `cc-moss slack disconnect`.
    public func disconnectSlack() async throws {
        _ = try await plain(["slack", "disconnect"], timeout: 15)
    }

    private struct SlackTestWire: Decodable {
        var ok: Bool?
        var workspace_name: String?
        var bot_name: String?
        var message: String?
        var error: String?
    }

    /// `cc-moss slack test --json`.
    public func testSlack() async throws -> String {
        let out = try await plain(["slack", "test", "--json"], timeout: 15)
        guard let wire = try? JSONDecoder().decode(SlackTestWire.self, from: Data(out.utf8)) else {
            return out
        }
        if wire.ok == false {
            throw Failure.command(wire.error ?? wire.message ?? L.t("Slack connection test didn't pass.", "Slack 连接测试没通过。"))
        }
        if let message = wire.message?.trimmingCharacters(in: .whitespacesAndNewlines), !message.isEmpty {
            return message
        }
        if let ws = wire.workspace_name, !ws.isEmpty {
            let bot = wire.bot_name.map { " (@\($0))" } ?? ""
            return L.t("Connected to \(ws)\(bot)", "已连接到 \(ws)\(bot)")
        }
        return L.t("Connection verified", "连接测试通过")
    }

    /// Reads all `[slack]` config keys, falling back cleanly to fail-closed defaults on older CLIs.
    public func slackConfig() async -> SlackConfigSnapshot {
        async let enabled = try? config(SlackConfigSnapshot.enabledKey)
        async let ownerUserId = try? config(SlackConfigSnapshot.ownerUserIdKey)
        async let allowDm = try? config(SlackConfigSnapshot.allowDmKey)
        async let allowedUserIds = try? config(SlackConfigSnapshot.allowedUserIdsKey)
        async let allowedChannelIds = try? config(SlackConfigSnapshot.allowedChannelIdsKey)
        async let alertTarget = try? config(SlackConfigSnapshot.alertTargetKey)
        async let presenceRoute = try? config(SlackConfigSnapshot.presenceRouteKey)
        async let awayAfterMinutes = try? config(SlackConfigSnapshot.awayAfterMinutesKey)
        async let forwardAsk = try? config(SlackConfigSnapshot.forwardAskKey)
        async let allowHostCommands = try? config(SlackConfigSnapshot.allowHostCommandsKey)
        async let homeChannelId = try? config(SlackConfigSnapshot.homeChannelIdKey)
        async let quietHours = try? config(SlackConfigSnapshot.quietHoursKey)

        let awayRaw = await awayAfterMinutes
        let away = awayRaw.flatMap { Int($0.trimmingCharacters(in: .whitespacesAndNewlines)) }
            ?? SlackPresenceEvaluator.defaultAwayAfterMinutes

        return SlackConfigSnapshot(
            enabled: SlackConfigSnapshot.parseBool(await enabled, default: false),
            ownerUserId: (await ownerUserId) ?? "",
            allowDm: SlackConfigSnapshot.parseBool(await allowDm, default: true),
            allowedUserIds: SlackConfigSnapshot.parseIdList(await allowedUserIds),
            allowedChannelIds: SlackConfigSnapshot.parseIdList(await allowedChannelIds),
            alertTarget: (await alertTarget) ?? "",
            presenceRoute: SlackConfigSnapshot.parseBool(await presenceRoute, default: true),
            awayAfterMinutes: max(1, away),
            forwardAsk: SlackConfigSnapshot.parseBool(await forwardAsk, default: true),
            allowHostCommands: SlackConfigSnapshot.parseBool(await allowHostCommands, default: false),
            homeChannelId: (await homeChannelId) ?? "",
            quietHours: (await quietHours) ?? ""
        )
    }

    /// Writes a single `slack.*` config key via `cc-moss config set <key> <value> --json`.
    public func setSlackSetting(key: String, value: String) async throws {
        try await setConfig(key, value)
    }
}
