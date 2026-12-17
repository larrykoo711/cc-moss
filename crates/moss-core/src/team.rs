//! `moss-team`: Host-mode organization chart, session hierarchy, peer collaboration
//! links, and compact system-prompt charter rendering for `moss-kube`.
//!
//! Persisted inside `registry.db` (`team_members` & `team_links` tables) alongside
//! `slots` so session lifecycle and org topology never drift apart.

use serde::{Deserialize, Serialize};

/// Canonical parent sentinel denoting direct reporting to `moss-kube` (Host Moss).
pub const MOSS_ROOT_ID: &str = "moss";

/// Canonical 6-role internal organization callsigns
/// (`owner → chief → leader → worker / reviewer / watcher`).
/// Strictly internal for agent-to-agent coordination — never spoken aloud to humans.
pub const ORG_ROLE_OWNER: &str = "owner";
pub const ORG_ROLE_CHIEF: &str = "chief";
pub const ORG_ROLE_LEADER: &str = "leader";
pub const ORG_ROLE_WORKER: &str = "worker";
pub const ORG_ROLE_REVIEWER: &str = "reviewer";
pub const ORG_ROLE_WATCHER: &str = "watcher";

/// Returns `true` when `role` is a strict read-only audit/review role (`reviewer`).
pub fn is_reviewer_role(role: Option<&str>) -> bool {
    role.map(str::trim)
        .is_some_and(|r| r.eq_ignore_ascii_case(ORG_ROLE_REVIEWER))
}

/// Returns `true` when `role` is any non-mutating monitoring/review role
/// (`reviewer`, `watcher`, or legacy alias `watchdog`).
pub fn is_read_only_org_role(role: Option<&str>) -> bool {
    role.map(str::trim).is_some_and(|r| {
        r.eq_ignore_ascii_case(ORG_ROLE_REVIEWER)
            || r.eq_ignore_ascii_case(ORG_ROLE_WATCHER)
            || r.eq_ignore_ascii_case("watchdog")
    })
}

/// Internal role callsign for Moss based on its operating mode:
/// `"chief"` in Host mode, `"steward"` in Steward mode.
pub fn moss_role_callsign(mode: crate::config::MossMode) -> &'static str {
    match mode {
        crate::config::MossMode::Host => ORG_ROLE_CHIEF,
        crate::config::MossMode::Steward => "steward",
    }
}

/// One-time launch reservation token exported by `cc-moss new` into newly spawned
/// panes so the first `SessionStart` hook atomically consumes the DB-backed org
/// placement intent (preventing env-var spoofing and inherited child enrollment).
pub const ENV_TEAM_LAUNCH_TOKEN: &str = "CC_MOSS_TEAM_LAUNCH_ID";

/// Legacy environment variable names (ignored for org enrollment; kept only for
/// cleanup/reference).
pub const ENV_TEAM_PARENT: &str = "CC_MOSS_TEAM_PARENT";
pub const ENV_TEAM_ROLE: &str = "CC_MOSS_TEAM_ROLE";
pub const ENV_TEAM_GROUP: &str = "CC_MOSS_TEAM_GROUP";
pub const ENV_TEAM_ENROLLED: &str = "CC_MOSS_TEAM_ENROLLED";
pub const ENV_TEAM_PEERS: &str = "CC_MOSS_TEAM_PEERS";

/// One-time org placement intent persisted in `registry.db` (`team_launch_intents`)
/// by `cc-moss new` and atomically consumed once by the spawned session's hook.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamLaunchIntent {
    pub token: String,
    /// Pre-assigned slot id for agents that adopt `SlotHint` (e.g. Claude), or
    /// `None` for agents that mint their own conversation ID (e.g. AGY).
    pub expected_slot_id: Option<String>,
    pub parent_slot_id: String,
    pub org_role: Option<String>,
    pub team_group: Option<String>,
    pub peers: Vec<String>,
    pub created_at_ms: i64,
}

