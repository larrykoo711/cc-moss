//! `cc-moss send <name> -- <text>`: type text into a session's own input,
//! as if you had typed it in its terminal. One line is typed and sent with
//! Return; several lines go in as one bracketed paste, so Claude Code takes
//! them whole instead of sending at the first newline.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use anyhow::{bail, Context, Result};
use moss_core::registry::Registry;
use moss_core::slot::Slot;
use moss_core::store_dir;
use moss_core::tmux::Socket;

pub fn run(name: &str, text: &str) -> Result<()> {
    let text = validate_text(text)?;
    let registry = Registry::open(&store_dir::registry_path())?;
    let slots = registry.slots()?;
    let slot = super::resolve(&slots, name)?;
    if crate::reconcile::slot_effective_status(slot) != moss_core::slot::Status::Running {
        bail!(tr!(
            format!("`{name}` is not running; bring it back first with `cc-moss restore {name}`"),
            format!("`{name}` 现在没在运行，先用 `cc-moss restore {name}` 把它找回来")
        ));
    }
    if slot.tmux.is_none() && super::attach::background_job(slot).is_some() {
        bail!(tr!(
            format!(
                "`{name}` runs in Claude Code's background; open it with `cc-moss attach {name}` and type there"
            ),
            format!("`{name}` 在 Claude Code 后台运行，先用 `cc-moss attach {name}` 打开它，再在里面输入")
        ));
    }
    let rename_target = text
        .trim()
        .strip_prefix("/rename ")
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(new_name) = rename_target {
        validate_rename_name(new_name)?;
    }
    send_to_slot(&store_dir::state_dir(), slot, text)?;
    // When renaming a session via `/rename <new>` (used by the macOS app and CLI),
    // immediately sync registry + tmux name so AGY (which fires no hook on `/rename`)
    // and Claude reflect the new name without waiting for the next reconcile tick.
    if let Some(new_name) = rename_target {
        let mut confirmed = true;
        if slot.agent == "agy" {
            // Give AGY a brief moment to persist the new title into
            // conversation_summaries.db before updating registry + tmux so a
            // busy AGY session that ignored `/rename` doesn't flicker back.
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
                    std::thread::sleep(std::time::Duration::from_millis(100));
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
    let Some(loc) = slot.tmux.as_ref() else {
        let label = slot.name.as_deref().unwrap_or(&slot.slot_id);
        bail!(tr!(
            format!(
                "`{label}` is not running in tmux, so there is no way to type into it from here"
            ),
            format!("`{label}` 不在 tmux 里运行，没法从这里替你输入")
        ));
    };
    let socket = Socket::Path(loc.socket.clone());
    let pane = loc.pane_id.as_str();
    let agy_slash = slot.agent == "agy" && text.trim_start().starts_with('/');
    if text.contains('\n') || agy_slash {
        // Bracketed paste avoids AGY's slash-command autocomplete popup eating
        // character-by-character `/rename ...` keystrokes.
        paste(state_dir, &socket, pane, text)?;
    } else {
        tmux(&socket, &["send-keys", "-t", pane, "-l", "--", text])?;
    }
    // A moment for the input to take the text before Return.
    let settle_ms = if agy_slash { 150 } else { 60 };
    std::thread::sleep(std::time::Duration::from_millis(settle_ms));
    tmux(&socket, &["send-keys", "-t", pane, "Enter"])?;
    Ok(())
}

/// Several lines as one bracketed paste, through a private buffer file.
fn paste(state_dir: &Path, socket: &Socket, pane: &str, text: &str) -> Result<()> {
    store_dir::ensure_private_dir(state_dir)?;
    let file = state_dir.join(format!("send-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&file);
    {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&file)
            .context("buffer file")?;
        f.write_all(text.as_bytes())?;
    }
    let buffer = format!("cc-moss-send-{}", std::process::id());
    let file_arg = file.to_string_lossy().into_owned();
    let result = tmux(socket, &["load-buffer", "-b", &buffer, "--", &file_arg]).and_then(|_| {
        let paste_res = tmux(
            socket,
            &["paste-buffer", "-p", "-d", "-b", &buffer, "-t", pane],
        );
        if paste_res.is_err() {
            let _ = tmux(socket, &["delete-buffer", "-b", &buffer]);
        }
        paste_res
    });
    let _ = std::fs::remove_file(&file);
    result
}

fn tmux(socket: &Socket, args: &[&str]) -> Result<()> {
    let out = moss_core::tmux::command()
        .args(socket.args())
        .args(args)
        .output()
        .context("running tmux")?;
    if !out.status.success() {
        bail!(
            "tmux {}: {}",
            args.first().unwrap_or(&""),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}
