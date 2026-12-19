//! `cc-moss send <name> -- <text>`: reliable per-slot durable inbox delivery
//! (with zero-latency fast path when target is idle, durable Moss inbox routing
//! when targeting Moss, and `--raw-immediate` escape hatch), plus
//! `cc-moss msg status` and `cc-moss inbox list`.

use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use moss_core::event::SLOT_ID_ENV;
use moss_core::host::{AnyHostBackend, HostBackend, SendTextMode, SendTextOptions};
use moss_core::moss::chat::FROM_YOU;
use moss_core::moss::inbox as moss_inbox;
use moss_core::registry::Registry;
use moss_core::slot::{now_ms, rfc3339, Slot, Status};
use moss_core::slot_inbox::{
    self, SenderRelation, SlotMessage, SlotMessageKind, SlotMessagePriority, SlotMessageStatus,
};
use moss_core::team::{resolve_relation, MOSS_ROOT_ID};
use moss_core::{moss, proc, store_dir};
use serde_json::json;

use super::slot_courier;

const SEND_TIMEOUT: Duration = Duration::from_secs(5);

/// Options controlling `cc-moss send` delivery behavior.
#[derive(Debug, Clone)]
pub struct SendOptions {
    pub priority: SlotMessagePriority,
    pub wait_delivered_secs: Option<u64>,
    pub raw_immediate: bool,
    pub json: bool,
    pub from_override: Option<String>,
    pub dedup_key: Option<String>,
    pub epoch: Option<u64>,
    pub watchdog_id: Option<String>,
    pub no_queue: bool,
}

impl Default for SendOptions {
    fn default() -> Self {
        Self {
            priority: SlotMessagePriority::Normal,
            wait_delivered_secs: None,
            raw_immediate: false,
            json: false,
            from_override: None,
            dedup_key: None,
            epoch: None,
            watchdog_id: None,
            no_queue: false,
        }
    }
}

/// Legacy signature preserved for existing CLI call sites: uses reliable inbox
/// delivery by default (and routes Moss targets into Moss's durable inbox).
#[allow(dead_code)]
pub fn run(name: &str, text: &str) -> Result<()> {
    let text = validate_text(text)?;
    let rename_target = text
        .trim()
        .strip_prefix("/rename ")
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(new_name) = rename_target {
        return run_rename_immediate(name, text, new_name);
    }

    let outcome = execute_send(name, text, &SendOptions::default())?;
    match outcome {
        SendOutcome::MossInbox { .. } | SendOutcome::RawImmediate { .. } => Ok(()),
        SendOutcome::SlotInbox { msg, .. } => {
            if msg.status == SlotMessageStatus::Failed {
                bail!(
                    "{}",
                    msg.last_error
                        .as_deref()
                        .unwrap_or("message delivery failed")
                );
            }
            Ok(())
        }
    }
}

