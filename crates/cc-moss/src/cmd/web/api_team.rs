//! Web Console Team / Org Topology API (`/api/v1/team/*`).
//!
//! All mutation endpoints sit behind `web/mod.rs`'s mandatory `Host` + `Origin`/`Sec-Fetch-Site`
//! + constant-time `X-Moss-CSRF` middleware and append structured entries to `<state>/audit.jsonl`.

use std::path::Path;

use moss_core::config::Config;
use moss_core::moss::act::{append_audit, audit_path};
use moss_core::registry::Registry;
use moss_core::slot::{now_ms, rfc3339, Slot, Status};
use moss_core::team::{LinkKind, MOSS_ROOT_ID};
use serde::Deserialize;
use serde_json::json;

use super::{WebContext, WebResponse};

/// Normalize a parent alias (`""`, `"moss"`, `"__moss__"`, case-insensitive) to `MOSS_ROOT_ID`.
fn normalize_parent_alias(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case(MOSS_ROOT_ID)
        || trimmed.eq_ignore_ascii_case("__moss__")
    {
        None
    } else {
        Some(trimmed)
    }
}

fn is_active_non_moss_slot(slot: &Slot) -> bool {
    !slot.is_moss()
        && !slot.is_archived()
        && crate::reconcile::slot_effective_status(slot) != Status::Closed
}

/// `GET /api/v1/team/topology`
pub fn handle_team_topology(ctx: &WebContext) -> WebResponse {
    match crate::cmd::team::build_topology(&ctx.state_dir, &ctx.cfg_path) {
        Ok(topo) => match serde_json::to_value(&topo) {
            Ok(val) => ctx.json_ok(val),
            Err(e) => ctx.json_error(500, "serialize_error", &format!("{e:#}")),
        },
        Err(e) => ctx.json_error(500, "topology_error", &format!("{e:#}")),
    }
}

#[derive(Debug, Deserialize)]
struct EnrollInput {
    slot_id: String,
    #[serde(default)]
    parent_slot_id: Option<String>,
    #[serde(default)]
    org_role: Option<String>,
    #[serde(default)]
    team_group: Option<String>,
    #[serde(default)]
    notify: Option<bool>,
}

/// `POST /api/v1/team/enroll`
pub fn handle_team_enroll(ctx: &WebContext, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: EnrollInput = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => {
            return ctx.json_error(400, "invalid_json", &format!("invalid request body: {e}"))
        }
    };
    let slot_id = input.slot_id.trim();
    if slot_id.is_empty() {
        return ctx.json_error(400, "invalid_slot_id", "slot_id is required");
    }

    let db_path = ctx.state_dir.join("registry.db");
    let registry = match Registry::open(&db_path) {
        Ok(r) => r,
        Err(e) => return ctx.json_error(500, "registry_error", &format!("{e:#}")),
    };
    let slots = registry.slots().unwrap_or_default();
    let Some(slot) = slots.iter().find(|s| s.slot_id == slot_id) else {
        return ctx.json_error(404, "not_found", &format!("session `{slot_id}` not found"));
    };
    if slot.is_moss() {
        return ctx.json_error(
            400,
            "invalid_slot_id",
            "moss-kube is the org root and cannot be enrolled as a subordinate",
        );
    }
    if !is_active_non_moss_slot(slot) {
        return ctx.json_error(
            400,
            "invalid_slot_id",
            &format!("session `{slot_id}` is closed or archived and cannot be enrolled"),
        );
    }

    let parent_id = match input
        .parent_slot_id
        .as_deref()
        .and_then(normalize_parent_alias)
    {
        None => MOSS_ROOT_ID.to_string(),
        Some(other) => {
            if !slots
                .iter()
                .any(|s| s.slot_id == other && is_active_non_moss_slot(s))
            {
                return ctx.json_error(
                    400,
                    "invalid_parent",
                    &format!("parent session `{other}` not found or is not active"),
                );
            }
            other.to_string()
        }
    };
    let default_group = crate::cmd::team::default_group_from_cwd(&slot.cwd);
    let eff_group = input
        .team_group
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or(default_group);

    let member = match registry.team_enroll(
        slot_id,
        Some(&parent_id),
        input.org_role.as_deref(),
        eff_group.as_deref(),
        now_ms(),
    ) {
        Ok(m) => m,
        Err(e) => return ctx.json_error(400, "enroll_failed", &format!("{e:#}")),
    };

    record_team_audit(
        &ctx.state_dir,
        "team.enroll",
        vec![slot_id.to_string(), parent_id.clone()],
        format!("已收编会话 {slot_id} 至上级 {parent_id}"),
    );

    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    let sync = if input.notify == Some(false) {
        crate::cmd::team::SyncOutcome::SkippedNotifyOff
    } else {
        crate::cmd::team::sync_charter_if_idle_with_config(
            &ctx.state_dir,
            &cfg,
            &registry,
            slot,
            input.notify == Some(true),
        )
    };

    ctx.json_ok(json!({
        "ok": true,
        "member": member,
        "sync_status": sync.as_code(),
        "sync_message": sync.describe_zh(),
    }))
}

