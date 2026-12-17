//! Owner conversational approval intent classifier for Slack emoji reactions
//! and natural human language replies, plus a human-facing leak scrubber that
//! keeps internal persona filenames, snapshot paths, and ULIDs out of chat.

/// Classified Owner approval intent from a Slack reaction or short text reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalIntent {
    Approve,
    Deny,
}

/// Maximum Unicode scalar value count for a bare text approval/denial reply.
/// Longer multi-sentence messages or instructions are never misclassified as a
/// bare approve/deny.
const MAX_TEXT_APPROVAL_CHARS: usize = 24;

const APPROVE_REACTIONS: &[&str] = &[
    "+1",
    "thumbsup",
    "white_check_mark",
    "heavy_check_mark",
    "check",
    "checkmark",
    "ok_hand",
    "ok",
    "rocket",
    "clap",
    "raised_hands",
    "100",
    "tada",
    "saluting_face",
    "muscle",
    "ballot_box_with_check",
    "green_check",
];

const DENY_REACTIONS: &[&str] = &[
    "-1",
    "thumbsdown",
    "x",
    "cross_mark",
    "heavy_multiplication_x",
    "no_entry",
    "no_entry_sign",
    "octagonal_sign",
    "stop_sign",
    "hand",
    "raised_hand",
    "no_good",
    "man-gesturing-no",
    "woman-gesturing-no",
    "person_gesturing_no",
    "prohibited",
];

const APPROVE_ZH: &[&str] = &[
    "好",
    "好的",
    "好啊",
    "好呀",
    "好哒",
    "行",
    "行啊",
    "可以",
    "同意",
    "批准",
    "准",
    "准了",
    "通过",
    "确认",
    "执行",
    "干吧",
    "冲",
    "就这么办",
    "就这么执行",
    "没问题",
    "可",
    "嗯",
    "嗯嗯",
    "对",
    "对的",
    "收到",
    "中",
];

const APPROVE_EN: &[&str] = &[
    "ok",
    "okay",
    "k",
    "yes",
    "yep",
    "yup",
    "ya",
    "sure",
    "approve",
    "approved",
    "confirm",
    "confirmed",
    "go",
    "go ahead",
    "lgtm",
    "do it",
    "proceed",
    "fine",
    "sounds good",
    "sgtm",
];

/// Base emoji forms after stripping Fitzpatrick skin-tone modifiers and VS16.
const APPROVE_EMOJI: &[&str] = &["👍", "✅", "👌", "🚀", "💯", "✔"];

const DENY_ZH: &[&str] = &[
    "算了",
    "取消",
    "不要",
    "不用",
    "不用了",
    "拒绝",
    "驳回",
    "先别",
    "别",
    "别做",
    "不行",
    "不同意",
    "不批准",
    "不通过",
    "不确认",
    "先不用",
    "暂停",
    "停止",
    "撤回",
    "作废",
    "否",
    "不",
];

const DENY_EN: &[&str] = &[
    "no",
    "nope",
    "nah",
    "cancel",
    "deny",
    "denied",
    "reject",
    "rejected",
    "stop",
    "skip",
    "abort",
    "nevermind",
    "never mind",
    "don't",
    "dont",
];

/// Base emoji forms after stripping Fitzpatrick skin-tone modifiers and VS16.
const DENY_EMOJI: &[&str] = &["👎", "❌", "🛑", "🚫", "✋"];

const ZH_NEGATION_PREFIXES: &[&str] = &["先不要", "先别", "不要", "别", "不"];
const EN_NEGATION_PREFIXES: &[&str] = &["do not ", "don't ", "dont ", "not ", "no "];

/// Classify a Slack emoji reaction shortcode (e.g. `"+1"`, `":+1::skin-tone-2:"`,
/// `"white_check_mark"`, `"thumbsdown"`) into an [`ApprovalIntent`].
///
/// Unrecognized or casual reactions (such as `"eyes"`, `"thinking_face"`,
/// `"laughing"`, `"heart"`) always return `None`.
pub fn classify_reaction_intent(reaction: &str) -> Option<ApprovalIntent> {
    let trimmed = reaction.trim().trim_matches(':');
    if trimmed.is_empty() {
        return None;
    }
    let base = trimmed
        .split("::")
        .next()
        .unwrap_or("")
        .trim_matches(':')
        .to_ascii_lowercase();
    if base.is_empty() {
        return None;
    }
    if APPROVE_REACTIONS.contains(&base.as_str()) {
        return Some(ApprovalIntent::Approve);
    }
    if DENY_REACTIONS.contains(&base.as_str()) {
        return Some(ApprovalIntent::Deny);
    }
    None
}

