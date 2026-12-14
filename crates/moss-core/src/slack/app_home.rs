//! Slack App Home (`views.publish`) per-user Block Kit renderer & interactive parser.
//!
//! Visual design principles (Editorial / Linear-grade clarity):
//! - Zero inline-code backtick spam (Slack renders backticks as jarring red pills).
//! - Zero giant cartoon emoji balls; use crisp typography, native `header` / `rich_text`
//!   / `table` blocks, and subtle geometric markers (`●`, `○`, `◆`, `—`).
//! - Never wrap CJK text next to punctuation in `*...*` `mrkdwn` (which Slack fails to parse);
//!   use `header` and `rich_text` `style: { bold: true }` instead.
//! - Clean `static_select` dropdown + `overflow` (`⋯`) menus instead of repetitive right-edge buttons.
//!
//! Security & privacy invariants:
//! - App Home views in Slack are strictly per-`user_id`; there is no global shared view.
//! - Only the bound `owner_user_id` receives [`render_owner_home_view`] with local session
//!   and Kanban board summaries.
//! - Non-Owner workspace members ALWAYS receive [`render_non_owner_home_view`] (public
//!   collaboration card with zero local paths, counts, sessions, or tasks).
//! - All Home actions are parsed fail-closed and authorized strictly to `owner_user_id`.

use serde_json::{json, Value};

use crate::slack::policy::sanitize_outbound;

pub const HOME_ACTION_REFRESH: &str = "moss_home:refresh";
pub const HOME_ACTION_NEW_TODO: &str = "moss_home:new_todo";
pub const HOME_ACTION_BRIEF: &str = "moss_home:brief";
pub const HOME_ACTION_INSPECT_SELECT: &str = "moss_home:inspect_select";
pub const HOME_ACTION_TODO_MENU: &str = "moss_home:todo_menu";
// Legacy button action prefixes retained for seamless in-flight compatibility.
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
    let safe = sanitize_outbound(raw).replace(['\r', '\n'], " ");
    let trimmed = safe.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let head: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

fn rt_text(text: impl Into<String>, bold: bool) -> Value {
    let t = text.into();
    if bold {
        json!({ "type": "text", "text": t, "style": { "bold": true } })
    } else {
        json!({ "type": "text", "text": t })
    }
}

fn rt_section(elements: Vec<Value>) -> Value {
    json!({
        "type": "rich_text",
        "elements": [{
            "type": "rich_text_section",
            "elements": elements
        }]
    })
}

fn table_raw_cell(text: impl Into<String>) -> Value {
    let s = text.into();
    let non_empty = if s.trim().is_empty() {
        "—".to_string()
    } else {
        s
    };
    json!({ "type": "raw_text", "text": non_empty })
}

fn table_bold_cell(text: impl Into<String>) -> Value {
    let s = text.into();
    let non_empty = if s.trim().is_empty() {
        "—".to_string()
    } else {
        s
    };
    json!({
        "type": "rich_text",
        "elements": [{
            "type": "rich_text_section",
            "elements": [rt_text(non_empty, true)]
        }]
    })
}

fn session_status_label(s: &HomeSessionRow, zh: bool) -> String {
    if s.attention.is_some() {
        if zh { "◆ 待确认" } else { "◆ Needs you" }.into()
    } else if s.status == "interrupted" {
        if zh { "○ 已中断" } else { "○ Stopped" }.into()
    } else if s.busy {
        if zh { "● 忙碌中" } else { "● Busy" }.into()
    } else {
        if zh { "● 运行中" } else { "● Running" }.into()
    }
}

fn session_tasks_label(s: &HomeSessionRow, zh: bool) -> String {
    let mut parts = Vec::new();
    if s.cron_count > 0 {
        parts.push(if zh {
            format!("定时 {}", s.cron_count)
        } else {
            format!("Cron {}", s.cron_count)
        });
    }
    if s.background_count > 0 {
        parts.push(if zh {
            format!("后台 {}", s.background_count)
        } else {
            format!("Bg {}", s.background_count)
        });
    }
    if s.subagent_count > 0 {
        parts.push(if zh {
            format!("子任务 {}", s.subagent_count)
        } else {
            format!("Sub {}", s.subagent_count)
        });
    }
    if parts.is_empty() {
        "—".into()
    } else {
        parts.join(" · ")
    }
}