/// Full-featured `cc-moss send` entrypoint supporting `--priority`,
/// `--wait-delivered`, `--raw-immediate`, `--json`, `--from`, and transparent
/// cross-device / multi-instance mesh routing (`<peer>:<slot>`, `#<instance>:<slot>`).
pub fn run_with_options(target: &str, text: &str, opts: SendOptions) -> ExitCode {
    let validated = match validate_text(text) {
        Ok(t) => t,
        Err(e) => return print_send_err(opts.json, "invalid_text", &e.to_string()),
    };

    let cfg = moss_core::config::Config::load().unwrap_or_default();
    let local_device = super::peer::effective_device_slug(&cfg);
    let local_instance = cfg.mesh.effective_instance_id();
    let local_target =
        match moss_core::mesh::parse_mesh_address(target, &local_device, local_instance) {
            Ok(moss_core::mesh::MeshAddress::LocalSlot { slot }) => slot,
            Ok(addr) => return super::peer::route_mesh_send(addr, validated, &opts, &cfg),
            Err(e) => return print_send_err(opts.json, "invalid_target", &e.to_string()),
        };

    if let Some(new_name) = validated
        .trim()
        .strip_prefix("/rename ")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return match run_rename_immediate(&local_target, validated, new_name) {
            Ok(()) => {
                if opts.json {
                    println!(
                        "{}",
                        json!({
                            "ok": true,
                            "mode": "rename",
                            "target": local_target,
                            "new_name": new_name,
                        })
                    );
                }
                ExitCode::SUCCESS
            }
            Err(e) => print_send_err(opts.json, "rename_failed", &e.to_string()),
        };
    }

    match execute_send(&local_target, validated, &opts) {
        Ok(SendOutcome::MossInbox {
            msg_id,
            from,
            bot_name,
        }) => {
            if opts.json {
                println!(
                    "{}",
                    json!({
                        "ok": true,
                        "mode": "moss_inbox",
                        "target": bot_name,
                        "from": from,
                        "msg_id": msg_id,
                        "status": "queued",
                    })
                );
            } else {
                println!("Queued message {msg_id} for {bot_name} (inbox).");
            }
            ExitCode::SUCCESS
        }
        Ok(SendOutcome::RawImmediate { slot_id, slot_name }) => {
            if opts.json {
                println!(
                    "{}",
                    json!({
                        "ok": true,
                        "mode": "raw_immediate",
                        "slot_id": slot_id,
                        "target": slot_name,
                        "delivered": true,
                    })
                );
            }
            ExitCode::SUCCESS
        }
        Ok(SendOutcome::SlotInbox { msg, timed_out }) => {
            let ok = !timed_out
                && !matches!(
                    msg.status,
                    SlotMessageStatus::Failed | SlotMessageStatus::Expired
                );
            if opts.json {
                println!(
                    "{}",
                    json!({
                        "ok": ok,
                        "mode": "slot_inbox",
                        "msg_id": msg.id,
                        "target_slot_id": msg.target_slot_id,
                        "status": msg.status.as_str(),
                        "priority": msg.priority.as_str(),
                        "relation": msg.from_relation.as_str(),
                        "delivered_at_ms": msg.delivered_at_ms,
                        "timed_out": timed_out,
                        "last_error": msg.last_error,
                    })
                );
            } else if timed_out {
                eprintln!(
                    "cc-moss: timed out waiting for delivery of {} (status: {})",
                    msg.id,
                    msg.status.as_str()
                );
            } else if !ok {
                eprintln!(
                    "cc-moss: delivery failed for {}: {}",
                    msg.id,
                    msg.last_error.as_deref().unwrap_or(msg.status.as_str())
                );
            }
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(e) => print_send_err(opts.json, "send_failed", &e.to_string()),
    }
}

/// `cc-moss msg status <msg_id> [--json]`: inspect delivery state of a per-slot inbox message.
pub fn cmd_msg_status(msg_id: &str, json_out: bool) -> ExitCode {
    let state_dir = store_dir::state_dir();
    match slot_inbox::get_message(&state_dir, msg_id) {
        Ok(Some(msg)) => {
            if json_out {
                println!(
                    "{}",
                    json!({
                        "ok": true,
                        "message": msg,
                    })
                );
            } else {
                println!(
                    "msg {} -> {} [{}] priority={} attempts={} from={} ({})",
                    msg.id,
                    msg.target_slot_id,
                    msg.status.as_str(),
                    msg.priority.as_str(),
                    msg.attempts,
                    msg.from_name,
                    msg.from_relation.as_str(),
                );
                if let Some(err) = &msg.last_error {
                    println!("  last_error: {err}");
                }
            }
            ExitCode::SUCCESS
        }
        Ok(None) => {
            if json_out {
                println!(
                    "{}",
                    json!({
                        "ok": false,
                        "error": "not_found",
                        "msg_id": msg_id,
                    })
                );
            } else {
                eprintln!("cc-moss: message `{msg_id}` not found");
            }
            ExitCode::FAILURE
        }
        Err(e) => print_send_err(json_out, "msg_status_failed", &e.to_string()),
    }
}