fn is_edge_punctuation(c: char) -> bool {
    matches!(
        c,
        '。' | '！' | '!' | '.' | ',' | '，' | '~' | '～' | '？' | '?' | '、'
    )
}

fn strip_emoji_modifiers(s: &str) -> String {
    s.chars()
        .filter(|&c| {
            // Fitzpatrick skin-tone modifiers (U+1F3FB..=U+1F3FF) and VS16 (U+FE0F).
            !matches!(c, '\u{1F3FB}'..='\u{1F3FF}' | '\u{FE0F}')
        })
        .collect()
}

fn normalize_text_reply(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().count() > MAX_TEXT_APPROVAL_CHARS {
        return None;
    }
    let stripped = trimmed.trim_matches(|c: char| c.is_whitespace() || is_edge_punctuation(c));
    if stripped.is_empty() {
        return None;
    }
    // Collapse internal whitespace and normalize curly apostrophes for English phrases.
    let collapsed = stripped
        .replace('’', "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.is_empty() || collapsed.chars().count() > MAX_TEXT_APPROVAL_CHARS {
        return None;
    }
    Some(collapsed)
}

/// Classify a short human text reply in Slack into an [`ApprovalIntent`].
///
/// - Rejects empty strings and messages longer than 24 Unicode characters.
/// - Matches only exact normalized approve/deny phrases and pure emoji replies.
/// - Negative qualifiers combined with positive words (e.g. `"先别同意"`,
///   `"不同意"`, `"不要批准"`, `"don't approve"`) are classified as `Deny`
///   and can never be misclassified as `Approve`.
pub fn classify_text_approval_intent(text: &str) -> Option<ApprovalIntent> {
    let normalized = normalize_text_reply(text)?;

    // Pure emoji replies (strip skin-tone modifiers & variation selectors).
    let emoji_norm = strip_emoji_modifiers(&normalized);
    if DENY_EMOJI.contains(&emoji_norm.as_str()) {
        return Some(ApprovalIntent::Deny);
    }
    if APPROVE_EMOJI.contains(&emoji_norm.as_str()) {
        return Some(ApprovalIntent::Approve);
    }

    let lower = normalized.to_ascii_lowercase();

    // Check explicit Deny sets first so negations always take precedence.
    if DENY_ZH.contains(&normalized.as_str()) || DENY_EN.contains(&lower.as_str()) {
        return Some(ApprovalIntent::Deny);
    }

    // Negation qualifier + positive word (e.g. "先别同意", "不要批准", "don't approve") -> Deny.
    for prefix in ZH_NEGATION_PREFIXES {
        if let Some(rest) = normalized.strip_prefix(prefix) {
            let rest = rest.trim();
            if APPROVE_ZH.contains(&rest) {
                return Some(ApprovalIntent::Deny);
            }
        }
    }
    for prefix in EN_NEGATION_PREFIXES {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let rest = rest.trim();
            if APPROVE_EN.contains(&rest) {
                return Some(ApprovalIntent::Deny);
            }
        }
    }

    if APPROVE_ZH.contains(&normalized.as_str()) || APPROVE_EN.contains(&lower.as_str()) {
        return Some(ApprovalIntent::Approve);
    }

    None
}

const INTERNAL_PERSONA_FILES: &[&str] = &[
    "USER.md",
    "SOUL.md",
    "IDENTITY.md",
    "MEMORY.md",
    "SECURITY.md",
    "HEARTBEAT.md",
    "PERSONA_DIALS.md",
];

const INTERNAL_PATH_MARKERS: &[&str] = &[
    "/.snapshots/",
    "/.local/state/cc-moss/",
    "/skill-overrides/",
    "/upgrade-ideas/",
    "/evolve-proposals/",
];

const ID_PREFIXES: &[&str] = &[
    "编号：",
    "编号:",
    "编号 ",
    "提案：",
    "提案:",
    "提案 ",
    "请求 ID：",
    "请求 ID:",
    "请求 ID ",
    "请求ID：",
    "请求ID:",
    "请求ID ",
    "ID：",
    "ID:",
    "ID ",
];

