//! The checkup (体检, T2.4): `cc-moss doctor --sessions --json` gives Moss
//! the facts about every session and about the install, never a verdict;
//! what cannot be told is `"unknown"`, never "broken". And the daily
//! checkup: the daemon asks Moss for one, the same as the panel's button,
//! the first time the user opens the panel each day.

use std::collections::HashMap;
use std::io;
use std::path::Path;

use anyhow::{Context, Result};
use moss_core::registry::Registry;
use moss_core::slot::{now_ms, Slot, Status};
use moss_core::tmux::Socket;
use moss_core::{naming, store_dir};
use serde_json::{json, Value};

/// A fact that may not be knowable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fact {
    Yes,
    No,
    Unknown,
}

impl Fact {
    fn json(self) -> Value {
        match self {
            Fact::Yes => json!(true),
            Fact::No => json!(false),
            Fact::Unknown => json!("unknown"),
        }
    }
}

/// Whether a folder is there, from what `stat` said: only "no such file"
/// is gone; anything else (no permission, a timeout) is unknown.
pub fn folder_fact(stat: &io::Result<std::fs::Metadata>) -> Fact {
    match stat {
        Ok(m) if m.is_dir() => Fact::Yes,
        Ok(_) => Fact::No,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Fact::No,
        Err(_) => Fact::Unknown,
    }
}

/// A name that is no name: none at all, or the session id's first letters.
pub fn auto_named(slot: &Slot) -> bool {
    match slot.name.as_deref().map(str::trim) {
        None | Some("") => true,
        Some(name) => {
            naming::looks_like_id(name)
                || (name.len() >= 6
                    && name.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
                    && slot.session_id.starts_with(name))
        }
    }
}

/// tmux sessions by id on one server, or `None` when tmux did not answer.
pub type TmuxNames = Option<HashMap<String, String>>;

/// Whether a session's tmux name is its name (`<prefix>_<name>`, or that
/// with a `-2` style suffix). `None` (shown as null) when it is not in
/// tmux or has no name to match; unknown when tmux did not say.
pub fn tmux_fact(slot: &Slot, prefix: Option<&str>, live: &TmuxNames) -> Option<Fact> {
    let loc = slot.tmux.as_ref()?;
    let name = slot.name.as_deref().filter(|n| !n.is_empty())?;
    let id = loc.session_id.as_deref()?;
    let Some(live) = live else {
        return Some(Fact::Unknown);
    };
    let Some(actual) = live.get(id) else {
        return Some(Fact::Unknown);
    };
    let want = naming::session_name(prefix, name);
    let suffixed = actual
        .strip_prefix(&want)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    Some(if *actual == want || suffixed {
        Fact::Yes
    } else {
        Fact::No
    })
}

/// Per slot id: the corrected name of a named session that is not
/// standard, and a name for one without (from its folder), each unique
/// among the names there are.
pub fn name_facts(slots: &[&Slot]) -> HashMap<String, (Option<String>, Option<String>)> {
    let mut taken: Vec<String> = slots.iter().filter_map(|s| s.name.clone()).collect();
    let mut out = HashMap::new();
    for s in slots {
        let (fix, suggestion) = if auto_named(s) {
            let want = naming::short_name(&s.cwd);
            (None, Some(naming::unique(&want, &taken, None)))
        } else {
            let fix = s
                .name
                .as_deref()
                .and_then(naming::standard_name)
                .map(|want| naming::unique(&want, &taken, s.name.as_deref()));
            (fix, None)
        };
        if let Some(n) = fix.as_ref().or(suggestion.as_ref()) {
            taken.push(n.clone());
        }
        out.insert(s.slot_id.clone(), (fix, suggestion));
    }
    out
}