fn safe_id(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(48)
        .collect()
}

/// Render the public, zero-leak Home Tab view shown to any non-Owner workspace member.
pub fn render_non_owner_home_view(bot_name: &str, zh: bool) -> Value {
    let name = clean_inline(bot_name, 40);
    let display = if name.is_empty() {
        "Moss".to_string()
    } else {
        name
    };
    let (header, intro_elements, footer) = if zh {
        (
            display.clone(),
            vec![
                rt_text("群组协作助手", true),
                rt_text(
                    "\n本机控制台、任务看板与私信对话仅对绑定的 Owner 开放。需要配合时，欢迎直接在授权群组里 ",
                    false,
                ),
                rt_text(format!("@{display}"), true),
                rt_text(" 叫我。", false),
            ],
            "隐私边界 · 仅在授权群组内协作，不对外展示任何本机工作状态",
        )
    } else {
        (
            display.clone(),
            vec![
                rt_text("Team Collaboration Assistant", true),
                rt_text(
                    "\nThe personal dashboard, Kanban board, and DMs are restricted to the bound Owner. Mention ",
                    false,
                ),
                rt_text(format!("@{display}"), true),
                rt_text(" in an authorized channel whenever you want a hand.", false),
            ],
            "Privacy boundary · Channel-scoped collaboration only; no local machine state is exposed here",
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
                    "emoji": false
                }
            },
            rt_section(intro_elements),
            { "type": "divider" },
            {
                "type": "context",
                "elements": [{ "type": "plain_text", "text": footer, "emoji": false }]
            }
        ]
    })
}

/// Render the Owner-only Pocket Console App Home view with a native Slack `table` block
/// for active sessions, crisp `rich_text` KPI summary, and clean overflow/select controls.
pub fn render_owner_home_view(snap: &OwnerHomeSnapshot) -> Value {
    render_owner_home_view_impl(snap, true)
}

/// Render a table-free fallback Owner App Home view used automatically if Slack ever
/// rejects the `table` block with `invalid_blocks`.
pub fn render_owner_home_view_fallback(snap: &OwnerHomeSnapshot) -> Value {
    render_owner_home_view_impl(snap, false)
}