fn is_ulid_like_token(raw: &str) -> bool {
    let token = raw.trim_matches(|c: char| {
        matches!(
            c,
            '`' | '(' | ')' | '（' | '）' | '[' | ']' | ',' | '，' | '.' | '。' | '·'
        )
    });
    // Full 26-char Crockford Base32 ULID starting with "01", or truncated 8..=26-char "01..." ID.
    (8..=26).contains(&token.len())
        && token.starts_with("01")
        && token
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

fn is_internal_path_token(raw: &str) -> bool {
    let token = raw.trim_matches(|c: char| {
        matches!(
            c,
            '`' | '(' | ')' | '（' | '）' | '[' | ']' | ',' | '，' | '.' | '。' | '"' | '\''
        )
    });
    if INTERNAL_PATH_MARKERS.iter().any(|m| token.contains(m)) {
        return true;
    }
    if (token.starts_with("/Users/") || token.starts_with("/home/")) && token.contains("cc-moss") {
        return true;
    }
    false
}

fn scrub_line(line: &str) -> String {
    let mut s = line.to_string();

    // 1. Strip internal path tokens (both backticked and bare).
    s = s
        .split(' ')
        .filter(|tok| !is_internal_path_token(tok))
        .collect::<Vec<_>>()
        .join(" ");

    // 2. Strip labeled ULID / internal ID tags (e.g. "编号 01M9...", "编号 `01M9...`", "ID: 01M9...").
    for prefix in ID_PREFIXES {
        while let Some(idx) = s.find(prefix) {
            let after_idx = idx + prefix.len();
            let rest = &s[after_idx..];
            let token_end = rest
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, '·' | '|' | '，' | '。' | '）' | ')')
                })
                .unwrap_or(rest.len());
            let candidate = &rest[..token_end];
            if is_ulid_like_token(candidate) {
                let mut next = String::with_capacity(s.len());
                next.push_str(&s[..idx]);
                next.push_str(&rest[token_end..]);
                s = next;
            } else {
                break;
            }
        }
    }

    // 3. Strip standalone 26-char ULIDs starting with "01".
    s = s
        .split(' ')
        .filter(|tok| {
            let clean = tok.trim_matches(|c: char| {
                matches!(
                    c,
                    '`' | '(' | ')' | '（' | '）' | '[' | ']' | ',' | '，' | '.' | '。'
                )
            });
            !(clean.len() == 26
                && clean.starts_with("01")
                && clean
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
        })
        .collect::<Vec<_>>()
        .join(" ");

    // 4. Strip leaked internal persona filenames (backticked, moss/-prefixed, or bare).
    for name in INTERNAL_PERSONA_FILES {
        let variants = [
            format!("`moss/{name}`"),
            format!("`{name}`"),
            format!("moss/{name}"),
            (*name).to_string(),
        ];
        for v in variants {
            if s.contains(&v) {
                s = s.replace(&v, "");
            }
        }
    }

    // 5. Tidy leftover punctuation/separators and extra spaces.
    let mut cleaned = s.split_whitespace().collect::<Vec<_>>().join(" ");
    while cleaned.contains("· ·") {
        cleaned = cleaned.replace("· ·", "·");
    }
    cleaned = cleaned.replace("()", "").replace("（）", "");
    cleaned
        .trim_matches(|c: char| c.is_whitespace() || c == '·')
        .to_string()
}