#[derive(Debug, Deserialize)]
struct UnenrollInput {
    slot_id: String,
}

/// `POST /api/v1/team/unenroll`
pub fn handle_team_unenroll(ctx: &WebContext, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: UnenrollInput = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => {
            return ctx.json_error(400, "invalid_json", &format!("invalid request body: {e}"))
        }
    };
    let slot_id = input.slot_id.trim();
    if slot_id.is_empty() {
        return ctx.json_error(400, "invalid_slot_id", "slot_id is required");
    }

    let db_path = ctx.state_dir.join("registry.db");
    let registry = match Registry::open(&db_path) {
        Ok(r) => r,
        Err(e) => return ctx.json_error(500, "registry_error", &format!("{e:#}")),
    };
    let slots = registry.slots().unwrap_or_default();
    let Some(slot) = slots.iter().find(|s| s.slot_id == slot_id) else {
        return ctx.json_error(404, "not_found", &format!("session `{slot_id}` not found"));
    };
    if slot.is_moss() {
        return ctx.json_error(
            400,
            "invalid_slot_id",
            "moss-kube is the org root and cannot be unenrolled",
        );
    }
    if let Err(e) = registry.team_unenroll(slot_id, now_ms()) {
        return ctx.json_error(400, "unenroll_failed", &format!("{e:#}"));
    }

    record_team_audit(
        &ctx.state_dir,
        "team.unenroll",
        vec![slot_id.to_string()],
        format!("已将会话 {slot_id} 移出组织编队"),
    );

    ctx.json_ok(json!({ "ok": true }))
}

/// Distinguishes an omitted JSON field (`None`) from an explicit `null` (`Some(None)`)
/// or string value (`Some(Some(s))`), so `PATCH /api/v1/team/member` can clear
/// `org_role`/`team_group` or reset `parent_slot_id` back to `moss` via either
/// explicit `null`, `""`, or `"moss"`.
fn deserialize_nullable_patch<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::<String>::deserialize(deserializer)?))
}

#[derive(Debug, Deserialize)]
struct PatchMemberInput {
    slot_id: String,
    #[serde(default, deserialize_with = "deserialize_nullable_patch")]
    parent_slot_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_nullable_patch")]
    org_role: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_nullable_patch")]
    team_group: Option<Option<String>>,
}

