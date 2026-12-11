//! Core of cc-moss: the session registry plus agent and tmux adapters.

#[cfg(not(unix))]
compile_error!("cc-moss supports macOS and Linux only");

pub mod active_tasks;
pub mod agent;
pub mod agy_hooks_json;
pub mod aliases;
pub mod archive;
pub mod ask;
pub mod brain;
pub mod command;
pub mod config;
pub mod daemon;
pub mod event;
pub mod host;
pub mod host_rex;
pub mod launch_args;
pub mod managed_block;
pub mod moss;
pub mod naming;
pub mod platform;
pub mod proactive;
pub mod proc;
pub mod process_binding;
pub mod provider;
pub mod registry;
pub mod restore;
pub mod sandbox;
pub mod search;
pub mod settings_json;
pub mod skills_user;
pub mod slack;
pub mod slot;
pub mod stale_binary;
pub mod status;
pub mod store_dir;
pub mod team;
pub mod tmux;
pub mod todos;
pub mod transcript;
pub mod trash;
pub mod update;
pub mod watch;
pub mod working_directory;
pub mod worktree;
