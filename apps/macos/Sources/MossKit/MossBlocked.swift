import Foundation

/// What Moss's Claude Code is stuck on before it can be talked to (F59), as
/// `moss status --json` says (`blocked`). cc-moss never answers it: the user
/// does, in Moss's own window.
public struct MossBlocked: Equatable, Sendable {
    public enum Kind: String, Equatable, Sendable {
        case bypassWarning = "bypass_warning"
        case login
        case trustFolder = "trust_folder"
        case onboarding
        case unknownDialog = "unknown_dialog"
    }

    public var kind: Kind
    public var since: Date?

    public init(kind: Kind, since: Date?) {
        self.kind = kind
        self.since = since
    }
}

/// The note at the top of the Moss page while Moss is stuck.
public struct MossBlockedNotice: Equatable, Sendable {
    public var title: String
    public var detail: String
    public var button: String

    /// What the button runs in the user's terminal: Moss's own tmux session
    /// (`cc-moss moss attach`), never a session that happens to be called moss.
    public static func command(cli: String) -> String {
        LaunchPlan.cliCommand(cli: cli, ["moss", "attach"])
    }
}

extension MossStatus {
    /// The note for the top of the page, while Moss is stuck.
    public func blockedNotice(lang: Lang = L.lang) -> MossBlockedNotice? {
        guard activity == .blocked else { return nil }
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }
        let name = backend.displayName
        let after = t(" Your messages go in after that.", "你的消息随后就会送进去。")
        let (title, detail, button): (String, String, String) = switch blocked?.kind ?? .unknownDialog {
        case .bypassWarning:
            (t("Moss stopped on \(name)'s warning about skipping permissions",
               "Moss 停在了 \(name) 跳过权限确认的警告上"),
             t("Open its window and pick Yes, I accept.", "打开它的窗口，选 Yes, I accept。") + after,
             t("Open Moss's window", "打开 Moss 的窗口"))
        case .login:
            (t("Sign in to \(name) first", "需要先登录 \(name)"),
             t("Open it in Terminal and sign in there.", "在终端里打开它并完成登录。") + after,
             t("Open in Terminal", "在终端打开"))
        case .trustFolder:
            (t("\(name) asks whether to trust Moss's folder", "\(name) 在问要不要信任 Moss 的文件夹"),
             t("Open its window and pick Yes, I trust this folder.", "打开它的窗口，选 Yes, I trust this folder。") + after,
             t("Open Moss's window", "打开 Moss 的窗口"))
        case .onboarding:
            (t("Finish \(name)'s first-time welcome setup", "需要先完成 \(name) 的首次欢迎配置"),
             t("Moss is waiting on \(name)'s initial setup wizard in its terminal. Open Terminal to complete it once.",
               "Moss 当前停在 \(name) 的首次欢迎/引导界面，无法自动跳过。点击打开终端完成一次配置即可。") + after,
             t("Open in Terminal", "打开终端完成配置"))
        case .unknownDialog:
            (t("Moss stopped on a question in its window", "Moss 停在它窗口里的一个问题上"),
             t("Open its window to see what it's asking.", "打开它的窗口，看看它在问什么。") + after,
             t("Open Moss's window", "打开 Moss 的窗口"))
        }
        return MossBlockedNotice(title: title, detail: detail, button: button)
    }

    /// Under a message of yours still in Moss's inbox.
    public func queuedLabel(lang: Lang = L.lang) -> String {
        let t = { (en: String, zh: String) in lang == .zh ? zh : en }
        return switch activity {
        case .blocked: t("Waiting for Moss to get past a question", "等 Moss 处理一个确认框")
        // Queued with Moss free means it's being handed over right now.
        case .idle: t("Sending…", "发送中…")
        default: t("In line", "排队中")
        }
    }
}