/// The facts about one session.
#[cfg_attr(not(test), allow(dead_code))]
pub fn session_facts(
    slot: &Slot,
    status: Status,
    now_ms: i64,
    folder: Fact,
    tmux_matches: Option<Fact>,
    names: (Option<String>, Option<String>),
) -> Value {
    session_facts_with_binary(slot, status, now_ms, folder, tmux_matches, names, None)
}

/// The facts about one session, optionally enriched with its live runtime
/// executable state (`current` | `outdated` | `unlinked` | `unknown`).
pub fn session_facts_with_binary(
    slot: &Slot,
    status: Status,
    now_ms: i64,
    folder: Fact,
    tmux_matches: Option<Fact>,
    names: (Option<String>, Option<String>),
    binary_state: Option<moss_core::stale_binary::BinaryState>,
) -> Value {
    let secs = |since: i64| ((now_ms - since).max(0)) / 1000;
    let dropped = (status == Status::Interrupted)
        .then(|| secs(slot.ended_at_ms.unwrap_or(slot.last_active_at_ms)));
    let idle = (status == Status::Running && !slot.busy && slot.attention.is_none())
        .then(|| secs(slot.last_active_at_ms));
    json!({
        "slot_id": slot.slot_id,
        "agent": slot.agent,
        "session_id": slot.session_id,
        "name": slot.name,
        "folder": slot.cwd,
        "status": status.as_str(),
        "auto_named": auto_named(slot),
        "folder_exists": folder.json(),
        "dropped_for_secs": dropped,
        "idle_for_secs": idle,
        "working": status == Status::Running && slot.busy,
        "waiting_on_you": slot.attention.as_deref().filter(|_| status == Status::Running),
        "tmux_name_matches": tmux_matches.map(Fact::json),
        "name_fix": names.0,
        "name_suggestion": names.1,
        "binary_state": binary_state.map(moss_core::stale_binary::BinaryState::as_str),
    })
}

pub(super) fn live_names(socket: &str) -> TmuxNames {
    moss_core::tmux::Tmux::with_timeout(
        Socket::Path(socket.to_string()),
        std::time::Duration::from_secs(3),
    )
    .sessions_checked()
}

/// The machine's prefix in tmux names, when the config uses one.
pub(super) fn prefix() -> Option<String> {
    moss_core::config::Config::load()
        .map(|c| c.naming.host_prefix)
        .unwrap_or(true)
        .then(|| naming::cached_host_prefix(&store_dir::state_dir()))
        .flatten()
}

/// `cc-moss doctor --sessions --json`.
pub fn print_sessions_json() -> Result<()> {
    // Moss reads the daemon's snapshot in its home: its sandbox keeps it
    // out of the registry.
    if std::env::var(moss_core::moss::ROLE_ENV).as_deref() == Ok(moss_core::moss::ROLE) {
        let path = moss_core::moss::home_dir(&super::daemon::state()).join(FACTS);
        let text = std::fs::read_to_string(&path).with_context(|| {
            format!(
                "{} is not there yet; the daemon writes it within a minute",
                path.display()
            )
        })?;
        println!("{}", text.trim_end());
        return Ok(());
    }
    println!("{}", serde_json::to_string_pretty(&report()?)?);
    Ok(())
}

/// `<home>/facts.json`: the daemon's copy of these facts for Moss.
pub const FACTS: &str = "facts.json";