/// `PATCH /api/v1/team/member`
pub fn handle_team_member_patch(ctx: &WebContext, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: PatchMemberInput = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => {
            return ctx.json_error(400, "invalid_json", &format!("invalid request body: {e}"))
        }
    };
    let slot_id = input.slot_id.trim();
    if slot_id.is_empty() {
        return ctx.json_error(400, "invalid_slot_id", "slot_id is required");
    }

    let db_path = ctx.state_dir.join("registry.db");
    let registry = match Registry::open(&db_path) {
        Ok(r) => r,
        Err(e) => return ctx.json_error(500, "registry_error", &format!("{e:#}")),
    };
    let slots = registry.slots().unwrap_or_default();
    let Some(slot) = slots.iter().find(|s| s.slot_id == slot_id) else {
        return ctx.json_error(404, "not_found", &format!("session `{slot_id}` not found"));
    };
    if !is_active_non_moss_slot(slot) {
        return ctx.json_error(
            400,
            "invalid_slot_id",
            &format!("session `{slot_id}` is Moss, closed, or archived"),
        );
    }
    let prev_member = registry.team_member(slot_id).ok().flatten();

    let validated_parent = match input.parent_slot_id {
        None => None,
        Some(None) => Some(MOSS_ROOT_ID.to_string()),
        Some(Some(raw)) => match normalize_parent_alias(&raw) {
            None => Some(MOSS_ROOT_ID.to_string()),
            Some(trimmed) => {
                if !slots
                    .iter()
                    .any(|s| s.slot_id == trimmed && is_active_non_moss_slot(s))
                {
                    return ctx.json_error(
                        400,
                        "invalid_parent",
                        &format!("parent session `{trimmed}` not found or is not active"),
                    );
                }
                Some(trimmed.to_string())
            }
        },
    };
    let next_role = input.org_role.map(|opt| opt.unwrap_or_default());
    let next_group = input.team_group.map(|opt| opt.unwrap_or_default());

    let member = match registry.team_update_member(
        slot_id,
        validated_parent.as_deref(),
        next_role.as_deref(),
        next_group.as_deref(),
        now_ms(),
    ) {
        Ok(m) => m,
        Err(e) => return ctx.json_error(400, "update_failed", &format!("{e:#}")),
    };

    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    let core_changed = prev_member
        .as_ref()
        .map(|p| p.parent_slot_id != member.parent_slot_id || p.org_role != member.org_role)
        .unwrap_or(true);
    let sync = if core_changed {
        crate::cmd::team::sync_charter_if_idle_with_config(
            &ctx.state_dir,
            &cfg,
            &registry,
            slot,
            false,
        )
    } else if member.needs_injection() {
        crate::cmd::team::SyncOutcome::PendingNextTurn
    } else {
        crate::cmd::team::SyncOutcome::AlreadySynced
    };

    record_team_audit(
        &ctx.state_dir,
        "team.member_update",
        vec![slot_id.to_string()],
        format!(
            "已更新会话 {slot_id} 组织属性（上级：{} · 角色：{}）",
            member.effective_parent(),
            member.org_role.as_deref().unwrap_or("-")
        ),
    );

    ctx.json_ok(json!({
        "ok": true,
        "member": member,
        "sync_status": sync.as_code(),
        "sync_message": sync.describe_zh(),
    }))
}

#[derive(Debug, Deserialize)]
struct SyncInput {
    slot_id: String,
    #[serde(default)]
    force: Option<bool>,
}

/// `POST /api/v1/team/sync` — immediately deliver an org-charter sync cue to a running idle session.
pub fn handle_team_sync(ctx: &WebContext, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: SyncInput = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => {
            return ctx.json_error(400, "invalid_json", &format!("invalid request body: {e}"))
        }
    };
    let slot_id = input.slot_id.trim();
    if slot_id.is_empty() {
        return ctx.json_error(400, "invalid_slot_id", "slot_id is required");
    }
    let db_path = ctx.state_dir.join("registry.db");
    let registry = match Registry::open(&db_path) {
        Ok(r) => r,
        Err(e) => return ctx.json_error(500, "registry_error", &format!("{e:#}")),
    };
    let slots = registry.slots().unwrap_or_default();
    let Some(slot) = slots.iter().find(|s| s.slot_id == slot_id && !s.is_moss()) else {
        return ctx.json_error(404, "not_found", &format!("session `{slot_id}` not found"));
    };
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    let outcome = crate::cmd::team::sync_charter_if_idle_with_config(
        &ctx.state_dir,
        &cfg,
        &registry,
        slot,
        input.force == Some(true),
    );
    if outcome.is_synced() {
        record_team_audit(
            &ctx.state_dir,
            "team.sync",
            vec![slot_id.to_string()],
            format!("已即时推送组织任命书同步至会话 {slot_id}"),
        );
    }
    ctx.json_ok(json!({
        "ok": true,
        "synced": outcome.is_synced(),
        "sync_status": outcome.as_code(),
        "message": outcome.describe_zh(),
    }))
}