/// Maximum length for a sanitized `org_role` or `team_group` label.
pub const MAX_LABEL_CHARS: usize = 64;
/// Maximum length for a sanitized peer link note.
pub const MAX_NOTE_CHARS: usize = 160;

/// Link kind between two local sessions in `team_links`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    /// Lateral peer collaboration (symmetric in display, canonicalized pair).
    Peer,
    /// Cross-branch collaboration link.
    CollaboratesWith,
}

impl LinkKind {
    pub fn as_str(self) -> &'static str {
        match self {
            LinkKind::Peer => "peer",
            LinkKind::CollaboratesWith => "collaborates_with",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "collaborates_with" | "collab" => LinkKind::CollaboratesWith,
            _ => LinkKind::Peer,
        }
    }
}

/// Organization metadata for one local session (`slot_id`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamMember {
    pub slot_id: String,
    /// Superior slot id, or `None` / `Some("moss")` when reporting directly to `moss-kube`.
    pub parent_slot_id: Option<String>,
    /// Concise role positioning (e.g. `leader`, `worker`, `watchdog`, `reviewer`).
    pub org_role: Option<String>,
    /// Squad/project group label (defaults to workspace folder name if unset).
    pub team_group: Option<String>,
    /// True when officially enrolled under `moss-kube`; false when unmanaged/orphan.
    pub enrolled: bool,
    /// Monotonically incremented whenever enrollment, parent, role, group, or peers change.
    pub org_rev: i64,
    /// Highest `org_rev` already injected into the session's live context via hooks.
    pub injected_rev: i64,
    pub updated_at_ms: i64,
}

impl TeamMember {
    /// Normalized parent id: returns `"moss"` for top-level managed members when
    /// `parent_slot_id` is empty or `"moss"`.
    pub fn effective_parent(&self) -> &str {
        self.parent_slot_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(MOSS_ROOT_ID)
    }

    /// True when the member is enrolled and its latest org revision has not yet
    /// been injected into the running session.
    pub fn needs_injection(&self) -> bool {
        self.enrolled && self.org_rev > self.injected_rev
    }
}

/// Explicit lateral collaboration edge between two local session slots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamLink {
    pub from_slot_id: String,
    pub to_slot_id: String,
    pub kind: LinkKind,
    pub note: Option<String>,
    pub created_at_ms: i64,
}

/// Compact description of a related entity for rendering a session's org charter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgRelationSummary {
    pub id: String,
    pub name: String,
    pub role: Option<String>,
    pub status: Option<String>,
}

/// Full contextual snapshot injected once into a session when enrolled or when
/// its org placement changes (`org_rev > injected_rev`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrgCharterContext {
    pub session_name: String,
    pub slot_id: String,
    pub org_role: Option<String>,
    pub team_group: Option<String>,
    pub moss_name: String,
    pub superior: OrgRelationSummary,
    pub peers: Vec<OrgRelationSummary>,
    pub subordinates: Vec<OrgRelationSummary>,
    pub slack_channels: Vec<String>,
    pub org_rev: i64,
}

/// Sanitize a user/CLI-supplied role, group, or note label: strip control chars,
/// collapse whitespace, and cap length. Returns `None` when blank.
pub fn sanitize_label(raw: &str, max_chars: usize) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    let capped: String = collapsed.chars().take(max_chars).collect();
    let trimmed = capped.trim().to_string();
    (!trimmed.is_empty()).then_some(trimmed)
}

/// Canonicalize an unordered pair of slot IDs for symmetric `peer` links so
/// `(A, B)` and `(B, A)` map to a single row in `team_links`.
pub fn canonical_peer_pair<'a>(a: &'a str, b: &'a str) -> (&'a str, &'a str) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

/// Maximum parent-chain depth walked by [`is_ancestor`].
pub const MAX_ANCESTOR_DEPTH: usize = 32;

