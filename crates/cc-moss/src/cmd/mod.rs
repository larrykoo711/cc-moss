pub mod act;
pub mod adopt;
pub mod agy;
pub mod alias;
pub mod api_failure;
pub mod app;
pub mod archive;
pub mod ask;
pub mod ask_hook;
pub mod attach;
pub mod brain;
pub mod checkup;
pub mod close;
pub mod config;
pub mod confirm;
pub mod daemon;
pub mod debug;
pub mod deliver;
pub mod doctor;
pub mod dream;
pub mod end;
pub mod events;
pub mod files;
pub mod find;
pub mod hook;
pub mod host;
pub mod install;
pub mod interrupt;
pub mod launch;
pub mod ls;
pub mod mesh_supervisor;
pub mod moss;
pub mod moss_feedback;
pub mod moss_talk;
pub mod moss_worker;
pub mod new;
pub mod note;
pub mod peer;
pub mod proactive;
mod process_identity;
pub mod progress;
pub mod provider;
pub mod restart;
pub mod restore;
mod restore_source;
pub mod runtime;
pub mod runtime_binaries;
pub mod send;
pub mod setup;
pub mod skill;
pub mod skills;
pub mod slack;
pub mod slot_courier;
pub mod suggest;
pub mod team;
pub mod todo;
pub mod update;
pub mod wait;
pub mod watch;
pub mod web;
pub mod whoami;
pub mod working_directory;

/// `text` padded with spaces to `width` terminal columns (Chinese takes two).
pub fn pad(text: &str, width: usize) -> String {
    use unicode_width::UnicodeWidthStr;
    format!("{text}{}", " ".repeat(width.saturating_sub(text.width())))
}

/// Why a name did not pick one session, for `--json` results: a reason
/// code (`not-found` or `ambiguous`, as `style` spells codes), the
/// message, and for `ambiguous` the candidates' id prefixes.
pub struct Unresolved {
    pub ambiguous: bool,
    pub message: String,
    pub candidates: Vec<String>,
}

impl Unresolved {
    /// The reason code in a command's own spelling (`not-found` or
    /// `not_found`).
    pub fn code(&self, snake: bool) -> &'static str {
        match (self.ambiguous, snake) {
            (true, _) => "ambiguous",
            (false, true) => "not_found",
            (false, false) => "not-found",
        }
    }
}

/// [`resolve`], keeping what the result of one session says when there is
/// not exactly one.
pub fn resolve_item<'a>(
    slots: &'a [moss_core::slot::Slot],
    name: &str,
) -> Result<&'a moss_core::slot::Slot, Unresolved> {
    match moss_core::restore::resolve(slots, name) {
        Ok(s) => Ok(s),
        Err(e) => {
            let candidates = match &e {
                moss_core::restore::ResolveError::Ambiguous { candidates, .. } => {
                    candidates.clone()
                }
                _ => Vec::new(),
            };
            let ambiguous = matches!(
                e,
                moss_core::restore::ResolveError::Ambiguous { .. }
                    | moss_core::restore::ResolveError::IdentityConflict(_)
            );
            Err(Unresolved {
                ambiguous,
                message: resolve_message(&e, name),
                candidates,
            })
        }
    }
}

/// One session by name, tmux name or id prefix, with the reason in the
/// user's language when there is not exactly one.
pub fn resolve<'a>(
    slots: &'a [moss_core::slot::Slot],
    name: &str,
) -> anyhow::Result<&'a moss_core::slot::Slot> {
    moss_core::restore::resolve(slots, name).map_err(|e| anyhow::anyhow!(resolve_message(&e, name)))
}

fn resolve_message(e: &moss_core::restore::ResolveError, name: &str) -> String {
    use moss_core::restore::ResolveError;
    {
        let text = match e {
            ResolveError::NotFound(_) => tr!(
                e.to_string(),
                format!("没有叫 `{name}` 的会话（看看 `cc-moss ls --all`）")
            ),
            ResolveError::IdentityConflict(_) => tr!(
                e.to_string(),
                format!("`{name}` 既是一条记录的 id，也是另一条会话的名字；请改用唯一的 tmux 名字")
            ),
            ResolveError::Ambiguous { matches, .. } => tr!(
                e.to_string(),
                format!(
                    "`{name}` 对上了好几个会话：{}（换成括号里的 id 试试）",
                    matches.join("、")
                )
            ),
        };
        text
    }
}