#[derive(Debug, Deserialize)]
struct AddLinkInput {
    from_slot_id: String,
    to_slot_id: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

/// `POST /api/v1/team/links`
pub fn handle_team_links_create(ctx: &WebContext, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: AddLinkInput = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => {
            return ctx.json_error(400, "invalid_json", &format!("invalid request body: {e}"))
        }
    };
    let from = input.from_slot_id.trim();
    let to = input.to_slot_id.trim();
    if from.is_empty() || to.is_empty() {
        return ctx.json_error(
            400,
            "invalid_link",
            "from_slot_id and to_slot_id are required",
        );
    }

    let db_path = ctx.state_dir.join("registry.db");
    let registry = match Registry::open(&db_path) {
        Ok(r) => r,
        Err(e) => return ctx.json_error(500, "registry_error", &format!("{e:#}")),
    };
    let slots = registry.slots().unwrap_or_default();
    let Some(from_slot) = slots.iter().find(|s| s.slot_id == from) else {
        return ctx.json_error(
            404,
            "not_found",
            "both from_slot_id and to_slot_id must reference existing sessions",
        );
    };
    let Some(to_slot) = slots.iter().find(|s| s.slot_id == to) else {
        return ctx.json_error(
            404,
            "not_found",
            "both from_slot_id and to_slot_id must reference existing sessions",
        );
    };
    if !is_active_non_moss_slot(from_slot) || !is_active_non_moss_slot(to_slot) {
        return ctx.json_error(
            400,
            "invalid_link",
            "both from_slot_id and to_slot_id must reference active non-Moss sessions",
        );
    }

    let kind = input
        .kind
        .as_deref()
        .map(LinkKind::parse)
        .unwrap_or(LinkKind::Peer);
    let link = match registry.team_add_link(from, to, kind, input.note.as_deref(), now_ms()) {
        Ok(l) => l,
        Err(e) => return ctx.json_error(400, "link_failed", &format!("{e:#}")),
    };

    record_team_audit(
        &ctx.state_dir,
        "team.link_add",
        vec![from.to_string(), to.to_string(), kind.as_str().to_string()],
        format!("已建立平级协作连线 {from} <-> {to}"),
    );

    ctx.json_ok(json!({
        "ok": true,
        "link": link,
    }))
}

#[derive(Debug, Deserialize)]
struct DeleteLinkInput {
    from_slot_id: String,
    to_slot_id: String,
}

/// `DELETE /api/v1/team/links`
pub fn handle_team_links_delete(ctx: &WebContext, body: &[u8]) -> WebResponse {
    if let Err(resp) = super::require_host_mode(ctx) {
        return resp;
    }
    let input: DeleteLinkInput = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => {
            return ctx.json_error(400, "invalid_json", &format!("invalid request body: {e}"))
        }
    };
    let from = input.from_slot_id.trim();
    let to = input.to_slot_id.trim();
    if from.is_empty() || to.is_empty() {
        return ctx.json_error(
            400,
            "invalid_link",
            "from_slot_id and to_slot_id are required",
        );
    }

    let db_path = ctx.state_dir.join("registry.db");
    let registry = match Registry::open(&db_path) {
        Ok(r) => r,
        Err(e) => return ctx.json_error(500, "registry_error", &format!("{e:#}")),
    };
    let removed = match registry.team_remove_link(from, to, now_ms()) {
        Ok(n) => n,
        Err(e) => return ctx.json_error(400, "unlink_failed", &format!("{e:#}")),
    };

    record_team_audit(
        &ctx.state_dir,
        "team.link_remove",
        vec![from.to_string(), to.to_string()],
        format!("已移除协作连线 {from} <-> {to}（{removed} 条）"),
    );

    ctx.json_ok(json!({
        "ok": true,
        "removed": removed,
    }))
}

