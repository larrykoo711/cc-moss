//! Slack App Home (`views.publish`) per-user Block Kit renderer & interactive parser.
//!
//! Security & privacy invariants:
//! - App Home views in Slack are strictly per-`user_id`; there is no global shared view.
//! - Only the bound `owner_user_id` receives [`render_owner_home_view`] with local session
//!   and Kanban board summaries.
//! - Non-Owner workspace members ALWAYS receive [`render_non_owner_home_view`] (public
//!   collaboration card with zero local paths, counts, sessions, or tasks).
//! - All Home button and modal actions are parsed fail-closed and authorized strictly to
//!   `owner_user_id` by the caller before mutating state or dispatching to Moss.

use serde_json::{json, Value};

use crate::slack::policy::sanitize_outbound;

pub const HOME_ACTION_REFRESH: &str = "moss_home:refresh";
pub const HOME_ACTION_NEW_TODO: &str = "moss_home:new_todo";
pub const HOME_ACTION_BRIEF: &str = "moss_home:brief";
pub const HOME_ACTION_INSPECT_PREFIX: &str = "moss_home:inspect:";
pub const HOME_ACTION_TODO_DONE_PREFIX: &str = "moss_home:todo_done:";
pub const HOME_ACTION_TODO_DOING_PREFIX: &str = "moss_home:todo_doing:";
pub const HOME_MODAL_NEW_TODO_CALLBACK: &str = "moss_home_new_todo";
pub const HOME_MODAL_PROMPT_BLOCK_ID: &str = "moss_home_todo_prompt_block";
pub const HOME_MODAL_PROMPT_ACTION_ID: &str = "moss_home_todo_prompt_input";