pub fn report() -> Result<Value> {
    let now = now_ms();
    let path = store_dir::registry_path();
    let slots = if path.exists() {
        Registry::open(&path)?.slots()?
    } else {
        Vec::new()
    };
    let prefix = prefix();
    let expected_bins = super::runtime_binaries::ExpectedBinaries::detect();
    let runtime_bins = super::runtime_binaries::scan_slots_and_tmux(&slots, &expected_bins);
    let bin_by_slot: HashMap<&str, moss_core::stale_binary::BinaryState> = runtime_bins
        .sessions
        .iter()
        .map(|s| (s.slot_id.as_str(), s.state))
        .collect();
    let mut servers: HashMap<String, TmuxNames> = HashMap::new();
    let mut sessions = Vec::new();
    let open: Vec<(&Slot, Status)> = slots
        .iter()
        .filter(|s| !s.is_moss() && !s.is_archived())
        .map(|s| (s, s.effective_status(moss_core::proc::is_alive)))
        .filter(|(_, st)| *st != Status::Closed)
        .collect();
    let names = name_facts(&open.iter().map(|(s, _)| *s).collect::<Vec<_>>());
    for (slot, status) in open {
        let folder = folder_fact(&std::fs::metadata(&slot.cwd));
        let live = slot.tmux.as_ref().map(|loc| {
            servers
                .entry(loc.socket.clone())
                .or_insert_with(|| live_names(&loc.socket))
                .clone()
        });
        let tmux = match (status, live) {
            (Status::Running, Some(live)) => tmux_fact(slot, prefix.as_deref(), &live),
            _ => None,
        };
        let named = names.get(&slot.slot_id).cloned().unwrap_or_default();
        let binary_state = (status == Status::Running)
            .then(|| bin_by_slot.get(slot.slot_id.as_str()).copied())
            .flatten();
        sessions.push(session_facts_with_binary(
            slot,
            status,
            now,
            folder,
            tmux,
            named,
            binary_state,
        ));
    }
    Ok(json!({
        "schema": 1,
        "sessions": sessions,
        "archived": archived_facts(&slots, now),
        "install": install_facts(),
        "runtime_binaries": runtime_bins,
    }))
}

/// The archive, apart from the open sessions: how many, which (name and
/// id), how many went in the last day on their own, and after how many
/// idle days they do.
pub fn archived_facts(slots: &[Slot], now_ms: i64) -> Value {
    let archived: Vec<&Slot> = slots
        .iter()
        .filter(|s| s.is_archived() && !s.is_moss())
        .collect();
    let day_ago = now_ms - 24 * 60 * 60 * 1000;
    let days = moss_core::config::Config::load()
        .map(|c| c.sessions.archive_after_days)
        .unwrap_or(moss_core::archive::DEFAULT_AFTER_DAYS);
    json!({
        "count": archived.len(),
        "archived_last_day": archived
            .iter()
            .filter(|s| s.archived_at_ms.is_some_and(|at| at >= day_ago))
            .count(),
        "archive_after_days": days,
        "sessions": archived
            .iter()
            .map(|s| json!({ "name": s.name, "session_id": s.session_id }))
            .collect::<Vec<_>>(),
    })
}

/// Whether the hooks and the alias links are in place.
fn install_facts() -> Value {
    let hooks = match super::setup::hook_status() {
        Ok(super::setup::HookStatus::Current) => Fact::Yes,
        Ok(_) => Fact::No,
        Err(_) => Fact::Unknown,
    };
    let links = match (
        super::alias::Place::detect(),
        moss_core::config::Config::load(),
    ) {
        (Ok(place), Ok(config)) => {
            let rows = super::alias::rows(&place, &config, false);
            if rows
                .iter()
                .any(|r| matches!(r.status(), "missing" | "broken" | "stale"))
            {
                Fact::No
            } else {
                Fact::Yes
            }
        }
        _ => Fact::Unknown,
    };
    let agy_installed = super::launch::agy_bin().is_ok();
    let agy_hooks = if agy_installed {
        match super::setup::agy_hook_status() {
            Ok(super::setup::HookStatus::Current) => Fact::Yes.json(),
            Ok(_) => Fact::No.json(),
            Err(_) => Fact::Unknown.json(),
        }
    } else {
        Value::Null
    };
    json!({
        "hooks": hooks.json(),
        "agy_installed": agy_installed,
        "agy_hooks": agy_hooks,
        "alias_links": links.json(),
    })
}

// ---------------------------------------------------------------- daily