fn record_team_audit(state_dir: &Path, action: &str, args: Vec<String>, message: String) {
    let line = json!({
        "schema": 1,
        "at": rfc3339(now_ms()),
        "by": "web-console",
        "action": action,
        "args": args,
        "outcome": "done",
        "message": message,
    });
    let _ = append_audit(&audit_path(state_dir), &line.to_string());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize};
    use std::sync::{Arc, Mutex};

    use moss_core::agent::AgentKind;
    use moss_core::event::{Context, Event, StartSource};
    use serde_json::Value;

    use crate::cmd::web::auth::AuthState;

    fn test_ctx(dir: &Path) -> WebContext {
        let cfg_path = dir.join("config.toml");
        std::fs::write(
            &cfg_path,
            "[moss]\nenabled = true\nmode = \"host\"\nbackend = \"agy\"\n[team]\nauto_enroll = false\n",
        )
        .unwrap();
        WebContext {
            state_dir: dir.to_path_buf(),
            cfg_path,
            port: 17420,
            auth: Mutex::new(AuthState::new("deadbeef".repeat(8))),
            auth_epoch: AtomicU64::new(0),
            web_stop: Arc::new(AtomicBool::new(false)),
            daemon_stop: Arc::new(AtomicBool::new(false)),
            sse_active: Arc::new(AtomicUsize::new(0)),
            sse_workers: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn seed_slot(reg: &mut Registry, sid: &str, name: &str) -> String {
        let ev = Event::Start {
            source: StartSource::Startup,
            session_id: sid.to_string(),
            cwd: "/tmp/work/demo".to_string(),
            title: Some(name.to_string()),
            transcript_path: None,
        };
        let ctx = Context {
            pid: None,
            pid_start: None,
            tmux: None,
            launch_args: None,
            provider: None,
            now_ms: now_ms(),
        };
        reg.apply_for(AgentKind::Claude, &ev, &ctx).unwrap();
        reg.slots()
            .unwrap()
            .into_iter()
            .find(|s| s.session_id == sid)
            .unwrap()
            .slot_id
    }

    #[test]
    fn team_api_endpoints_crud_cycle_guard_and_audit() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = test_ctx(dir.path());
        let mut reg = Registry::open(&dir.path().join("registry.db")).unwrap();
        let slot_a = seed_slot(&mut reg, "s-a", "alpha");
        let slot_b = seed_slot(&mut reg, "s-b", "beta");
        drop(reg);

        // 1. Enroll A under moss, B under A.
        let r1 = handle_team_enroll(
            &ctx,
            serde_json::to_vec(&json!({
                "slot_id": slot_a,
                "org_role": "leader",
                "team_group": "core"
            }))
            .unwrap()
            .as_slice(),
        );
        assert_eq!(r1.status, 200);
        let r2 = handle_team_enroll(
            &ctx,
            serde_json::to_vec(&json!({
                "slot_id": slot_b,
                "parent_slot_id": slot_a,
                "org_role": "worker"
            }))
            .unwrap()
            .as_slice(),
        );
        assert_eq!(r2.status, 200);

        // 2. Cycle attempt (reparent A under B) must return 400!
        let r_cycle = handle_team_member_patch(
            &ctx,
            serde_json::to_vec(&json!({
                "slot_id": slot_a,
                "parent_slot_id": slot_b
            }))
            .unwrap()
            .as_slice(),
        );
        assert_eq!(r_cycle.status, 400);

        // 2b. Reparent B back to moss-kube via explicit `null` AND clear role via `null`.
        let r_reparent_null = handle_team_member_patch(
            &ctx,
            serde_json::to_vec(&json!({
                "slot_id": slot_b,
                "parent_slot_id": null,
                "org_role": null
            }))
            .unwrap()
            .as_slice(),
        );
        assert_eq!(r_reparent_null.status, 200);
        let reparent_body: Value = serde_json::from_slice(&r_reparent_null.body).unwrap();
        assert_eq!(reparent_body["member"]["parent_slot_id"], MOSS_ROOT_ID);
        assert!(reparent_body["member"]["org_role"].is_null());

        // 2c. Omitting parent_slot_id leaves an existing custom parent untouched.
        let r_set_parent = handle_team_member_patch(
            &ctx,
            serde_json::to_vec(&json!({
                "slot_id": slot_b,
                "parent_slot_id": slot_a,
                "org_role": "worker"
            }))
            .unwrap()
            .as_slice(),
        );
        assert_eq!(r_set_parent.status, 200);
        let r_omit = handle_team_member_patch(
            &ctx,
            serde_json::to_vec(&json!({
                "slot_id": slot_b,
                "org_role": "reviewer"
            }))
            .unwrap()
            .as_slice(),
        );
        assert_eq!(r_omit.status, 200);
        let omit_body: Value = serde_json::from_slice(&r_omit.body).unwrap();
        assert_eq!(omit_body["member"]["parent_slot_id"], slot_a);
        assert_eq!(omit_body["member"]["org_role"], "reviewer");

        // 3. Add peer link A <-> B.
        let r_link = handle_team_links_create(
            &ctx,
            serde_json::to_vec(&json!({
                "from_slot_id": slot_a,
                "to_slot_id": slot_b,
                "note": "sync"
            }))
            .unwrap()
            .as_slice(),
        );
        assert_eq!(r_link.status, 200);

        // 4. GET /api/v1/team/topology reflects enrolled nodes & link.
        let r_topo = handle_team_topology(&ctx);
        assert_eq!(r_topo.status, 200);
        let topo: Value = serde_json::from_slice(&r_topo.body).unwrap();
        assert_eq!(topo["host_mode"], true);
        assert_eq!(topo["dm_policy"], "owner_only_deflect");
        assert_eq!(topo["stats"]["managed"], 2);
        assert_eq!(topo["links"].as_array().unwrap().len(), 1);

        // 5. DELETE /api/v1/team/links removes the link.
        let r_del = handle_team_links_delete(
            &ctx,
            serde_json::to_vec(&json!({
                "from_slot_id": slot_a,
                "to_slot_id": slot_b
            }))
            .unwrap()
            .as_slice(),
        );
        assert_eq!(r_del.status, 200);
        let del_json: Value = serde_json::from_slice(&r_del.body).unwrap();
        assert_eq!(del_json["removed"], 1);

        // 6. POST /api/v1/team/unenroll moves B to unmanaged.
        let r_un = handle_team_unenroll(
            &ctx,
            serde_json::to_vec(&json!({ "slot_id": slot_b }))
                .unwrap()
                .as_slice(),
        );
        assert_eq!(r_un.status, 200);

        // 7. Audit log captured all mutations.
        let audit = std::fs::read_to_string(audit_path(dir.path())).unwrap();
        assert!(audit.contains("team.enroll"));
        assert!(audit.contains("team.link_add"));
        assert!(audit.contains("team.link_remove"));
        assert!(audit.contains("team.unenroll"));
    }

    #[test]
    fn team_api_sync_moss_alias_notify_off_group_patch_and_unenroll_validation() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = test_ctx(dir.path());
        let mut reg = Registry::open(&dir.path().join("registry.db")).unwrap();
        let slot_a = seed_slot(&mut reg, "s-a", "alpha");
        let slot_b = seed_slot(&mut reg, "s-b", "beta");
        let moss_id = seed_slot(&mut reg, "s-moss", "Moss");
        reg.set_role(&moss_id, moss_core::moss::ROLE).unwrap();
        drop(reg);

        // 1. Enroll with `__moss__` alias and `notify: false` -> `notify_disabled`, NOT `not_running`.
        let r_en = handle_team_enroll(
            &ctx,
            serde_json::to_vec(&json!({
                "slot_id": slot_a,
                "parent_slot_id": "__moss__",
                "org_role": "leader",
                "team_group": "core",
                "notify": false
            }))
            .unwrap()
            .as_slice(),
        );
        assert_eq!(r_en.status, 200);
        let en_body: Value = serde_json::from_slice(&r_en.body).unwrap();
        assert_eq!(en_body["member"]["parent_slot_id"], MOSS_ROOT_ID);
        assert_eq!(en_body["sync_status"], "notify_disabled");

        // 2. Patch `team_group` only -> returns `pending_next_turn` instead of lying `already_synced`.
        let r_grp = handle_team_member_patch(
            &ctx,
            serde_json::to_vec(&json!({
                "slot_id": slot_a,
                "team_group": "platform"
            }))
            .unwrap()
            .as_slice(),
        );
        assert_eq!(r_grp.status, 200);
        let grp_body: Value = serde_json::from_slice(&r_grp.body).unwrap();
        assert_eq!(grp_body["sync_status"], "pending_next_turn");

        // 3. Patch `parent_slot_id` via `__moss__` alias works identically.
        let r_p = handle_team_member_patch(
            &ctx,
            serde_json::to_vec(&json!({
                "slot_id": slot_a,
                "parent_slot_id": "__MOSS__"
            }))
            .unwrap()
            .as_slice(),
        );
        assert_eq!(r_p.status, 200);
        let p_body: Value = serde_json::from_slice(&r_p.body).unwrap();
        assert_eq!(p_body["member"]["parent_slot_id"], MOSS_ROOT_ID);

        // 4. POST /api/v1/team/sync returns structured status (`not_running` for non-live slot,
        //    `unenrolled` for unenrolled slot, 404 for nonexistent/Moss).
        let r_sync_a = handle_team_sync(
            &ctx,
            serde_json::to_vec(&json!({ "slot_id": slot_a, "force": true }))
                .unwrap()
                .as_slice(),
        );
        assert_eq!(r_sync_a.status, 200);
        let sync_a: Value = serde_json::from_slice(&r_sync_a.body).unwrap();
        assert_eq!(sync_a["synced"], false);
        assert_eq!(sync_a["sync_status"], "not_running");

        let r_sync_b = handle_team_sync(
            &ctx,
            serde_json::to_vec(&json!({ "slot_id": slot_b }))
                .unwrap()
                .as_slice(),
        );
        assert_eq!(r_sync_b.status, 200);
        let sync_b: Value = serde_json::from_slice(&r_sync_b.body).unwrap();
        assert_eq!(sync_b["sync_status"], "unenrolled");

        let r_sync_missing = handle_team_sync(
            &ctx,
            serde_json::to_vec(&json!({ "slot_id": "01DOESNOTEXIST" }))
                .unwrap()
                .as_slice(),
        );
        assert_eq!(r_sync_missing.status, 404);

        // 5. Unenroll rejects nonexistent (404) and Moss (400) instead of returning 200 OK.
        let r_un_missing = handle_team_unenroll(
            &ctx,
            serde_json::to_vec(&json!({ "slot_id": "01DOESNOTEXIST" }))
                .unwrap()
                .as_slice(),
        );
        assert_eq!(r_un_missing.status, 404);

        let r_un_moss = handle_team_unenroll(
            &ctx,
            serde_json::to_vec(&json!({ "slot_id": moss_id }))
                .unwrap()
                .as_slice(),
        );
        assert_eq!(r_un_moss.status, 400);
    }
}