/// Return `true` when `candidate_ancestor` is a direct or transitive superior of
/// `target_slot_id` in `members` (walking up to [`MAX_ANCESTOR_DEPTH`] hops with
/// cycle detection).
///
/// - When `candidate_ancestor == "moss"`, returns `true` if `target_slot_id` is
///   enrolled and its enrolled parent chain terminates at `"moss"` / `None`.
/// - Returns `false` for self, peers, subordinates, unenrolled targets, or cycles.
pub fn is_ancestor(members: &[TeamMember], candidate_ancestor: &str, target_slot_id: &str) -> bool {
    let anc = candidate_ancestor.trim();
    let target = target_slot_id.trim();
    if anc.is_empty() || target.is_empty() || anc == target {
        return false;
    }

    // If the candidate ancestor is itself a local session record, it must be enrolled.
    if anc != MOSS_ROOT_ID {
        if let Some(m) = members.iter().find(|m| m.slot_id == anc) {
            if !m.enrolled {
                return false;
            }
        }
    }

    let mut visited = std::collections::HashSet::new();
    let mut cur = target;
    visited.insert(cur);

    for _ in 0..MAX_ANCESTOR_DEPTH {
        let Some(member) = members.iter().find(|m| m.slot_id == cur) else {
            return false;
        };
        if !member.enrolled {
            return false;
        }
        let parent = member.effective_parent();
        if parent == anc {
            return true;
        }
        if parent == MOSS_ROOT_ID {
            return false;
        }
        if !visited.insert(parent) {
            return false;
        }
        cur = parent;
    }
    false
}

/// Resolve the organizational [`crate::slot_inbox::SenderRelation`] of `from_slot`
/// relative to `target_slot` using `members` and lateral `links`.
///
/// - Direct or transitive superior (including `"moss"` for enrolled slots) -> `Superior`
/// - Direct or transitive subordinate -> `Subordinate`
/// - Explicit peer link or sibling/lateral session -> `Peer`
pub fn resolve_relation(
    members: &[TeamMember],
    links: &[TeamLink],
    from_slot: &str,
    target_slot: &str,
) -> crate::slot_inbox::SenderRelation {
    use crate::slot_inbox::SenderRelation;

    if from_slot == MOSS_ROOT_ID || is_ancestor(members, from_slot, target_slot) {
        return SenderRelation::Superior;
    }
    if is_ancestor(members, target_slot, from_slot) {
        return SenderRelation::Subordinate;
    }
    let _explicit_peer = links.iter().any(|l| {
        (l.from_slot_id == from_slot && l.to_slot_id == target_slot)
            || (l.from_slot_id == target_slot && l.to_slot_id == from_slot)
    });
    SenderRelation::Peer
}