/// Maximum focused sessions rendered in the mobile-friendly App Home view.
pub const MAX_HOME_SESSIONS: usize = 8;
/// Maximum Kanban tasks rendered in the mobile-friendly App Home view.
pub const MAX_HOME_TODOS: usize = 8;
/// Slack hard cap on blocks in a Home view.
pub const MAX_HOME_BLOCKS: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeSessionRow {
    pub slot_id: String,
    pub name: String,
    pub team_group: Option<String>,
    pub status: String,
    pub busy: bool,
    pub attention: Option<String>,
    pub enrolled: bool,
    pub cron_count: u32,
    pub background_count: u32,
    pub subagent_count: u32,
    pub last_active_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeTodoRow {
    pub id: String,
    pub title: String,
    pub priority: String,
    pub column: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerHomeSnapshot {
    pub bot_name: String,
    pub mode_label: String,
    pub moss_running: bool,
    pub updated_at: String,
    pub active_count: usize,
    pub running_count: usize,
    pub busy_count: usize,
    pub needs_you_count: usize,
    pub managed_count: usize,
    pub unmanaged_count: usize,
    pub cron_total: u32,
    pub background_total: u32,
    pub focused_sessions: Vec<HomeSessionRow>,
    pub doing_count: usize,
    pub review_count: usize,
    pub backlog_count: usize,
    pub todos: Vec<HomeTodoRow>,
    pub zh: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HomeInteraction {
    Refresh {
        user_id: String,
    },
    OpenNewTodoModal {
        user_id: String,
        trigger_id: String,
    },
    RequestBrief {
        user_id: String,
    },
    InspectSession {
        user_id: String,
        slot_id: String,
    },
    TodoMove {
        user_id: String,
        todo_id: String,
        target_column: String,
    },
    SubmitNewTodo {
        user_id: String,
        prompt: String,
    },
}

fn clean_inline(raw: &str, max_chars: usize) -> String {
    let safe = sanitize_outbound(raw)
        .replace(['\r', '\n'], " ")
        .replace('*', "＊")
        .replace('`', "'");
    let trimmed = safe.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let head: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

/// Render the public, zero-leak Home Tab view shown to any non-Owner workspace member.
pub fn render_non_owner_home_view(bot_name: &str, zh: bool) -> Value {
    let name = clean_inline(bot_name, 40);
    let display = if name.is_empty() {
        "Moss".to_string()
    } else {
        name
    };
    let (header, intro, footer) = if zh {
        (
            format!("👋 {display} · 群组协作助手"),
            format!(
                "我是 *{display}*。本机控制台、看板与私信对话仅对绑定的 Owner 开放。\n\
                 需要一起协作时，欢迎直接在授权群组里 `@{display}` 叫我即可。"
            ),
            "隐私边界：仅在授权群组内响应，不对外展示任何本机工作状态。",
        )
    } else {
        (
            format!("👋 {display} · Team Collaboration Assistant"),
            format!(
                "I'm *{display}*. The personal dashboard, Kanban board, and DMs are restricted to the bound Owner.\n\
                 To collaborate together, just mention `@{display}` inside an authorized channel."
            ),
            "Privacy boundary: channel-scoped collaboration only; no local machine state is exposed here.",
        )
    };

    json!({
        "type": "home",
        "blocks": [
            {
                "type": "header",
                "text": {
                    "type": "plain_text",
                    "text": header,
                    "emoji": true
                }
            },
            {
                "type": "section",
                "text": {
                    "type": "mrkdwn",
                    "text": intro
                }
            },
            { "type": "divider" },
            {
                "type": "context",
                "elements": [
                    {
                        "type": "mrkdwn",
                        "text": footer
                    }
                ]
            }
        ]
    })
}

/// Render the Owner-only Pocket Console App Home view (KPIs + focused sessions + Kanban + actions).
pub fn render_owner_home_view(snap: &OwnerHomeSnapshot) -> Value {
    let zh = snap.zh;
    let name = clean_inline(&snap.bot_name, 36);
    let display = if name.is_empty() {
        "Moss".to_string()
    } else {
        name
    };
    let mut blocks: Vec<Value> = Vec::new();

    // 1. Header + live status context
    let header_text = if zh {
        format!("🏠 {display} · 随身控制台")
    } else {
        format!("🏠 {display} · Pocket Console")
    };
    blocks.push(json!({
        "type": "header",
        "text": {
            "type": "plain_text",
            "text": header_text,
            "emoji": true
        }
    }));

    let online_badge = match (snap.moss_running, zh) {
        (true, true) => "🟢 在线",
        (false, true) => "⚪ 未运行",
        (true, false) => "🟢 Online",
        (false, false) => "⚪ Offline",
    };
    let status_ctx = if zh {
        format!(
            "{online_badge} · {} · 更新于 `{}`",
            clean_inline(&snap.mode_label, 32),
            clean_inline(&snap.updated_at, 32)
        )
    } else {
        format!(
            "{online_badge} · {} · Updated `{}`",
            clean_inline(&snap.mode_label, 32),
            clean_inline(&snap.updated_at, 32)
        )
    };
    blocks.push(json!({
        "type": "context",
        "elements": [{ "type": "mrkdwn", "text": status_ctx }]
    }));

    // 2. Top quick action strip
    blocks.push(json!({
        "type": "actions",
        "elements": [
            {
                "type": "button",
                "style": "primary",
                "action_id": HOME_ACTION_NEW_TODO,
                "text": {
                    "type": "plain_text",
                    "text": if zh { "＋ 新建任务" } else { "+ New Task" },
                    "emoji": true
                },
                "value": "open"
            },
            {
                "type": "button",
                "action_id": HOME_ACTION_BRIEF,
                "text": {
                    "type": "plain_text",
                    "text": if zh { "📋 发一份简报" } else { "📋 Send Brief" },
                    "emoji": true
                },
                "value": "brief"
            },
            {
                "type": "button",
                "action_id": HOME_ACTION_REFRESH,
                "text": {
                    "type": "plain_text",
                    "text": if zh { "🔄 刷新" } else { "🔄 Refresh" },
                    "emoji": true
                },
                "value": "refresh"
            }
        ]
    }));

    // 3. 2x2 KPI Summary
    let kpi_fields = if zh {
        vec![
            json!({
                "type": "mrkdwn",
                "text": format!("*活跃会话（近3天）*\n`{}` 个（运行 `{}` · 忙碌 `{}`）", snap.active_count, snap.running_count, snap.busy_count)
            }),
            json!({
                "type": "mrkdwn",
                "text": format!("*待你确认*\n{}", if snap.needs_you_count > 0 { format!("🔴 `{}` 个卡点待处理", snap.needs_you_count) } else { "✅ 无阻塞".to_string() })
            }),
            json!({
                "type": "mrkdwn",
                "text": format!("*组织编队*\n已入编 `{}` · 游离 `{}`", snap.managed_count, snap.unmanaged_count)
            }),
            json!({
                "type": "mrkdwn",
                "text": format!("*定时 / 后台任务*\n⏱ `{}` 定时 · ⚡ `{}` 后台", snap.cron_total, snap.background_total)
            }),
        ]
    } else {
        vec![
            json!({
                "type": "mrkdwn",
                "text": format!("*Active Sessions (3d)*\n`{}` (running `{}` · busy `{}`)", snap.active_count, snap.running_count, snap.busy_count)
            }),
            json!({
                "type": "mrkdwn",
                "text": format!("*Needs You*\n{}", if snap.needs_you_count > 0 { format!("🔴 `{}` waiting", snap.needs_you_count) } else { "✅ All clear".to_string() })
            }),
            json!({
                "type": "mrkdwn",
                "text": format!("*Org Roster*\nEnrolled `{}` · Stray `{}`", snap.managed_count, snap.unmanaged_count)
            }),
            json!({
                "type": "mrkdwn",
                "text": format!("*Background & Cron*\n⏱ `{}` cron · ⚡ `{}` bg", snap.cron_total, snap.background_total)
            }),
        ]
    };
    blocks.push(json!({
        "type": "section",
        "fields": kpi_fields
    }));
    blocks.push(json!({ "type": "divider" }));

    // 4. Focused & Active Sessions (top N only, prioritized by urgency & activity)
    let sessions_heading = if zh {
        format!(
            "*重点与活跃会话*（展示 {} / 共 {} 活跃）",
            snap.focused_sessions.len().min(MAX_HOME_SESSIONS),
            snap.active_count
        )
    } else {
        format!(
            "*Focused & Active Sessions* (showing {} of {} active)",
            snap.focused_sessions.len().min(MAX_HOME_SESSIONS),
            snap.active_count
        )
    };
    blocks.push(json!({
        "type": "section",
        "text": { "type": "mrkdwn", "text": sessions_heading }
    }));

    if snap.focused_sessions.is_empty() {
        blocks.push(json!({
            "type": "context",
            "elements": [{
                "type": "mrkdwn",
                "text": if zh { "近 3 天暂无活跃会话。" } else { "No active sessions in the last 3 days." }
            }]
        }));
    } else {
        for s in snap.focused_sessions.iter().take(MAX_HOME_SESSIONS) {
            let icon = if s.attention.is_some() {
                "🔴"
            } else if s.status == "interrupted" {
                "⚠️"
            } else if s.busy {
                "🟠"
            } else {
                "🟢"
            };
            let mut tags = Vec::new();
            if let Some(ref g) = s.team_group {
                let clean_g = clean_inline(g, 24);
                if !clean_g.is_empty() {
                    tags.push(format!("`{clean_g}`"));
                }
            }
            if !s.enrolled {
                tags.push(if zh { "游离" } else { "stray" }.to_string());
            }
            if s.cron_count > 0 {
                tags.push(if zh {
                    format!("⏱ 定时{}", s.cron_count)
                } else {
                    format!("⏱ cron {}", s.cron_count)
                });
            }
            if s.background_count > 0 {
                tags.push(if zh {
                    format!("⚡ 后台{}", s.background_count)
                } else {
                    format!("⚡ bg {}", s.background_count)
                });
            }
            if s.subagent_count > 0 {
                tags.push(if zh {
                    format!("🧩 子任务{}", s.subagent_count)
                } else {
                    format!("🧩 sub {}", s.subagent_count)
                });
            }
            if !s.last_active_label.trim().is_empty() {
                tags.push(clean_inline(&s.last_active_label, 24));
            }
            let mut line = format!("{} *{}*", icon, clean_inline(&s.name, 48));
            if !tags.is_empty() {
                line.push_str(&format!("\n{}", tags.join(" · ")));
            }
            if let Some(ref att) = s.attention {
                let clean_att = clean_inline(att, 80);
                if !clean_att.is_empty() {
                    line.push_str(&format!("\n> _{clean_att}_"));
                }
            }
            let safe_slot_id: String = s
                .slot_id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .take(48)
                .collect();
            blocks.push(json!({
                "type": "section",
                "text": { "type": "mrkdwn", "text": line },
                "accessory": {
                    "type": "button",
                    "action_id": format!("{HOME_ACTION_INSPECT_PREFIX}{safe_slot_id}"),
                    "text": {
                        "type": "plain_text",
                        "text": if zh { "速查进展" } else { "Inspect" },
                        "emoji": true
                    },
                    "value": safe_slot_id
                }
            }));
        }
    }

    blocks.push(json!({ "type": "divider" }));

    // 5. Kanban Board Section
    let todos_heading = if zh {
        format!(
            "*任务看板* · 正在追 `{}` · 待过目 `{}` · 待安排 `{}`",
            snap.doing_count, snap.review_count, snap.backlog_count
        )
    } else {
        format!(
            "*Kanban Board* · Doing `{}` · Review `{}` · Backlog `{}`",
            snap.doing_count, snap.review_count, snap.backlog_count
        )
    };
    blocks.push(json!({
        "type": "section",
        "text": { "type": "mrkdwn", "text": todos_heading }
    }));

    if snap.todos.is_empty() {
        blocks.push(json!({
            "type": "context",
            "elements": [{
                "type": "mrkdwn",
                "text": if zh {
                    "当前没有未完成任务。点击上方「＋ 新建任务」或在私信发 `%todo <需求>` 即可交给 Moss 拆解创建。"
                } else {
                    "No open Kanban tasks. Click `+ New Task` above or send `%todo <request>` in DM."
                }
            }]
        }));
    } else {
        for item in snap.todos.iter().take(MAX_HOME_TODOS) {
            let (col_badge, btn_action, btn_label) = match item.column.as_str() {
                "doing" => (
                    if zh { "🟠 正在追" } else { "🟠 Doing" },
                    format!("{HOME_ACTION_TODO_DONE_PREFIX}{}", item.id),
                    if zh { "标为完成" } else { "Mark Done" },
                ),
                "review" => (
                    if zh { "🟣 待过目" } else { "🟣 Review" },
                    format!("{HOME_ACTION_TODO_DONE_PREFIX}{}", item.id),
                    if zh { "标为完成" } else { "Mark Done" },
                ),
                _ => (
                    if zh { "⚪ 待安排" } else { "⚪ Backlog" },
                    format!("{HOME_ACTION_TODO_DOING_PREFIX}{}", item.id),
                    if zh { "开始跟进" } else { "Start" },
                ),
            };
            let prio = clean_inline(&item.priority, 8);
            let title = clean_inline(&item.title, 90);
            blocks.push(json!({
                "type": "section",
                "text": {
                    "type": "mrkdwn",
                    "text": format!("`{prio}` *{title}*\n{col_badge} · `{}`", clean_inline(&item.id, 32))
                },
                "accessory": {
                    "type": "button",
                    "action_id": btn_action,
                    "text": {
                        "type": "plain_text",
                        "text": btn_label,
                        "emoji": true
                    },
                    "value": item.id
                }
            }));
        }
    }

    blocks.push(json!({ "type": "divider" }));

    // 6. Quick `%` command cheatsheet footer
    let footer_text = if zh {
        "快捷指令（私信或群聊 @我）：`%status` · `%todos` · `%todo <需求>` · `%brief` · `%check <会话>` · `%learn <偏好>` · `%stop` · `%help`"
    } else {
        "Quick commands (DM or @mention): `%status` · `%todos` · `%todo <req>` · `%brief` · `%check <target>` · `%learn <rule>` · `%stop` · `%help`"
    };
    blocks.push(json!({
        "type": "context",
        "elements": [{ "type": "mrkdwn", "text": footer_text }]
    }));

    blocks.truncate(MAX_HOME_BLOCKS);
    json!({
        "type": "home",
        "blocks": blocks
    })
}

/// Render the minimal 1-field modal opened from the App Home `+ New Task` button.
pub fn render_new_todo_modal(zh: bool) -> Value {
    json!({
        "type": "modal",
        "callback_id": HOME_MODAL_NEW_TODO_CALLBACK,
        "title": {
            "type": "plain_text",
            "text": if zh { "新建任务交给 Moss" } else { "New Task for Moss" },
            "emoji": true
        },
        "submit": {
            "type": "plain_text",
            "text": if zh { "派发任务" } else { "Dispatch" },
            "emoji": true
        },
        "close": {
            "type": "plain_text",
            "text": if zh { "取消" } else { "Cancel" },
            "emoji": true
        },
        "blocks": [
            {
                "type": "input",
                "block_id": HOME_MODAL_PROMPT_BLOCK_ID,
                "label": {
                    "type": "plain_text",
                    "text": if zh { "一句话描述要做的事" } else { "Describe the task in plain language" },
                    "emoji": true
                },
                "hint": {
                    "type": "plain_text",
                    "text": if zh {
                        "Moss 会自动拆解标题、优先级和子步骤，写入看板并在私信里向你同步。"
                    } else {
                        "Moss will plan the title, priority, and steps, write it to Kanban, and follow up in DM."
                    }
                },
                "element": {
                    "type": "plain_text_input",
                    "action_id": HOME_MODAL_PROMPT_ACTION_ID,
                    "multiline": true,
                    "max_length": 1000,
                    "placeholder": {
                        "type": "plain_text",
                        "text": if zh {
                            "例如：排查今天下午网关超时原因，补齐回归单测并输出 3 行结论"
                        } else {
                            "e.g. Investigate afternoon gateway timeouts, add a regression test, and summarize in 3 lines"
                        }
                    }
                }
            }
        ]
    })
}

/// Fail-closed parser for App Home button clicks (`block_actions`) and the `+ New Task`
/// modal submission (`view_submission`). Returns `None` for any unrelated payload.
pub fn parse_home_interaction(payload: &Value) -> Option<HomeInteraction> {
    let ptype = payload.get("type").and_then(Value::as_str)?;
    let user_id = payload
        .get("user")
        .and_then(|u| u.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();

    if ptype == "view_submission" {
        let cb = payload
            .get("view")
            .and_then(|v| v.get("callback_id"))
            .and_then(Value::as_str)?;
        if cb != HOME_MODAL_NEW_TODO_CALLBACK {
            return None;
        }
        let prompt = payload
            .get("view")
            .and_then(|v| v.get("state"))
            .and_then(|s| s.get("values"))
            .and_then(|vals| vals.get(HOME_MODAL_PROMPT_BLOCK_ID))
            .and_then(|blk| blk.get(HOME_MODAL_PROMPT_ACTION_ID))
            .and_then(|el| el.get("value"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())?
            .to_string();
        return Some(HomeInteraction::SubmitNewTodo { user_id, prompt });
    }

    if ptype != "block_actions" {
        return None;
    }

    let action = payload.get("actions")?.as_array()?.first()?;
    let action_id = action.get("action_id").and_then(Value::as_str)?;

    if action_id == HOME_ACTION_REFRESH {
        return Some(HomeInteraction::Refresh { user_id });
    }
    if action_id == HOME_ACTION_BRIEF {
        return Some(HomeInteraction::RequestBrief { user_id });
    }
    if action_id == HOME_ACTION_NEW_TODO {
        let trigger_id = payload
            .get("trigger_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())?
            .to_string();
        return Some(HomeInteraction::OpenNewTodoModal {
            user_id,
            trigger_id,
        });
    }
    if let Some(rest) = action_id.strip_prefix(HOME_ACTION_INSPECT_PREFIX) {
        let slot_id = action
            .get("value")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(rest)
            .trim()
            .to_string();
        if !slot_id.is_empty() {
            return Some(HomeInteraction::InspectSession { user_id, slot_id });
        }
    }
    if let Some(rest) = action_id.strip_prefix(HOME_ACTION_TODO_DONE_PREFIX) {
        let todo_id = action
            .get("value")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(rest)
            .trim()
            .to_string();
        if !todo_id.is_empty() {
            return Some(HomeInteraction::TodoMove {
                user_id,
                todo_id,
                target_column: "done".into(),
            });
        }
    }
    if let Some(rest) = action_id.strip_prefix(HOME_ACTION_TODO_DOING_PREFIX) {
        let todo_id = action
            .get("value")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(rest)
            .trim()
            .to_string();
        if !todo_id.is_empty() {
            return Some(HomeInteraction::TodoMove {
                user_id,
                todo_id,
                target_column: "doing".into(),
            });
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_owner_home_contains_zero_local_state_or_actions() {
        let view = render_non_owner_home_view("Moss", true);
        assert_eq!(view["type"], "home");
        let blocks = view["blocks"].as_array().unwrap();
        assert!(blocks.iter().all(|b| b["type"] != "actions"));
        let raw = view.to_string();
        assert!(!raw.contains("新建任务"));
        assert!(!raw.contains("moss_home:"));
    }

    #[test]
    fn owner_home_renders_kpis_sessions_todos_within_block_cap() {
        let snap = OwnerHomeSnapshot {
            bot_name: "Moss".into(),
            mode_label: "Host".into(),
            moss_running: true,
            updated_at: "19:00:00".into(),
            active_count: 3,
            running_count: 3,
            busy_count: 1,
            needs_you_count: 1,
            managed_count: 2,
            unmanaged_count: 1,
            cron_total: 2,
            background_total: 1,
            focused_sessions: vec![HomeSessionRow {
                slot_id: "01TESTSLOT".into(),
                name: "api-worker".into(),
                team_group: Some("demo-repo".into()),
                status: "running".into(),
                busy: true,
                attention: Some("等待确认补丁".into()),
                enrolled: true,
                cron_count: 2,
                background_count: 1,
                subagent_count: 0,
                last_active_label: "刚刚".into(),
            }],
            doing_count: 1,
            review_count: 0,
            backlog_count: 1,
            todos: vec![
                HomeTodoRow {
                    id: "td-1".into(),
                    title: "补齐回归测试".into(),
                    priority: "P0".into(),
                    column: "doing".into(),
                },
                HomeTodoRow {
                    id: "td-2".into(),
                    title: "整理发布说明".into(),
                    priority: "P2".into(),
                    column: "backlog".into(),
                },
            ],
            zh: true,
        };
        let view = render_owner_home_view(&snap);
        assert_eq!(view["type"], "home");
        let blocks = view["blocks"].as_array().unwrap();
        assert!(blocks.len() <= MAX_HOME_BLOCKS);
        let raw = view.to_string();
        assert!(raw.contains("api-worker"));
        assert!(raw.contains("⏱ 定时2"));
        assert!(raw.contains("⚡ 后台1"));
        assert!(raw.contains("moss_home:todo_done:td-1"));
        assert!(raw.contains("moss_home:todo_doing:td-2"));
    }

    #[test]
    fn parse_home_interaction_handles_buttons_modal_and_ignores_unrelated() {
        let refresh = json!({
            "type": "block_actions",
            "user": { "id": "U0OWNER" },
            "actions": [{ "action_id": HOME_ACTION_REFRESH, "value": "refresh" }]
        });
        assert_eq!(
            parse_home_interaction(&refresh),
            Some(HomeInteraction::Refresh {
                user_id: "U0OWNER".into()
            })
        );

        let modal = json!({
            "type": "view_submission",
            "user": { "id": "U0OWNER" },
            "view": {
                "callback_id": HOME_MODAL_NEW_TODO_CALLBACK,
                "state": {
                    "values": {
                        HOME_MODAL_PROMPT_BLOCK_ID: {
                            HOME_MODAL_PROMPT_ACTION_ID: { "value": "修一下超时重试" }
                        }
                    }
                }
            }
        });
        assert_eq!(
            parse_home_interaction(&modal),
            Some(HomeInteraction::SubmitNewTodo {
                user_id: "U0OWNER".into(),
                prompt: "修一下超时重试".into(),
            })
        );

        let unrelated = json!({
            "type": "block_actions",
            "user": { "id": "U0OWNER" },
            "actions": [{ "action_id": "other_action", "value": "x" }]
        });
        assert_eq!(parse_home_interaction(&unrelated), None);
    }
}