/// `cc-moss inbox list [<target>] [--all] [--json]`: list per-slot durable inbox messages.
pub fn cmd_inbox_list(target: Option<&str>, include_all: bool, json_out: bool) -> ExitCode {
    let state_dir = store_dir::state_dir();
    let msgs_res: Result<Vec<SlotMessage>> = (|| {
        if let Some(t) = target {
            let slot_id =
                if let Ok(registry) = Registry::open_read_only(&store_dir::registry_path()) {
                    if let Ok(slots) = registry.slots() {
                        super::resolve(&slots, t)
                            .map(|s| s.slot_id.clone())
                            .unwrap_or_else(|_| t.to_string())
                    } else {
                        t.to_string()
                    }
                } else {
                    t.to_string()
                };
            return slot_inbox::list_slot_messages(&state_dir, &slot_id, include_all);
        }

        let root = slot_inbox::inbox_root(&state_dir);
        if !root.exists() {
            return Ok(Vec::new());
        }
        let mut slot_ids: Vec<String> = if include_all {
            let mut dirs = Vec::new();
            for entry in std::fs::read_dir(&root)? {
                let Ok(entry) = entry else { continue };
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if !name.starts_with('.') && path.is_dir() {
                    dirs.push(name.to_string());
                }
            }
            dirs.sort();
            dirs
        } else {
            slot_inbox::list_slots_with_pending(&state_dir)?
        };
        slot_ids.sort();
        slot_ids.dedup();

        let mut all = Vec::new();
        for sid in slot_ids {
            all.extend(slot_inbox::list_slot_messages(
                &state_dir,
                &sid,
                include_all,
            )?);
        }
        Ok(all)
    })();

    match msgs_res {
        Ok(messages) => {
            if json_out {
                println!(
                    "{}",
                    json!({
                        "ok": true,
                        "count": messages.len(),
                        "messages": messages,
                    })
                );
            } else if messages.is_empty() {
                println!("No inbox messages.");
            } else {
                for m in &messages {
                    let preview: String = m
                        .text
                        .lines()
                        .next()
                        .unwrap_or("")
                        .chars()
                        .take(60)
                        .collect();
                    println!(
                        "{}  {}  [{}]  {}  from {} ({})  {}",
                        m.id,
                        m.target_slot_id,
                        m.status.as_str(),
                        m.priority.as_str(),
                        m.from_name,
                        m.from_relation.as_str(),
                        preview
                    );
                }
            }
            ExitCode::SUCCESS
        }
        Err(e) => print_send_err(json_out, "inbox_list_failed", &e.to_string()),
    }
}

enum SendOutcome {
    MossInbox {
        msg_id: String,
        from: String,
        bot_name: String,
    },
    RawImmediate {
        slot_id: String,
        slot_name: String,
    },
    SlotInbox {
        msg: SlotMessage,
        timed_out: bool,
    },
}

fn print_send_err(json_out: bool, code: &str, message: &str) -> ExitCode {
    if json_out {
        println!(
            "{}",
            json!({
                "ok": false,
                "error": code,
                "message": message,
            })
        );
    } else {
        eprintln!("cc-moss: {message}");
    }
    ExitCode::FAILURE
}

fn slot_display_name(slot: &Slot) -> String {
    slot.name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| slot.slot_id.clone())
}

fn is_agent_context(caller_slot: Option<&Slot>) -> bool {
    if caller_slot.is_some() {
        return true;
    }
    std::env::var(moss::ROLE_ENV)
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
        || std::env::var(SLOT_ID_ENV)
            .ok()
            .is_some_and(|v| !v.trim().is_empty())
        || std::env::var("CC_MOSS_SLOT")
            .ok()
            .is_some_and(|v| !v.trim().is_empty())
        || std::env::var("CC_MOSS_WORKER_CHANNEL")
            .ok()
            .is_some_and(|v| !v.trim().is_empty())
}

