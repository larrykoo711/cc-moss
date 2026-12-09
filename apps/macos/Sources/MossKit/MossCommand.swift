import Foundation

/// How Claude Code is signed in, as `moss status --json` says (`account`).
public enum MossAccount: String, CaseIterable, Equatable, Sendable {
    /// A Claude subscription (Pro, Max).
    case subscription
    /// An Anthropic API key.
    case api
    /// A cloud provider (Bedrock, Vertex) or another third party.
    case cloud
    /// An older cc-moss, or it couldn't tell.
    case unknown
}

/// A Claude Code command Moss runs for you from the panel (T2.3 AMEND-2).
/// One list for the whole app: the suggestions under the text field and
/// what counts as a command. cc-moss itself decides what it will run.
public struct MossCommand: Identifiable, Equatable, Sendable {
    /// `/usage`, with the slash.
    public var name: String
    var details: (en: String, zh: String)
    /// The accounts it means something for; nil: every account.
    public var accounts: Set<MossAccount>?

    public var id: String { name }

    public static func == (a: MossCommand, b: MossCommand) -> Bool { a.name == b.name }

    /// One line on what it shows.
    public func detail(_ lang: Lang = L.lang) -> String { lang == .zh ? details.zh : details.en }

    public static let all: [MossCommand] = [
        MossCommand(name: "/usage", details: ("Usage", "用量"), accounts: [.subscription]),
        MossCommand(name: "/status", details: ("Account and version", "账号和版本")),
        MossCommand(name: "/context", details: ("Context used", "上下文用了多少")),
        MossCommand(name: "/cost", details: ("Cost so far", "这次花了多少"), accounts: [.api, .cloud]),
        MossCommand(name: "/stats", details: ("Stats", "使用统计")),
    ]

    /// Whether `name` (`/usage`, any case) is one Moss runs from the panel.
    public static func isAllowed(_ name: String) -> Bool {
        let n = name.trimmingCharacters(in: .whitespaces).lowercased()
        return all.contains { $0.name == n }
    }

    /// Whether it means something for `account` on `backend`.
    /// For Antigravity (`agy`), `/usage` is always available (Models & Quota)
    /// and Claude API-only `/cost` is hidden; unknown Claude accounts show all.
    public func fits(_ account: MossAccount, backend: AgentKind = .claude) -> Bool {
        if backend == .agy {
            if name == "/usage" { return true }
            if name == "/cost" { return false }
        }
        guard account != .unknown, let accounts else { return true }
        return accounts.contains(account)
    }

    /// What to offer while you type: a slash and no space yet, matched by
    /// prefix in the list's order, only what fits the account and backend. Anything else
    /// offers nothing. (Typing one that doesn't fit still sends it: the assistant
    /// answers for itself.)
    public static func suggestions(for text: String, account: MossAccount = .unknown,
                                   backend: AgentKind = .claude) -> [MossCommand] {
        guard text.hasPrefix("/"), !text.contains(where: \.isWhitespace) else { return [] }
        let typed = text.lowercased()
        return all.filter { $0.name.hasPrefix(typed) && $0.fits(account, backend: backend) }
    }

    /// Text shown as a command (monospaced): it starts with a slash.
    public static func looksLikeCommand(_ text: String) -> Bool {
        text.trimmingCharacters(in: .whitespacesAndNewlines).hasPrefix("/")
    }
}