/// Scrub accidental internal implementation leaks (absolute snapshot/state paths,
/// internal persona filenames like `USER.md`/`SOUL.md`, and internal ULID tags)
/// from human-facing Slack messages.
pub fn scrub_internal_leaks_for_human(text: &str) -> String {
    let lines: Vec<String> = text
        .lines()
        .map(scrub_line)
        .filter(|l| !l.is_empty())
        .collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reaction_intent_classifies_approve_deny_and_ignores_casual() {
        for r in [
            "+1",
            ":+1:",
            "+1::skin-tone-2",
            ":+1::skin-tone-5:",
            "thumbsup",
            "THUMBSUP::skin-tone-3",
            "white_check_mark",
            "heavy_check_mark",
            "check",
            "checkmark",
            "ok_hand",
            "ok",
            "rocket",
            "clap",
            "raised_hands",
            "100",
            "tada",
            "saluting_face",
            "muscle",
            "ballot_box_with_check",
            "green_check",
        ] {
            assert_eq!(
                classify_reaction_intent(r),
                Some(ApprovalIntent::Approve),
                "expected Approve for reaction `{r}`"
            );
        }

        for r in [
            "-1",
            ":-1::skin-tone-4:",
            "thumbsdown",
            "x",
            "cross_mark",
            "heavy_multiplication_x",
            "no_entry",
            "no_entry_sign",
            "octagonal_sign",
            "stop_sign",
            "hand",
            "raised_hand::skin-tone-2",
            "no_good",
            "man-gesturing-no",
            "woman-gesturing-no",
            "person_gesturing_no",
            "prohibited",
        ] {
            assert_eq!(
                classify_reaction_intent(r),
                Some(ApprovalIntent::Deny),
                "expected Deny for reaction `{r}`"
            );
        }

        for casual in [
            "eyes",
            "thinking_face",
            "laughing",
            "heart",
            "fire",
            "wave",
            "",
            ":::",
            "   ",
        ] {
            assert_eq!(
                classify_reaction_intent(casual),
                None,
                "expected None for casual reaction `{casual}`"
            );
        }
    }

    #[test]
    fn text_intent_classifies_zh_en_and_emoji_approvals_and_denials() {
        for msg in [
            "好",
            "好的！",
            "好啊~",
            "可以。",
            "同意",
            "批准",
            "准了",
            "就这么执行",
            "没问题！",
            "嗯嗯",
            "收到",
            "OK",
            "ok!",
            "Yes.",
            "LGTM",
            "Go ahead!",
            "sounds good~",
            "SGTM",
            "👍",
            "👍🏻",
            "✅",
            "👌🏽",
            "🚀",
            "💯",
            "✔️",
            "✔",
        ] {
            assert_eq!(
                classify_text_approval_intent(msg),
                Some(ApprovalIntent::Approve),
                "expected Approve for `{msg}`"
            );
        }

        for msg in [
            "算了",
            "取消。",
            "不要！",
            "不用了",
            "拒绝",
            "先别",
            "不行",
            "不同意",
            "不批准",
            "不通过",
            "撤回",
            "no",
            "Nope.",
            "cancel",
            "REJECTED",
            "never mind",
            "don't",
            "don’t",
            "dont",
            "👎",
            "👎🏾",
            "❌",
            "🛑",
            "🚫",
            "✋🏻",
        ] {
            assert_eq!(
                classify_text_approval_intent(msg),
                Some(ApprovalIntent::Deny),
                "expected Deny for `{msg}`"
            );
        }
    }

    #[test]
    fn text_intent_never_misclassifies_negations_or_long_messages_as_approve() {
        for neg in [
            "先别同意",
            "不同意",
            "不要批准",
            "别执行",
            "don't approve",
            "do not proceed",
        ] {
            let got = classify_text_approval_intent(neg);
            assert_ne!(
                got,
                Some(ApprovalIntent::Approve),
                "negated message `{neg}` must NEVER classify as Approve"
            );
            assert_eq!(got, Some(ApprovalIntent::Deny));
        }

        // Long messages (> 24 chars) and multi-clause instructions must return None.
        let long_zh = "好的，顺便帮我把测试也跑一遍，然后把结果发到群里大家一起看看";
        assert_eq!(classify_text_approval_intent(long_zh), None);

        let long_en = "ok please also update the changelog and run all integration tests";
        assert_eq!(classify_text_approval_intent(long_en), None);

        // Questions / ambiguous replies must return None.
        for other in [
            "",
            "   ",
            "。。。",
            "可以吗？",
            "具体怎么改",
            "what does this do?",
            "等会儿再说",
        ] {
            assert_eq!(
                classify_text_approval_intent(other),
                None,
                "ambiguous message `{other}` must return None"
            );
        }
    }

    #[test]
    fn scrub_internal_leaks_strips_paths_persona_files_and_ulids() {
        let dirty = "已更新 `USER.md`、`PERSONA_DIALS.md` 与 SOUL.md（moss/PERSONA_DIALS.md）\n备份在 `/Users/demo/.local/state/cc-moss/moss/.snapshots/USER-2026-12-16.md` · 编号 `01JEVOLVE0123456789ABCDEFG`\n请确认 ID: 01JABCDEF1234567890ABCDEFG 后继续";
        let clean = scrub_internal_leaks_for_human(dirty);
        for forbidden in [
            "USER.md",
            "SOUL.md",
            "PERSONA_DIALS.md",
            ".snapshots/",
            "/Users/demo/.local/state/cc-moss",
            "01JEVOLVE0123456789ABCDEFG",
            "01JABCDEF1234567890ABCDEFG",
        ] {
            assert!(
                !clean.contains(forbidden),
                "scrubbed output still leaked `{forbidden}`: {clean:?}"
            );
        }
        assert!(clean.contains("请确认"), "{clean:?}");
        assert!(clean.contains("后继续"), "{clean:?}");
    }
}