fn detect_caller_slot(slots: &[Slot]) -> Option<&Slot> {
    let probe = super::whoami::probe_current_process();
    if let Some((slot, _)) = super::whoami::resolve_self(slots, &probe, proc::is_alive) {
        return Some(slot);
    }
    if let Some(env_slot) = std::env::var(SLOT_ID_ENV)
        .or_else(|_| std::env::var("CC_MOSS_SLOT"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        return slots
            .iter()
            .find(|s| s.slot_id == env_slot || s.name.as_deref() == Some(env_slot.as_str()));
    }
    None
}

fn is_moss_target(target: &str, bot_name: &str, resolved_slot: Option<&Slot>) -> bool {
    let trimmed = target.trim();
    trimmed.eq_ignore_ascii_case(MOSS_ROOT_ID)
        || (!bot_name.trim().is_empty() && trimmed.eq_ignore_ascii_case(bot_name.trim()))
        || resolved_slot.is_some_and(Slot::is_moss)
}

fn execute_send(target: &str, text: &str, opts: &SendOptions) -> Result<SendOutcome> {
    let state_dir = store_dir::state_dir();
    let moss_home = moss::home_dir(&state_dir);
    let bot_name =
        super::web::api_overview_todos::resolve_bot_display_name(&state_dir, &moss_home, None);

    let registry = Registry::open(&store_dir::registry_path())?;
    let slots = registry.slots()?;
    let resolved_opt = super::resolve(&slots, target).ok();

    // Special handling for Moss (or its live persona name): ALWAYS route into Moss's
    // durable inbox, NEVER blind-paste into Moss's live tmux pane.
    if is_moss_target(target, &bot_name, resolved_opt) {
        let caller_slot = detect_caller_slot(&slots);
        let in_agent = is_agent_context(caller_slot);
        let now = now_ms();
        let msg_id = moss_inbox::new_id(now);

        let (from, kind, route_owner_dm) = if in_agent {
            let sender = opts
                .from_override
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case(FROM_YOU))
                .map(str::to_string)
                .or_else(|| caller_slot.map(slot_display_name))
                .or_else(|| {
                    std::env::var("CC_MOSS_SLOT")
                        .or_else(|_| std::env::var(SLOT_ID_ENV))
                        .ok()
                        .filter(|s| !s.trim().is_empty())
                })
                .unwrap_or_else(|| "agent".to_string());
            (
                format!("session:{sender}"),
                Some(moss_inbox::KIND_CALLBACK.to_string()),
                true,
            )
        } else if let Some(over) = opts
            .from_override
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case(FROM_YOU))
        {
            (
                format!("session:{over}"),
                Some(moss_inbox::KIND_CALLBACK.to_string()),
                true,
            )
        } else {
            (FROM_YOU.to_string(), None, false)
        };

        let body_text = if route_owner_dm
            && kind.as_deref() == Some(moss_inbox::KIND_CALLBACK)
            && !text.contains("[汇报口径：")
            && (text.chars().count() >= 240
                || text.lines().filter(|l| !l.trim().is_empty()).count() >= 5)
        {
            format!(
                "{text}\n\n[汇报口径：若需同步 Owner，Slack 正文 ≤3 句只讲结论与拍板项；多 PR/审查/盘点清单务必用 `cc-moss moss deliver` 发视觉简报卡]"
            )
        } else {
            text.to_string()
        };

        let msg = moss_inbox::Message {
            schema: 1,
            id: msg_id.clone(),
            at: rfc3339(now),
            from: from.clone(),
            text: body_text,
            kind,
            route_owner_dm,
            ..moss_inbox::Message::default()
        };
        moss_inbox::put(&moss_home, &msg)?;
        return Ok(SendOutcome::MossInbox {
            msg_id,
            from,
            bot_name,
        });
    }

    let slot = super::resolve(&slots, target)?;

    // Claude Code background jobs have no interactive host pane and cannot accept typing.
    if slot.resolved_host_handle().is_none() && super::attach::background_job(slot).is_some() {
        bail!(tr!(
            format!(
                "`{target}` runs in Claude Code's background; open it with `cc-moss attach {target}` and type there"
            ),
            format!(
                "`{target}` 在 Claude Code 后台运行，先用 `cc-moss attach {target}` 打开它，再在里面输入"
            )
        ));
    }

    // Legacy immediate escape hatch (`--raw-immediate`).
    if opts.raw_immediate {
        if crate::reconcile::slot_effective_status(slot) != Status::Running {
            bail!(tr!(
                format!(
                    "`{target}` is not running; bring it back first with `cc-moss restore {target}`"
                ),
                format!("`{target}` 现在没在运行，先用 `cc-moss restore {target}` 把它找回来")
            ));
        }
        send_to_slot(&state_dir, slot, text)?;
        return Ok(SendOutcome::RawImmediate {
            slot_id: slot.slot_id.clone(),
            slot_name: slot_display_name(slot),
        });
    }

    // Default reliable path: fail fast if target is closed or archived.
    if slot.is_archived() || crate::reconcile::slot_effective_status(slot) == Status::Closed {
        bail!("target_closed: session `{target}` is closed or archived");
    }

    let members = registry.team_members().unwrap_or_default();
    let links = registry.team_links().unwrap_or_default();
    let caller_slot = detect_caller_slot(&slots);
    let caller_is_moss = std::env::var(moss::ROLE_ENV).ok().as_deref() == Some(moss::ROLE)
        || caller_slot.is_some_and(Slot::is_moss);

    let (from_slot_id, from_name, from_relation) = if caller_is_moss {
        (
            Some(MOSS_ROOT_ID.to_string()),
            opts.from_override
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| bot_name.clone()),
            SenderRelation::Superior,
        )
    } else if let Some(caller) = caller_slot {
        let rel = resolve_relation(&members, &links, &caller.slot_id, &slot.slot_id);
        (
            Some(caller.slot_id.clone()),
            opts.from_override
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| slot_display_name(caller)),
            rel,
        )
    } else {
        (
            None,
            opts.from_override
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "owner".to_string()),
            SenderRelation::Owner,
        )
    };

    let msg = SlotMessage::new(
        slot.slot_id.clone(),
        from_slot_id,
        from_name,
        from_relation,
        SlotMessageKind::Chat,
        opts.priority,
        text,
    );
    let dedup_key = opts
        .dedup_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            auto_send_dedup_key(
                msg.from_slot_id.as_deref(),
                &msg.from_name,
                &msg.target_slot_id,
                msg.created_at_ms,
                text,
            )
        });
    let queued = slot_inbox::enqueue(&state_dir, msg.with_dedup_key(dedup_key))?;
    if moss_core::debug::should_record(moss_core::debug::DebugLevel::Info, "courier") {
        moss_core::debug::DebugEvent::builder(
            moss_core::debug::DebugLevel::Info,
            "courier",
            "enqueued",
        )
        .trace_id(queued.id.clone())
        .slot_id(slot.slot_id.clone())
        .decision("allow")
        .data(serde_json::json!({ "priority": opts.priority.as_str() }))
        .emit();
    }

    // Zero-latency fast path: deliver right away if target passes all 4 safety gates.
    let mut latest =
        slot_courier::try_deliver_one_now(&state_dir, slot, &queued.id, now_ms()).unwrap_or(queued);

    let mut timed_out = false;
    if let Some(wait_secs) = opts.wait_delivered_secs {
        let deadline = Instant::now() + Duration::from_secs(wait_secs);
        while latest.status.is_pending() {
            if Instant::now() >= deadline {
                timed_out = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
            if let Ok(Some(updated)) = slot_inbox::get_message(&state_dir, &latest.id) {
                latest = updated;
            }
            // Opportunistically try direct delivery if daemon is not running and slot freed up.
            if latest.status.is_pending() {
                if let Some(fresh_slot) = registry
                    .slots()
                    .ok()
                    .and_then(|list| list.into_iter().find(|s| s.slot_id == slot.slot_id))
                {
                    if let Ok(tried) = slot_courier::try_deliver_one_now(
                        &state_dir,
                        &fresh_slot,
                        &latest.id,
                        now_ms(),
                    ) {
                        latest = tried;
                    }
                }
            }
        }
    }

    Ok(SendOutcome::SlotInbox {
        msg: latest,
        timed_out,
    })
}