/// What the panel's 体检 button sends, word for word.
pub fn request(zh: bool) -> &'static str {
    if zh {
        "体检一下：能修的直接修，修完给我一段简短的体检简报；要我定的给我选项。"
    } else {
        "Give my sessions a checkup: fix what you can, then a short brief; give me options for what I need to decide."
    }
}

/// The daily checkup's request: the button's, and with the brief switched
/// off, a note to keep it quiet unless something needs a decision.
pub fn daily_request(zh: bool, brief: bool) -> String {
    let base = request(zh);
    if brief {
        return base.to_string();
    }
    if zh {
        format!("{base}（这是每天的例行体检：简报加上 [[silent]]，除非有要我定的事。）")
    } else {
        format!(
            "{base} (This is the daily checkup: mark the brief [[silent]] unless something needs my decision.)"
        )
    }
}

/// Whether the panel was opened today (local date): the app touches
/// `<state>/desktop/panel-opened` whenever it opens.
pub fn panel_opened_today(state: &Path) -> bool {
    let mark = state.join("desktop/panel-opened");
    let Some(at) = std::fs::symlink_metadata(mark)
        .ok()
        .filter(|m| m.file_type().is_file())
        .and_then(|m| m.modified().ok())
    else {
        return false;
    };
    let secs = at
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs()) as libc::time_t;
    local_date(secs) == today()
}

/// A moment's local date, `YYYY-MM-DD`.
fn local_date(secs: libc::time_t) -> String {
    // SAFETY: localtime_r with a valid out-pointer.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&secs, &mut tm);
        tm
    };
    format!(
        "{:04}-{:02}-{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday
    )
}

/// `3 天`, `5 hours`: a span short enough for a table.
fn span(secs: i64, zh: bool) -> String {
    let (n, en, cn) = match secs {
        s if s >= 86_400 => (s / 86_400, "day", "天"),
        s if s >= 3600 => (s / 3600, "hour", "小时"),
        s => ((s / 60).max(1), "minute", "分钟"),
    };
    if zh {
        format!("{n} {cn}")
    } else {
        format!("{n} {en}{}", if n == 1 { "" } else { "s" })
    }
}