fn render_owner_home_view_impl(snap: &OwnerHomeSnapshot, use_table: bool) -> Value {
    let zh = snap.zh;
    let name = clean_inline(&snap.bot_name, 36);
    let display = if name.is_empty() {
        "Moss".to_string()
    } else {
        name
    };
    let mut blocks: Vec<Value> = Vec::new();

    // 1. Clean Hero Header + Single-Line Live Status (zero cartoon emojis, zero red backticks)
    blocks.push(json!({
        "type": "header",
        "text": {
            "type": "plain_text",
            "text": display,
            "emoji": false
        }
    }));

    let online_label = match (snap.moss_running, zh) {
        (true, true) => "● 在线",
        (false, true) => "○ 未运行",
        (true, false) => "● Online",
        (false, false) => "○ Offline",
    };
    let status_line = if zh {
        format!(
            "{online_label}  ·  {}  ·  同步于 {}",
            clean_inline(&snap.mode_label, 32),
            clean_inline(&snap.updated_at, 20)
        )
    } else {
        format!(
            "{online_label}  ·  {}  ·  Synced {}",
            clean_inline(&snap.mode_label, 32),
            clean_inline(&snap.updated_at, 20)
        )
    };
    blocks.push(json!({
        "type": "context",
        "elements": [{ "type": "plain_text", "text": status_line, "emoji": false }]
    }));

    // 2. Primary Action Bar (clean text-only buttons — Slack native style)
    blocks.push(json!({
        "type": "actions",
        "elements": [
            {
                "type": "button",
                "style": "primary",
                "action_id": HOME_ACTION_NEW_TODO,
                "text": {
                    "type": "plain_text",
                    "text": if zh { "+ 新建任务" } else { "+ New Task" },
                    "emoji": false
                },
                "value": "open"
            },
            {
                "type": "button",
                "action_id": HOME_ACTION_BRIEF,
                "text": {
                    "type": "plain_text",
                    "text": if zh { "生成简报" } else { "Send Brief" },
                    "emoji": false
                },
                "value": "brief"
            },
            {
                "type": "button",
                "action_id": HOME_ACTION_REFRESH,
                "text": {
                    "type": "plain_text",
                    "text": if zh { "刷新" } else { "Refresh" },
                    "emoji": false
                },
                "value": "refresh"
            }
        ]
    }));

    // 3. Clean Single-Block KPI Ribbon (rich_text bold metrics — zero red inline-code noise)
    let kpi_elements = if zh {
        let needs_text = if snap.needs_you_count > 0 {
            format!("{} 项待处理", snap.needs_you_count)
        } else {
            "无阻塞".to_string()
        };
        vec![
            rt_text("近 3 天活跃  ", false),
            rt_text(format!("{}", snap.active_count), true),
            rt_text(
                format!("（运行 {} · 忙碌 {}）", snap.running_count, snap.busy_count),
                false,
            ),
            rt_text("     |     待你确认  ", false),
            rt_text(needs_text, true),
            rt_text("\n组织编队  ", false),
            rt_text(
                format!(
                    "已入编 {} · 游离 {}",
                    snap.managed_count, snap.unmanaged_count
                ),
                true,
            ),
            rt_text("     |     定时与后台  ", false),
            rt_text(
                format!("定时 {} · 后台 {}", snap.cron_total, snap.background_total),
                true,
            ),
        ]
    } else {
        let needs_text = if snap.needs_you_count > 0 {
            format!("{} waiting", snap.needs_you_count)
        } else {
            "All clear".to_string()
        };
        vec![
            rt_text("Active (3d)  ", false),
            rt_text(format!("{}", snap.active_count), true),
            rt_text(
                format!(
                    " (running {} · busy {})",
                    snap.running_count, snap.busy_count
                ),
                false,
            ),
            rt_text("     |     Needs You  ", false),
            rt_text(needs_text, true),
            rt_text("\nOrg Roster  ", false),
            rt_text(
                format!(
                    "Enrolled {} · Stray {}",
                    snap.managed_count, snap.unmanaged_count
                ),
                true,
            ),
            rt_text("     |     Tasks  ", false),
            rt_text(
                format!("Cron {} · Bg {}", snap.cron_total, snap.background_total),
                true,
            ),
        ]
    };
    blocks.push(rt_section(kpi_elements));
    blocks.push(json!({ "type": "divider" }));

    // 4. Focused & Active Sessions (Native Slack Table + single dropdown inspector!)
    blocks.push(json!({
        "type": "header",
        "text": {
            "type": "plain_text",
            "text": if zh { "活跃会话" } else { "Active Sessions" },
            "emoji": false
        }
    }));

    let shown_sessions: Vec<&HomeSessionRow> = snap
        .focused_sessions
        .iter()
        .take(MAX_HOME_SESSIONS)
        .collect();
    let sessions_sub = if zh {
        format!(
            "优先展示待确认、忙碌与含定时/后台任务的近 3 天活跃会话（{} / {}）",
            shown_sessions.len(),
            snap.active_count
        )
    } else {
        format!(
            "Prioritizing needs-you, busy, and active sessions from the last 3 days ({} / {})",
            shown_sessions.len(),
            snap.active_count
        )
    };
    blocks.push(json!({
        "type": "context",
        "elements": [{ "type": "plain_text", "text": sessions_sub, "emoji": false }]
    }));

    if shown_sessions.is_empty() {
        blocks.push(rt_section(vec![rt_text(
            if zh {
                "近 3 天暂无活跃会话。"
            } else {
                "No active sessions in the last 3 days."
            },
            false,
        )]));
    } else {
        if use_table {
            let mut rows: Vec<Value> = Vec::with_capacity(shown_sessions.len() + 1);
            rows.push(json!([
                table_raw_cell(if zh { "会话" } else { "Session" }),
                table_raw_cell(if zh { "状态" } else { "Status" }),
                table_raw_cell(if zh { "目录" } else { "Directory" }),
                table_raw_cell(if zh { "后台任务" } else { "Tasks" }),
                table_raw_cell(if zh { "最近活跃" } else { "Active" }),
            ]));
            for s in &shown_sessions {
                let mut name_text = clean_inline(&s.name, 38);
                if !s.enrolled {
                    name_text.push_str(if zh { "（游离）" } else { " (stray)" });
                }
                let dir_text = s
                    .team_group
                    .as_deref()
                    .map(|g| clean_inline(g, 24))
                    .filter(|g| !g.is_empty())
                    .unwrap_or_else(|| "—".into());
                let active_text = clean_inline(&s.last_active_label, 18);
                rows.push(json!([
                    table_bold_cell(name_text),
                    table_raw_cell(session_status_label(s, zh)),
                    table_raw_cell(dir_text),
                    table_raw_cell(session_tasks_label(s, zh)),
                    table_raw_cell(if active_text.is_empty() {
                        "—".into()
                    } else {
                        active_text
                    }),
                ]));
            }
            blocks.push(json!({
                "type": "table",
                "column_settings": [
                    { "align": "left", "is_wrapped": true },
                    { "align": "left", "is_wrapped": false },
                    { "align": "left", "is_wrapped": false },
                    { "align": "left", "is_wrapped": false },
                    { "align": "right", "is_wrapped": false }
                ],
                "rows": rows
            }));
        } else {
            // Clean table-free fallback
            for s in &shown_sessions {
                let mut els = vec![
                    rt_text(clean_inline(&s.name, 42), true),
                    rt_text(format!("   {}", session_status_label(s, zh)), false),
                ];
                let mut meta = Vec::new();
                if let Some(ref g) = s.team_group {
                    let cg = clean_inline(g, 24);
                    if !cg.is_empty() {
                        meta.push(cg);
                    }
                }
                if !s.enrolled {
                    meta.push(if zh { "游离" } else { "stray" }.into());
                }
                let tasks = session_tasks_label(s, zh);
                if tasks != "—" {
                    meta.push(tasks);
                }
                if !s.last_active_label.trim().is_empty() {
                    meta.push(clean_inline(&s.last_active_label, 20));
                }
                if !meta.is_empty() {
                    els.push(rt_text(format!("\n{}", meta.join("  ·  ")), false));
                }
                blocks.push(rt_section(els));
            }
        }

        // Surface any attention notes cleanly right below the table
        let attention_notes: Vec<String> = shown_sessions
            .iter()
            .filter_map(|s| {
                let att = s.attention.as_deref().map(|a| clean_inline(a, 72))?;
                if att.is_empty() {
                    return None;
                }
                Some(format!("◆ {} — {}", clean_inline(&s.name, 32), att))
            })
            .collect();
        if !attention_notes.is_empty() {
            blocks.push(json!({
                "type": "context",
                "elements": [{
                    "type": "plain_text",
                    "text": attention_notes.join("\n"),
                    "emoji": false
                }]
            }));
        }

        // Single sleek dropdown to inspect any focused session (eliminates right-edge button clutter!)
        let select_options: Vec<Value> = shown_sessions
            .iter()
            .filter_map(|s| {
                let sid = safe_id(&s.slot_id);
                if sid.is_empty() {
                    return None;
                }
                Some(json!({
                    "text": {
                        "type": "plain_text",
                        "text": clean_inline(&s.name, 64),
                        "emoji": false
                    },
                    "value": sid
                }))
            })
            .collect();
        if !select_options.is_empty() {
            blocks.push(json!({
                "type": "actions",
                "elements": [{
                    "type": "static_select",
                    "action_id": HOME_ACTION_INSPECT_SELECT,
                    "placeholder": {
                        "type": "plain_text",
                        "text": if zh { "选择会话速查进展…" } else { "Inspect a session…" },
                        "emoji": false
                    },
                    "options": select_options
                }]
            }));
        }
    }

    blocks.push(json!({ "type": "divider" }));

    // 5. Kanban Board Section (clean rows + compact overflow `⋯` menu, zero red pills)
    blocks.push(json!({
        "type": "header",
        "text": {
            "type": "plain_text",
            "text": if zh { "任务看板" } else { "Kanban Board" },
            "emoji": false
        }
    }));

    let board_sub = if zh {
        format!(
            "正在追 {}  ·  待过目 {}  ·  待安排 {}",
            snap.doing_count, snap.review_count, snap.backlog_count
        )
    } else {
        format!(
            "Doing {}  ·  Review {}  ·  Backlog {}",
            snap.doing_count, snap.review_count, snap.backlog_count
        )
    };
    blocks.push(json!({
        "type": "context",
        "elements": [{ "type": "plain_text", "text": board_sub, "emoji": false }]
    }));

    if snap.todos.is_empty() {
        blocks.push(rt_section(vec![rt_text(
            if zh {
                "当前没有未完成任务。点击顶部「+ 新建任务」，或在私信发 %todo 即可交给 Moss 拆解创建。"
            } else {
                "No open tasks. Click '+ New Task' above or send %todo in DM."
            },
            false,
        )]));
    } else {
        for item in snap.todos.iter().take(MAX_HOME_TODOS) {
            let prio = clean_inline(&item.priority, 8);
            let title = clean_inline(&item.title, 88);
            let col_label = match (item.column.as_str(), zh) {
                ("doing", true) => "● 正在追",
                ("review", true) => "◆ 待过目",
                (_, true) => "○ 待安排",
                ("doing", false) => "● Doing",
                ("review", false) => "◆ Review",
                (_, false) => "○ Backlog",
            };
            let tid = safe_id(&item.id);
            let mut menu_opts = Vec::new();
            if item.column != "doing" {
                menu_opts.push(json!({
                    "text": { "type": "plain_text", "text": if zh { "移至正在追" } else { "Move to Doing" }, "emoji": false },
                    "value": format!("doing:{tid}")
                }));
            }
            if item.column != "review" {
                menu_opts.push(json!({
                    "text": { "type": "plain_text", "text": if zh { "移至待过目" } else { "Move to Review" }, "emoji": false },
                    "value": format!("review:{tid}")
                }));
            }
            menu_opts.push(json!({
                "text": { "type": "plain_text", "text": if zh { "标为已交差" } else { "Mark Done" }, "emoji": false },
                "value": format!("done:{tid}")
            }));

            // Avoid `mrkdwn` backticks or broken CJK bold syntax: clean plain spacing around `*title*`
            let safe_title = title.replace('*', "＊");
            blocks.push(json!({
                "type": "section",
                "text": {
                    "type": "mrkdwn",
                    "text": format!("[{prio}]  *{safe_title}* \n{col_label}  ·  {}", clean_inline(&item.id, 32))
                },
                "accessory": {
                    "type": "overflow",
                    "action_id": format!("{HOME_ACTION_TODO_MENU}:{tid}"),
                    "options": menu_opts
                }
            }));
        }
    }

    blocks.push(json!({ "type": "divider" }));

    // 6. Quiet single-line footer (plain_text — zero red backtick spam!)
    let footer_text = if zh {
        format!("在私信或群聊 @{display} 发送 %help 查看全部快捷指令（%status · %todos · %todo · %brief · %check · %learn · %skills-upgrade · %runtime-upgrade · %stop）")
    } else {
        format!("Send %help in DM or @{display} in a channel for quick commands (%status · %todos · %todo · %brief · %check · %learn · %skills-upgrade · %runtime-upgrade · %stop)")
    };
    blocks.push(json!({
        "type": "context",
        "elements": [{ "type": "plain_text", "text": footer_text, "emoji": false }]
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
            "emoji": false
        },
        "submit": {
            "type": "plain_text",
            "text": if zh { "派发任务" } else { "Dispatch" },
            "emoji": false
        },
        "close": {
            "type": "plain_text",
            "text": if zh { "取消" } else { "Cancel" },
            "emoji": false
        },
        "blocks": [
            {
                "type": "input",
                "block_id": HOME_MODAL_PROMPT_BLOCK_ID,
                "label": {
                    "type": "plain_text",
                    "text": if zh { "一句话描述要做的事" } else { "Describe the task in plain language" },
                    "emoji": false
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

/// Fail-closed parser for App Home button clicks, `static_select`, `overflow` menus
/// (`block_actions`), and the `+ New Task` modal submission (`view_submission`).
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
    if action_id == HOME_ACTION_INSPECT_SELECT {
        let slot_id = action
            .get("selected_option")
            .and_then(|o| o.get("value"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())?
            .to_string();
        return Some(HomeInteraction::InspectSession { user_id, slot_id });
    }
    if action_id == HOME_ACTION_TODO_MENU
        || action_id.starts_with(&format!("{HOME_ACTION_TODO_MENU}:"))
    {
        let raw_val = action
            .get("selected_option")
            .and_then(|o| o.get("value"))
            .and_then(Value::as_str)?;
        let (col, todo_id) = raw_val.split_once(':')?;
        let col = col.trim();
        let todo_id = todo_id.trim();
        if matches!(col, "doing" | "review" | "done" | "backlog") && !todo_id.is_empty() {
            return Some(HomeInteraction::TodoMove {
                user_id,
                todo_id: todo_id.to_string(),
                target_column: col.to_string(),
            });
        }
        return None;
    }
    // Backward-compatible legacy button handlers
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
        assert!(
            !raw.contains('`'),
            "must not contain backtick red-pill noise"
        );
    }

    #[test]
    fn owner_home_renders_native_table_zero_backticks_and_overflow_menus() {
        let snap = OwnerHomeSnapshot {
            bot_name: "Moss".into(),
            mode_label: "主人模式".into(),
            moss_running: true,
            updated_at: "19:22".into(),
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
        assert!(
            blocks.iter().any(|b| b["type"] == "table"),
            "Owner Home must use a native Slack table block for active sessions"
        );
        let raw = view.to_string();
        assert!(
            !raw.contains('`'),
            "must avoid red inline-code backticks in Home UI: {raw}"
        );
        assert!(raw.contains("api-worker"));
        assert!(raw.contains("定时 2 · 后台 1"));
        assert!(raw.contains("moss_home:inspect_select"));
        assert!(raw.contains("moss_home:todo_menu:td-1"));
        assert!(raw.contains("done:td-1"));
        assert!(raw.contains("doing:td-2"));

        // Fallback view has zero table blocks and stays valid.
        let fb = render_owner_home_view_fallback(&snap);
        let fb_blocks = fb["blocks"].as_array().unwrap();
        assert!(fb_blocks.iter().all(|b| b["type"] != "table"));
    }

    #[test]
    fn parse_home_interaction_handles_select_overflow_modal_and_ignores_unrelated() {
        let select = json!({
            "type": "block_actions",
            "user": { "id": "U0OWNER" },
            "actions": [{
                "type": "static_select",
                "action_id": HOME_ACTION_INSPECT_SELECT,
                "selected_option": { "value": "01TESTSLOT" }
            }]
        });
        assert_eq!(
            parse_home_interaction(&select),
            Some(HomeInteraction::InspectSession {
                user_id: "U0OWNER".into(),
                slot_id: "01TESTSLOT".into(),
            })
        );

        let overflow = json!({
            "type": "block_actions",
            "user": { "id": "U0OWNER" },
            "actions": [{
                "type": "overflow",
                "action_id": "moss_home:todo_menu:td-1",
                "selected_option": { "value": "done:td-1" }
            }]
        });
        assert_eq!(
            parse_home_interaction(&overflow),
            Some(HomeInteraction::TodoMove {
                user_id: "U0OWNER".into(),
                todo_id: "td-1".into(),
                target_column: "done".into(),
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
    }
}
