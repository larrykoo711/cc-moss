//! `cc-moss moss todo`: Owner & OwnerMain CLI for the persistent 4-column
//! Digital Employee Todos Kanban store (`<state>/moss/todos/`).
//!
//! Security boundary: Channel Workers (`moss-worker` / worker cwd / non-owner
//! `CC_MOSS_BRAIN_SCOPE`) and read-only subtasks (`moss-subtask`) are refused
//! fail-closed before touching disk.

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use moss_core::moss;
use moss_core::moss::orchestrator::{self, SUBTASK_ROLE};
use moss_core::todos::{
    NewTodo, TodoColumn, TodoItem, TodoPatch, TodoPriority, TodoStep, TodoStore,
};
use serde_json::json;

/// Subcommands under `cc-moss moss todo`.
pub enum TodoAction {
    List {
        column: Option<String>,
        json: bool,
    },
    Add {
        title: String,
        desc: Option<String>,
        prio: Option<String>,
        column: Option<String>,
        source: Option<String>,
        tags: Vec<String>,
        steps: Vec<String>,
        json: bool,
    },
    Move {
        id: String,
        column: String,
        order: Option<u32>,
        json: bool,
    },
    Edit {
        id: String,
        title: Option<String>,
        desc: Option<String>,
        prio: Option<String>,
        agent: Option<String>,
        slot: Option<String>,
        artifacts: Vec<String>,
        toggle_step: Option<usize>,
        json: bool,
    },
    Done {
        id: String,
        json: bool,
    },
    Rm {
        id: String,
        json: bool,
    },
}

fn effective_state_dir() -> PathBuf {
    let state = super::brain::effective_state_dir();
    let daemon_state = super::daemon::state();
    if let Ok(cwd) = std::env::current_dir() {
        if super::brain::detect_worker_scope_from_cwd(&state, &cwd).is_none()
            && daemon_state != state
            && super::brain::detect_worker_scope_from_cwd(&daemon_state, &cwd).is_some()
        {
            return daemon_state;
        }
    }
    state
}

fn refuse_worker_or_subtask(state: &Path) -> Result<()> {
    if super::moss_worker::is_worker_context() || super::moss::is_worker_context_for(state) {
        bail!(tr!(
            "Channel workers cannot access or modify `moss todo`.",
            "频道工作进程不能访问或修改 `moss todo`。"
        ));
    }
    if orchestrator::is_subtask_env() {
        bail!(tr!(
            format!("Read-only subtasks (`{SUBTASK_ROLE}`) cannot run `moss todo`."),
            format!("只读子任务（`{SUBTASK_ROLE}`）不能执行 `moss todo`。")
        ));
    }
    Ok(())
}