/// The facts as a short table for people: name, state, and what stands
/// out. Unknown facts say nothing.
pub fn table(facts: &Value, zh: bool) -> String {
    let empty = Vec::new();
    let sessions = facts["sessions"].as_array().unwrap_or(&empty);
    if sessions.is_empty() {
        return if zh {
            "没有会话。\n"
        } else {
            "No sessions.\n"
        }
        .to_string();
    }
    let mut out = String::new();
    for s in sessions {
        let name = s["name"].as_str().map(String::from).unwrap_or_else(|| {
            s["session_id"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(8)
                .collect()
        });
        let state = match (s["status"].as_str(), zh) {
            (Some("interrupted"), true) => "断了",
            (Some("interrupted"), false) => "stopped",
            (_, true) => "运行中",
            (_, false) => "running",
        };
        let mut notes: Vec<String> = Vec::new();
        if s["auto_named"] == true {
            notes.push(if zh { "没名字" } else { "no name" }.into());
        }
        if s["folder_exists"] == false {
            notes.push(
                if zh {
                    "文件夹已不在"
                } else {
                    "folder is gone"
                }
                .into(),
            );
        }
        if let Some(secs) = s["dropped_for_secs"].as_i64() {
            let d = span(secs, zh);
            notes.push(if zh {
                format!("断了 {d}")
            } else {
                format!("stopped {d} ago")
            });
        }
        if let Some(secs) = s["idle_for_secs"].as_i64().filter(|s| *s >= 86_400) {
            let d = span(secs, zh);
            notes.push(if zh {
                format!("闲了 {d}")
            } else {
                format!("idle {d}")
            });
        }
        if let Some(why) = s["waiting_on_you"].as_str() {
            let why_zh = match why {
                "permission" => "权限",
                "question" => "提问",
                _ => "等输入",
            };
            notes.push(if zh {
                format!("在等你（{why_zh}）")
            } else {
                format!("waiting for you ({why})")
            });
        }
        if s["tmux_name_matches"] == false {
            notes.push(
                if zh {
                    "tmux 名对不上"
                } else {
                    "tmux name differs"
                }
                .into(),
            );
        }
        out.push_str(&format!(
            "{}  {}  {}\n",
            super::pad(&name, 24),
            super::pad(state, 8),
            notes.join(if zh { "；" } else { "; " })
        ));
    }
    if let Some(n) = facts["archived"]["count"].as_u64().filter(|n| *n > 0) {
        out.push_str(&if zh {
            format!("另有 {n} 个归档的会话（cc-moss ls --archived）\n")
        } else {
            format!("Plus {n} archived (cc-moss ls --archived)\n")
        });
    }
    out
}

/// `cc-moss doctor --sessions`: the table.
pub fn print_sessions_table() -> Result<()> {
    let facts = if std::env::var(moss_core::moss::ROLE_ENV).as_deref() == Ok(moss_core::moss::ROLE)
    {
        let path = moss_core::moss::home_dir(&super::daemon::state()).join(FACTS);
        serde_json::from_str(&std::fs::read_to_string(&path).with_context(|| {
            format!(
                "{} is not there yet; the daemon writes it within a minute",
                path.display()
            )
        })?)?
    } else {
        report()?
    };
    print!(
        "{}",
        table(&facts, crate::i18n::lang() == crate::i18n::Lang::Zh)
    );
    Ok(())
}

/// Whether the daily checkup is due: switched on, the desktop is there,
/// and none was sent on `today` (a local date).
pub fn daily_due(enabled: bool, desktop: bool, last: Option<&str>, today: &str) -> bool {
    enabled && desktop && last != Some(today)
}

/// `<state>/daemon/moss-checkup.txt`: the local date of the last daily
/// checkup.
pub fn daily_path(state: &Path) -> std::path::PathBuf {
    moss_core::daemon::Paths::new(state)
        .dir
        .join("moss-checkup.txt")
}

/// Today's local date, `YYYY-MM-DD`.
pub fn today() -> String {
    // SAFETY: time(NULL) and localtime_r with a valid out-pointer.
    let tm = unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        tm
    };
    format!(
        "{:04}-{:02}-{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use moss_core::event::TmuxLoc;

    fn slot(name: Option<&str>) -> Slot {
        Slot {
            slot_id: "s1".into(),
            agent: "claude".into(),
            session_id: "0123abcd-4567".into(),
            session_ids: vec![],
            name: name.map(String::from),
            cwd: "/work/api".into(),
            pid: Some(1),
            pid_start: None,
            tmux: Some(TmuxLoc {
                socket: "/tmp/s".into(),
                session_id: Some("$1".into()),
                session_name: None,
                pane_id: "%1".into(),
            }),
            status: Status::Running,
            end_reason: None,
            notes: Default::default(),
            launch_args: vec![],
            transcript_path: None,
            busy: false,
            attention: None,
            last_prompt: None,
            restore_started_at_ms: None,
            role: None,
            created_at_ms: 0,
            last_active_at_ms: 1_000,
            ended_at_ms: None,
            archived_at_ms: None,
            archived_by: None,
            provider_started: None,
            provider_seen_keys: None,
            osc_state: None,
            osc_updated_at_ms: None,
            backend: moss_core::host::BackendKind::Tmux,
            host_handle: None,
            context_usage: None,
            stop_notify_muted: false,
        }
    }

    #[test]
    fn checkup_facts() {
        let now = 3 * 86_400_000 + 1_000;
        // Open, idle three days, named, in its tmux under its name.
        let s = slot(Some("api"));
        let live: TmuxNames = Some([("$1".to_string(), "host_api-2".to_string())].into());
        let f = session_facts(
            &s,
            Status::Running,
            now,
            Fact::Yes,
            tmux_fact(&s, Some("host"), &live),
            (None, None),
        );
        assert_eq!(f["auto_named"], false);
        assert_eq!(f["idle_for_secs"], 3 * 86_400);
        assert_eq!(f["dropped_for_secs"], Value::Null);
        assert_eq!(f["tmux_name_matches"], true);
        assert_eq!(f["folder_exists"], true);
        // Renamed in tmux by hand: a mismatch.
        let other: TmuxNames = Some([("$1".to_string(), "scratch".to_string())].into());
        assert_eq!(tmux_fact(&s, Some("host"), &other), Some(Fact::No));
        // Nameless, or named after its id: auto-named.
        assert!(auto_named(&slot(None)));
        assert!(auto_named(&slot(Some("0123abcd"))));
        assert!(!auto_named(&slot(Some("deadbeef-notes"))));
        // Dropped two days ago, folder gone.
        let mut d = slot(Some("old"));
        d.ended_at_ms = Some(now - 2 * 86_400_000);
        let f = session_facts(&d, Status::Interrupted, now, Fact::No, None, (None, None));
        assert_eq!(f["dropped_for_secs"], 2 * 86_400);
        assert_eq!(f["idle_for_secs"], Value::Null);
        assert_eq!(f["folder_exists"], false);
        assert_eq!(f["tmux_name_matches"], Value::Null);
        // Waiting on you is not idle.
        let mut w = slot(Some("web"));
        w.attention = Some("permission".into());
        let f = session_facts(&w, Status::Running, now, Fact::Yes, None, (None, None));
        assert_eq!(f["waiting_on_you"], "permission");
        assert_eq!(f["idle_for_secs"], Value::Null);
        let missing = std::fs::metadata("/nonexistent/cc-moss/checkup");
        assert_eq!(folder_fact(&missing), Fact::No);
    }

    #[test]
    fn checkup_names() {
        let mut nameless = slot(None);
        nameless.cwd = "/work/webshop".into();
        let mut id_named = slot(Some("0123abcd"));
        id_named.slot_id = "s2".into();
        id_named.cwd = "/r/.claude/worktrees/97-t7.1".into();
        let mut taken = slot(Some("webshop"));
        taken.slot_id = "s3".into();
        let mut spaced = slot(Some("接口 评审 v1.2"));
        spaced.slot_id = "s4".into();
        let mut fine = slot(Some("接口评审"));
        fine.slot_id = "s5".into();
        let mut twin = slot(None);
        twin.slot_id = "s6".into();
        twin.cwd = "/elsewhere/webshop".into();
        let all = [nameless, id_named, taken, spaced, fine, twin];
        let refs: Vec<&Slot> = all.iter().collect();
        let names = name_facts(&refs);
        let get = |id: &str| names.get(id).cloned().unwrap();
        // Unnamed: from the folder, unique among the names there are.
        assert_eq!(get("s1"), (None, Some("webshop-2".to_string())));
        assert_eq!(get("s6"), (None, Some("webshop-3".to_string())));
        assert_eq!(get("s2"), (None, Some("97-t7-1".to_string())));
        // Named but not standard: corrected.
        assert_eq!(get("s4"), (Some("接口-评审-v1-2".to_string()), None));
        // Standard: nothing to do.
        assert_eq!(get("s5"), (None, None));
        assert_eq!(get("s3"), (None, None));
    }

    #[test]
    fn checkup_unknown_is_not_broken() {
        // A folder cc-moss may not look into.
        let denied: io::Result<std::fs::Metadata> =
            Err(io::Error::from(io::ErrorKind::PermissionDenied));
        assert_eq!(folder_fact(&denied), Fact::Unknown);
        let f = session_facts(
            &slot(Some("api")),
            Status::Running,
            5_000,
            Fact::Unknown,
            None,
            (None, None),
        );
        assert_eq!(f["folder_exists"], "unknown");
        // tmux that does not answer, or a session it does not list.
        let s = slot(Some("api"));
        assert_eq!(tmux_fact(&s, None, &None), Some(Fact::Unknown));
        assert_eq!(
            tmux_fact(&s, None, &Some(HashMap::new())),
            Some(Fact::Unknown)
        );
        // A process cc-moss cannot check counts as running, not dropped.
        let mut s = slot(Some("api"));
        s.pid = Some(424_242);
        let status = s.effective_status_since(|_, _| true, None);
        assert_eq!(status, Status::Running);
    }

    #[test]
    fn daily_checkup_once_a_day() {
        assert!(daily_due(true, true, None, "2026-10-19"));
        assert!(!daily_due(true, true, Some("2026-10-19"), "2026-10-19"));
        assert!(daily_due(true, true, Some("2026-10-18"), "2026-10-19"));
        // Only once the desktop is there.
        assert!(!daily_due(true, false, Some("2026-10-18"), "2026-10-19"));
        // The same words as the button.
        assert_eq!(daily_request(true, true), request(true));
        assert_eq!(daily_request(false, true), request(false));
    }

    #[test]
    fn daily_checkup_follows_the_panel_opening_today() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        assert!(!panel_opened_today(state), "never opened");
        let mark = state.join("desktop/panel-opened");
        std::fs::create_dir_all(mark.parent().unwrap()).unwrap();
        std::fs::write(&mark, "").unwrap();
        assert!(panel_opened_today(state));
        // Opened yesterday only.
        let yesterday = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 86_400);
        std::fs::File::options()
            .write(true)
            .open(&mark)
            .unwrap()
            .set_modified(yesterday)
            .unwrap();
        assert!(!panel_opened_today(state));
    }

    #[test]
    fn sessions_read_as_a_short_table() {
        let facts = json!({"schema": 1, "sessions": [
            {"name": null, "session_id": "0837a145-0000", "status": "running", "auto_named": true,
             "folder_exists": true, "idle_for_secs": 3 * 86_400, "dropped_for_secs": null,
             "waiting_on_you": null, "tmux_name_matches": "unknown"},
            {"name": "api", "session_id": "a1", "status": "interrupted", "auto_named": false,
             "folder_exists": false, "idle_for_secs": null, "dropped_for_secs": 3 * 86_400 + 60,
             "waiting_on_you": null, "tmux_name_matches": null},
            {"name": "web", "session_id": "b2", "status": "running", "auto_named": false,
             "folder_exists": true, "idle_for_secs": null, "dropped_for_secs": null,
             "waiting_on_you": "permission", "tmux_name_matches": false}
        ]});
        let text = table(&facts, true);
        assert!(
            text.contains("0837a145") && text.contains("没名字") && text.contains("闲了 3 天"),
            "{text}"
        );
        assert!(
            text.contains("api") && text.contains("断了 3 天") && text.contains("文件夹已不在"),
            "{text}"
        );
        assert!(
            text.contains("在等你（权限）") && text.contains("tmux 名对不上"),
            "{text}"
        );
        assert!(
            !text.contains("unknown"),
            "unknown is not shown as a problem: {text}"
        );
        let en = table(&facts, false);
        assert!(
            en.contains("no name")
                && en.contains("stopped 3 days")
                && en.contains("folder is gone"),
            "{en}"
        );
    }

    #[test]
    fn daily_checkup_off() {
        assert!(!daily_due(false, true, None, "2026-10-19"));
    }

    #[test]
    fn daily_brief_off_is_silent_unless_asking() {
        let zh = daily_request(true, false);
        assert!(zh.starts_with(request(true)));
        assert!(
            zh.contains("[[silent]]") && zh.contains("除非有要我定的事"),
            "{zh}"
        );
        let en = daily_request(false, false);
        assert!(
            en.contains("[[silent]] unless something needs my decision"),
            "{en}"
        );
    }
}