fn run_rename_immediate(name: &str, text: &str, new_name: &str) -> Result<()> {
    validate_rename_name(new_name)?;
    let registry = Registry::open(&store_dir::registry_path())?;
    let slots = registry.slots()?;
    let slot = super::resolve(&slots, name)?;
    if crate::reconcile::slot_effective_status(slot) != Status::Running {
        bail!(tr!(
            format!("`{name}` is not running; bring it back first with `cc-moss restore {name}`"),
            format!("`{name}` 现在没在运行，先用 `cc-moss restore {name}` 把它找回来")
        ));
    }
    if slot.resolved_host_handle().is_none() && super::attach::background_job(slot).is_some() {
        bail!(tr!(
            format!(
                "`{name}` runs in Claude Code's background; open it with `cc-moss attach {name}` and type there"
            ),
            format!("`{name}` 在 Claude Code 后台运行，先用 `cc-moss attach {name}` 打开它，再在里面输入")
        ));
    }
    send_to_slot(&store_dir::state_dir(), slot, text)?;

    // When renaming a session via `/rename <new>` (used by the macOS app and CLI),
    // immediately sync registry + tmux name so AGY (which fires no hook on `/rename`)
    // and Claude reflect the new name without waiting for the next reconcile tick.
    let mut confirmed = true;
    if slot.agent == "agy" {
        confirmed = false;
        if let Some(db) =
            moss_core::agent::agy::data_dir().map(|d| d.join("conversation_summaries.db"))
        {
            for _ in 0..8 {
                if moss_core::agent::agy::read_summary_by_id(&db, &slot.session_id)
                    .and_then(|s| s.title)
                    .as_deref()
                    == Some(new_name)
                {
                    confirmed = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    if confirmed {
        let cleaned = moss_core::naming::clean_name(new_name);
        if !cleaned.is_empty() && registry.set_name(&slot.slot_id, &cleaned).is_ok() {
            let mut renamed = slot.clone();
            renamed.name = Some(cleaned);
            let _ = super::hook::sync_tmux_name_of(&registry, &renamed);
        }
    }
    Ok(())
}

/// Validate a `/rename <new_name>` target using the same hardening rules as
/// `moss act name` (bounded length, no control or hidden Unicode chars, no
/// leading `-`).
fn validate_rename_name(new_name: &str) -> Result<()> {
    if new_name.chars().count() > 60
        || new_name.chars().any(char::is_control)
        || moss_core::naming::has_hidden_chars(new_name)
        || new_name.starts_with('-')
    {
        bail!(tr!(
            "invalid session name: must be at most 60 visible characters and not start with '-'",
            "会话名称无效：最多 60 个可见字符，且不能以 '-' 开头"
        ));
    }
    Ok(())
}

/// Validate text sent to a session pane: rejects control characters other than
/// newline and tab, strips trailing newlines, and requires non-empty content.
pub fn validate_text(text: &str) -> Result<&str> {
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        bail!(tr!(
            "the text holds control characters (such as Ctrl-C); they would act as keys, so nothing was sent",
            "文字里有控制字符（比如 Ctrl-C），它们会被当成按键，所以没有发送"
        ));
    }
    let text = text.trim_end_matches('\n');
    if text.trim().is_empty() {
        bail!(tr!("there is nothing to send", "没有要发送的内容"));
    }
    Ok(text)
}

/// Send validated text directly into a running slot's tmux pane.
pub fn send_to_slot(state_dir: &Path, slot: &Slot, text: &str) -> Result<()> {
    let text = validate_text(text)?;
    let Some(handle) = slot.resolved_host_handle() else {
        let label = slot.name.as_deref().unwrap_or(&slot.slot_id);
        bail!(tr!(
            format!(
                "`{label}` is not running in a managed terminal backend, so there is no way to type into it from here"
            ),
            format!("`{label}` 没有运行在受管终端后端里，没法从这里替你输入")
        ));
    };
    let backend = AnyHostBackend::for_handle(&handle, SEND_TIMEOUT)?;
    let agy_slash = slot.agent == "agy" && text.trim_start().starts_with('/');
    let buffer = format!("cc-moss-send-{}", std::process::id());
    let opts = if text.contains('\n') || agy_slash {
        // Bracketed paste avoids AGY's slash-command autocomplete popup eating
        // character-by-character `/rename ...` keystrokes.
        SendTextOptions {
            mode: SendTextMode::BracketedPaste,
            scratch_dir: Some(state_dir),
            buffer_name: Some(&buffer),
        }
    } else {
        SendTextOptions {
            mode: SendTextMode::Literal,
            scratch_dir: None,
            buffer_name: None,
        }
    };
    backend.send_text(&handle, text, &opts)?;
    // A moment for the input to take the text before Return.
    let settle_ms = if agy_slash { 150 } else { 60 };
    std::thread::sleep(Duration::from_millis(settle_ms));
    backend.send_key(&handle, "Enter")?;
    Ok(())
}

/// Deterministic 64-bit FNV-1a hash formatted as 16 lowercase hex chars.
/// Stable across processes and platforms (unlike `std::collections::hash_map::DefaultHasher`).
fn fnv1a_64_hex(s: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Bucketed 30-second deduplication key for accidental duplicate `cc-moss send`
/// invocations with identical sender, target, and text.
fn auto_send_dedup_key(
    from_slot_id: Option<&str>,
    from_name: &str,
    target_slot_id: &str,
    now_ms: i64,
    text: &str,
) -> String {
    let sender = from_slot_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(from_name);
    let bucket = now_ms.max(0) / 30_000;
    let short_hash = &fnv1a_64_hex(text)[..12];
    format!("send:{sender}:{target_slot_id}:{bucket}:{short_hash}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_moss_target_matches_literal_and_live_persona_name() {
        assert!(is_moss_target("moss", "BotA", None));
        assert!(is_moss_target("MOSS", "BotA", None));
        assert!(is_moss_target("bota", "BotA", None));
        assert!(!is_moss_target("worker-a", "BotA", None));
    }

    #[test]
    fn validate_text_rejects_control_chars_and_blank_strings() {
        assert!(validate_text("hello\nworld").is_ok());
        assert!(validate_text("   \n  ").is_err());
        assert!(validate_text("stop\x03now").is_err());
    }

    #[test]
    fn auto_send_dedup_key_buckets_by_30s_and_distinguishes_inputs() {
        let k1 = auto_send_dedup_key(Some("slot-from"), "alice", "slot-to", 60_000, "run tests");
        let k2 = auto_send_dedup_key(Some("slot-from"), "alice", "slot-to", 89_999, "run tests");
        let k_next_bucket =
            auto_send_dedup_key(Some("slot-from"), "alice", "slot-to", 90_000, "run tests");
        let k_diff_text =
            auto_send_dedup_key(Some("slot-from"), "alice", "slot-to", 60_000, "run clippy");
        let k_owner = auto_send_dedup_key(None, "owner", "slot-to", 60_000, "run tests");

        assert_eq!(k1, k2);
        assert!(k1.starts_with("send:slot-from:slot-to:2:"));
        assert_ne!(k1, k_next_bucket);
        assert_ne!(k1, k_diff_text);
        assert!(k_owner.starts_with("send:owner:slot-to:2:"));
        assert_ne!(k1, k_owner);
    }
}