/// Render a concise (~220-280 token) system-level org charter for injection into
/// Claude (`hookSpecificOutput.additionalContext`) or AGY (`injectSteps[].systemMessage`).
///
/// Designed to stay compact and cache-friendly while making the session aware of:
/// 1. Its own role/group and `moss-kube` org governance;
/// 2. Its superior, authorized lateral peers, subordinates, and Slack channel bridge;
/// 3. Strict communication boundaries (no unauthorized cross-session messaging, no
///    non-owner Slack DM, group channel confidentiality);
/// 4. Dynamic refresh command (`cc-moss team whoami --json`).
pub fn render_org_charter(ctx: &OrgCharterContext, zh: bool) -> String {
    let role_str = ctx
        .org_role
        .as_deref()
        .unwrap_or(if zh { "执行成员" } else { "member" });
    let group_str =
        ctx.team_group
            .as_deref()
            .unwrap_or(if zh { "默认编队" } else { "default" });
    let sup_str = match &ctx.superior.role {
        Some(r) => format!("{} ({})", ctx.superior.name, r),
        None => ctx.superior.name.clone(),
    };
    let peers_str = if ctx.peers.is_empty() {
        if zh {
            "暂无显式平级协作者".to_string()
        } else {
            "none".to_string()
        }
    } else {
        ctx.peers
            .iter()
            .take(8)
            .map(|p| match &p.role {
                Some(r) => format!("{} ({})", p.name, r),
                None => p.name.clone(),
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let subs_str = if ctx.subordinates.is_empty() {
        if zh {
            "暂无下级会话".to_string()
        } else {
            "none".to_string()
        }
    } else {
        ctx.subordinates
            .iter()
            .take(8)
            .map(|s| match &s.role {
                Some(r) => format!("{} ({})", s.name, r),
                None => s.name.clone(),
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let channels_str = if ctx.slack_channels.is_empty() {
        if zh {
            "经由主脑统一协调".to_string()
        } else {
            "coordinated via moss-kube".to_string()
        }
    } else {
        ctx.slack_channels
            .iter()
            .take(6)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    };

    let reviewer_rule_zh = if is_reviewer_role(ctx.org_role.as_deref()) {
        "\n- 只读红线（reviewer 角色）：你负责严格只读的审查、核验与风险分析，严禁修改代码/文件、执行写操作或擅自变更状态；发现问题请直接给出结构化结论并汇报上级。"
    } else {
        ""
    };
    let reviewer_rule_en = if is_reviewer_role(ctx.org_role.as_deref()) {
        "\n- Read-only boundary (reviewer role): you are strictly read-only for code/config/ops review and verification — NEVER edit files, run mutating commands, or change state; report structured findings to your superior."
    } else {
        ""
    };

    if zh {
        format!(
            "[moss-team 组织任命书 · rev {}]\n\
             你已纳入本机主人模式数字主理人 {}（内部代号：chief）的组织架构管理：\n\
             - 内部层级（仅 Agent 间协作使用，禁止对外向真人提及）：owner [人类] → chief [本机数字主理人：{}] → leader → worker / reviewer [严格只读] / watcher\n\
             - 你的身份：{}（角色：{} · 分组：{}）{}\n\
             - 直属上级：{}\n\
             - 平级协作者：{}\n\
             - 下级会话：{}\n\
             - 外部同事协作（Slack 真人/Agent 同事）：仅经 chief（{}）在已授权群组（{}）沟通，禁止绕过 chief 或私信非 Owner 同事。\n\
             组织与协作规范：\n\
             1. 向上汇报：进展、阻塞或需决策事项向直属上级同步（`cc-moss send <上级>` 或按上级约定交付）。\n\
             2. 横向协作：仅允许与上述平级协作者通信，禁止擅自向未授权的无关会话发消息。\n\
             3. 向下管理：在同工作区通过 `cc-moss new <目录> --name <名> --role <角色>` 派出的子会话自动归属到你名下（跨工作区默认直属 chief）；你可以调整自己名下下级的角色/分组/子树内层级，但严禁越权修改上级、平级或树外会话，也不可私自收编游离会话（游离会话统一由 Owner 或 {} 收编）。\n\
             4. 跨支线转交下级：如需将你的下级转交给树外其他会话，执行 `cc-moss team transfer <下级> --to <目标上级> --reason \"...\"` 向你的直属上级发起转交申请。\n\
             5. 动态查表：需要最新上下平级名单时执行 `cc-moss team whoami --json`。",
            ctx.org_rev,
            ctx.moss_name,
            ctx.moss_name,
            ctx.session_name,
            role_str,
            group_str,
            reviewer_rule_zh,
            sup_str,
            peers_str,
            subs_str,
            ctx.moss_name,
            channels_str,
            ctx.moss_name,
        )
    } else {
        format!(
            "[moss-team Org Charter · rev {}]\n\
             You are enrolled under this device's Host digital teammate {} (internal callsign: chief) organization hierarchy:\n\
             - Internal hierarchy (agent-to-agent only, never spoken aloud to humans): owner [human] → chief [local digital teammate: {}] → leader → worker / reviewer [strict read-only] / watcher\n\
             - Identity: {} (role: {} · group: {}){}\n\
             - Superior: {}\n\
             - Authorized peers: {}\n\
             - Subordinates: {}\n\
             - External colleagues (Slack humans/agents): collaborate only via chief ({}) in authorized Slack channels ({}); never DM non-owner colleagues.\n\
             Governance & Collaboration Rules:\n\
             1. Upward: report progress, blockers, or escalations to your superior.\n\
             2. Lateral: communicate only with your listed peers; do not message unrelated sessions without authorization.\n\
             3. Downward: same-workspace sub-sessions spawned via `cc-moss new <dir> --name <n> --role <r>` automatically attach under you (cross-workspace launches default to chief). You may manage roles, groups, and in-subtree reporting for your own subordinates, but never modify yourself, superiors, peers, or outside sessions, and never enroll orphan sessions (only Owner or {} may enroll orphans).\n\
             4. Cross-branch transfer: to hand off a subordinate to a manager outside your subtree, run `cc-moss team transfer <subordinate> --to <target-parent> --reason \"...\"` to request approval from your superior.\n\
             5. Live lookup: run `cc-moss team whoami --json` whenever you need the latest org relations.",
            ctx.org_rev,
            ctx.moss_name,
            ctx.moss_name,
            ctx.session_name,
            role_str,
            group_str,
            reviewer_rule_en,
            sup_str,
            peers_str,
            subs_str,
            ctx.moss_name,
            channels_str,
            ctx.moss_name,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_label_strips_controls_and_caps_length() {
        assert_eq!(
            sanitize_label("  leader\n\t  frontend  ", MAX_LABEL_CHARS).as_deref(),
            Some("leader frontend")
        );
        assert_eq!(sanitize_label("   \n\t ", MAX_LABEL_CHARS), None);
        let long = "a".repeat(100);
        assert_eq!(sanitize_label(&long, 32).unwrap().len(), 32);
    }

    #[test]
    fn canonical_peer_pair_is_symmetric() {
        assert_eq!(canonical_peer_pair("B", "A"), ("A", "B"));
        assert_eq!(canonical_peer_pair("A", "B"), ("A", "B"));
    }

    #[test]
    fn render_org_charter_includes_hierarchy_and_whoami_command() {
        let ctx = OrgCharterContext {
            session_name: "web-ui".into(),
            slot_id: "01TESTSLOT".into(),
            org_role: Some("frontend".into()),
            team_group: Some("cc-moss".into()),
            moss_name: "Moss".into(),
            superior: OrgRelationSummary {
                id: "moss".into(),
                name: "Moss".into(),
                role: Some("moss-kube".into()),
                status: Some("running".into()),
            },
            peers: vec![OrgRelationSummary {
                id: "01PEER".into(),
                name: "rust-core".into(),
                role: Some("backend".into()),
                status: Some("running".into()),
            }],
            subordinates: vec![],
            slack_channels: vec!["#dev".into()],
            org_rev: 2,
        };
        let zh = render_org_charter(&ctx, true);
        assert!(zh.contains("rev 2"));
        assert!(zh.contains("Moss"));
        assert!(zh.contains("rust-core (backend)"));
        assert!(zh.contains("cc-moss team whoami --json"));
        assert!(zh.contains("owner [人类] → chief"));
        assert!(zh.contains("leader → worker / reviewer [严格只读] / watcher"));

        let en = render_org_charter(&ctx, false);
        assert!(en.contains("[moss-team Org Charter · rev 2]"));
        assert!(en.contains("#dev"));
        assert!(en.contains("owner [human] → chief"));
        assert!(en.contains("leader → worker / reviewer [strict read-only] / watcher"));

        // Reviewer role receives explicit read-only charter boundary.
        let mut rev_ctx = ctx.clone();
        rev_ctx.org_role = Some("reviewer".into());
        let rev_zh = render_org_charter(&rev_ctx, true);
        assert!(rev_zh.contains("只读红线（reviewer 角色）"), "{rev_zh}");
        let rev_en = render_org_charter(&rev_ctx, false);
        assert!(
            rev_en.contains("Read-only boundary (reviewer role)"),
            "{rev_en}"
        );
    }

    #[test]
    fn org_role_callsigns_and_mode_mapping() {
        assert_eq!(ORG_ROLE_OWNER, "owner");
        assert_eq!(ORG_ROLE_CHIEF, "chief");
        assert_eq!(ORG_ROLE_LEADER, "leader");
        assert_eq!(ORG_ROLE_WORKER, "worker");
        assert_eq!(ORG_ROLE_REVIEWER, "reviewer");
        assert_eq!(ORG_ROLE_WATCHER, "watcher");
        assert!(is_reviewer_role(Some("reviewer")));
        assert!(is_reviewer_role(Some("Reviewer")));
        assert!(!is_reviewer_role(Some("worker")));
        assert!(is_read_only_org_role(Some("reviewer")));
        assert!(is_read_only_org_role(Some("watcher")));
        assert!(is_read_only_org_role(Some("watchdog")));
        assert!(!is_read_only_org_role(Some("worker")));
        assert_eq!(MOSS_ROOT_ID, "moss");
        assert_eq!(moss_role_callsign(crate::config::MossMode::Host), "chief");
        assert_eq!(
            moss_role_callsign(crate::config::MossMode::Steward),
            "steward"
        );
    }

    fn member(slot_id: &str, parent: Option<&str>, enrolled: bool) -> TeamMember {
        TeamMember {
            slot_id: slot_id.to_string(),
            parent_slot_id: parent.map(str::to_string),
            org_role: None,
            team_group: None,
            enrolled,
            org_rev: 1,
            injected_rev: 1,
            updated_at_ms: 0,
        }
    }

    #[test]
    fn is_ancestor_checks_direct_grandparent_moss_peer_subordinate_and_cycles() {
        use crate::slot_inbox::SenderRelation;

        let members = vec![
            member("leader-a", Some("moss"), true),
            member("lead-sub", Some("leader-a"), true),
            member("worker-a", Some("lead-sub"), true),
            member("peer-b", Some("moss"), true),
            member("orphan-x", Some("leader-a"), false),
        ];
        let links = vec![TeamLink {
            from_slot_id: "leader-a".into(),
            to_slot_id: "peer-b".into(),
            kind: LinkKind::Peer,
            note: None,
            created_at_ms: 0,
        }];

        // Direct & transitive ancestors
        assert!(is_ancestor(&members, "lead-sub", "worker-a"));
        assert!(is_ancestor(&members, "leader-a", "worker-a"));
        assert!(is_ancestor(&members, "moss", "worker-a"));
        assert!(is_ancestor(&members, "moss", "leader-a"));

        // Peer, subordinate, self, and unenrolled must be false
        assert!(!is_ancestor(&members, "peer-b", "leader-a"));
        assert!(!is_ancestor(&members, "peer-b", "worker-a"));
        assert!(!is_ancestor(&members, "worker-a", "leader-a"));
        assert!(!is_ancestor(&members, "leader-a", "leader-a"));
        assert!(!is_ancestor(&members, "leader-a", "orphan-x"));
        assert!(!is_ancestor(&members, "moss", "orphan-x"));

        // resolve_relation
        assert_eq!(
            resolve_relation(&members, &links, "leader-a", "worker-a"),
            SenderRelation::Superior
        );
        assert_eq!(
            resolve_relation(&members, &links, "worker-a", "leader-a"),
            SenderRelation::Subordinate
        );
        assert_eq!(
            resolve_relation(&members, &links, "leader-a", "peer-b"),
            SenderRelation::Peer
        );
        assert_eq!(
            resolve_relation(&members, &links, "moss", "worker-a"),
            SenderRelation::Superior
        );

        // Cycle safety: A -> B -> A must terminate cleanly and return false.
        let cyclic = vec![
            member("cyc-a", Some("cyc-b"), true),
            member("cyc-b", Some("cyc-a"), true),
        ];
        assert!(!is_ancestor(&cyclic, "moss", "cyc-a"));
        assert!(!is_ancestor(&cyclic, "other", "cyc-a"));
    }
}