/// Execute `cc-moss moss todo ...`.
pub fn run(action: TodoAction) -> Result<()> {
    let state = effective_state_dir();
    refuse_worker_or_subtask(&state)?;
    let store = TodoStore::new(moss::home_dir(&state));

    match action {
        TodoAction::List {
            column,
            json: as_json,
        } => {
            let filter = match column.as_deref() {
                Some(raw) => Some(TodoColumn::parse(raw)?),
                None => None,
            };
            let items = store.list(filter)?;
            let counts = store.counts()?;
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "items": items,
                        "counts": counts,
                    }))?
                );
                return Ok(());
            }
            if items.is_empty() {
                println!(
                    "{}",
                    tr!(
                        "No todos found. Add one with `cc-moss moss todo add \"...\"`.",
                        "暂无任务。可用 `cc-moss moss todo add \"...\"` 新建。"
                    )
                );
                return Ok(());
            }
            for item in &items {
                println!("{}", format_item_line(item));
            }
            println!(
                "\n{}",
                tr!(
                    format!(
                        "Totals: backlog={} doing={} review={} done={} (total {})",
                        counts.backlog, counts.doing, counts.review, counts.done, counts.total
                    ),
                    format!(
                        "统计：待办={} 进行中={} 待过目={} 已完成={}（共 {} 项）",
                        counts.backlog, counts.doing, counts.review, counts.done, counts.total
                    )
                )
            );
            Ok(())
        }
        TodoAction::Add {
            title,
            desc,
            prio,
            column,
            source,
            tags,
            steps,
            json: as_json,
        } => {
            let priority = match prio.as_deref() {
                Some(raw) => TodoPriority::parse(raw)?,
                None => TodoPriority::P1,
            };
            let col = match column.as_deref() {
                Some(raw) => TodoColumn::parse(raw)?,
                None => TodoColumn::Backlog,
            };
            let parsed_tags: Vec<String> = tags
                .iter()
                .flat_map(|s| s.split(','))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let parsed_steps: Vec<TodoStep> = steps
                .into_iter()
                .map(|text| TodoStep { text, done: false })
                .collect();

            let item = store.create(NewTodo {
                title,
                description: desc.unwrap_or_default(),
                priority,
                column: col,
                source,
                tags: parsed_tags,
                steps: parsed_steps,
                ..NewTodo::default()
            })?;
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "item": item,
                    }))?
                );
            } else {
                println!(
                    "{}",
                    tr!(
                        format!(
                            "Added {} [{} | {}] {}",
                            item.id, item.priority, item.column, item.title
                        ),
                        format!(
                            "已新建任务 {} [{} | {}] {}",
                            item.id, item.priority, item.column, item.title
                        )
                    )
                );
            }
            Ok(())
        }
        TodoAction::Move {
            id,
            column,
            order,
            json: as_json,
        } => {
            let col = TodoColumn::parse(&column)?;
            let item = store.move_column(&id, col, order)?;
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "item": item,
                    }))?
                );
            } else {
                println!(
                    "{}",
                    tr!(
                        format!(
                            "Moved {} -> {} (order {})",
                            item.id, item.column, item.order
                        ),
                        format!(
                            "已将 {} 移至 {}（排序 {}）",
                            item.id, item.column, item.order
                        )
                    )
                );
            }
            Ok(())
        }
        TodoAction::Edit {
            id,
            title,
            desc,
            prio,
            agent,
            slot,
            artifacts,
            toggle_step,
            json: as_json,
        } => {
            let priority = match prio.as_deref() {
                Some(raw) => Some(TodoPriority::parse(raw)?),
                None => None,
            };
            let agent_patch = agent.map(|raw| {
                let trimmed = raw.trim();
                if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            });
            let slot_patch = slot.map(|raw| {
                let trimmed = raw.trim();
                if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            });
            let patch = TodoPatch {
                title,
                description: desc,
                priority,
                agent: agent_patch,
                session_slot: slot_patch,
                ..TodoPatch::default()
            };
            let item = store.apply_edit(&id, patch, &artifacts, toggle_step)?;
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "item": item,
                    }))?
                );
            } else {
                println!(
                    "{}",
                    tr!(
                        format!("Updated {}", format_item_line(&item)),
                        format!("已更新 {}", format_item_line(&item))
                    )
                );
            }
            Ok(())
        }
        TodoAction::Done { id, json: as_json } => {
            let item = store.move_column(&id, TodoColumn::Done, None)?;
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "item": item,
                    }))?
                );
            } else {
                println!(
                    "{}",
                    tr!(
                        format!("Marked {} done: {}", item.id, item.title),
                        format!("已标记完成 {}：{}", item.id, item.title)
                    )
                );
            }
            Ok(())
        }
        TodoAction::Rm { id, json: as_json } => {
            let deleted = store.delete(&id)?;
            if !deleted {
                bail!("todo `{id}` not found");
            }
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "deleted": true,
                        "id": id,
                    }))?
                );
            } else {
                println!(
                    "{}",
                    tr!(format!("Removed todo {id}."), format!("已删除任务 {id}。"))
                );
            }
            Ok(())
        }
    }
}

fn format_item_line(item: &TodoItem) -> String {
    let mut extras = Vec::new();
    if !item.steps.is_empty() {
        let done = item.steps.iter().filter(|s| s.done).count();
        extras.push(format!("{done}/{} steps", item.steps.len()));
    }
    if let Some(ref slot) = item.session_slot {
        let agent = item.agent.as_deref().unwrap_or("agent");
        extras.push(format!("{agent}:{slot}"));
    } else if let Some(ref agent) = item.agent {
        extras.push(agent.clone());
    }
    if !item.artifact_paths.is_empty() {
        extras.push(format!("{} artifact(s)", item.artifact_paths.len()));
    }
    let suffix = if extras.is_empty() {
        String::new()
    } else {
        format!("  ({})", extras.join(" · "))
    };
    format!(
        "{}  [{} | {:<7}]  {}{}",
        item.id,
        item.priority,
        item.column.as_str(),
        item.title,
        suffix
    )
}
