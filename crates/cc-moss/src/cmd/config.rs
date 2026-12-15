//! `cc-moss config get|set`: read and change the few settings that apps and
//! scripts may touch (today only `ui.language`). `set` edits `config.toml`
//! in place, keeping comments and everything else, and writes it atomically.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::process::ExitCode;

use anyhow::{bail, Context};
use moss_core::config::{self, config_path, Config, SettingError, KEYS};
use serde_json::{json, Value};

use super::files::{self, read_optional};

struct ConfigLockGuard(File);

impl Drop for ConfigLockGuard {
    fn drop(&mut self) {
        // SAFETY: `self.0` holds a live open file descriptor owned by this guard.
        unsafe {
            libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

fn acquire_config_lock(config_file: &Path) -> anyhow::Result<ConfigLockGuard> {
    let dir = config_file
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)
        .with_context(|| format!("cannot create config directory {}", dir.display()))?;
    let lock_path = dir.join(".config.toml.lock");
    if let Ok(meta) = std::fs::symlink_metadata(&lock_path) {
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            bail!("refusing non-file config lock at {}", lock_path.display());
        }
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(&lock_path)
        .with_context(|| format!("cannot open config lock {}", lock_path.display()))?;
    let meta = file
        .metadata()
        .with_context(|| format!("cannot stat config lock {}", lock_path.display()))?;
    if !meta.file_type().is_file() {
        bail!("refusing non-file config lock at {}", lock_path.display());
    }
    loop {
        // SAFETY: `file` is a valid open file descriptor.
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        if rc == 0 {
            return Ok(ConfigLockGuard(file));
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return Err(err).with_context(|| format!("cannot lock {}", lock_path.display()));
    }
}

pub const JSON_SCHEMA: u32 = 1;

pub enum Action {
    Get {
        key: String,
        json: bool,
    },
    Set {
        key: String,
        value: String,
        json: bool,
    },
}

/// Why `get` or `set` said no, with a code the app can act on.
struct Failure {
    code: &'static str,
    message: String,
}

impl Failure {
    fn new(code: &'static str, message: impl Into<String>) -> Failure {
        Failure {
            code,
            message: message.into(),
        }
    }

    fn other(e: anyhow::Error) -> Failure {
        Failure::new("error", format!("{e:#}"))
    }

    fn setting(e: SettingError, key: &str, value: &str) -> Failure {
        match e {
            SettingError::UnknownKey => {
                let known = KEYS.join(", ");
                Failure::new(
                    "unknown_key",
                    tr!(
                        format!(
                            "`{key}` is not a setting cc-moss config knows; known keys: {known}"
                        ),
                        format!("cc-moss config 不认识 `{key}`；目前能用的键：{known}")
                    ),
                )
            }
            SettingError::ReadOnly => Failure::new(
                "read_only",
                tr!(
                    format!("`{key}` can only be read here; change it in config.toml"),
                    format!("`{key}` 在这里只能查看；要改就编辑 config.toml")
                ),
            ),
            SettingError::BadValue(allowed) => {
                let allowed = allowed.join(", ");
                Failure::new(
                    "bad_value",
                    tr!(
                        format!("`{value}` is not a value for {key}; use one of: {allowed}"),
                        format!("{key} 不能设为 `{value}`；可以用：{allowed}")
                    ),
                )
            }
        }
    }
}

pub fn run(action: Action) -> ExitCode {
    let (json, result) = match action {
        Action::Get { key, json } => (json, get(&key, json)),
        Action::Set { key, value, json } => (json, set(&key, &value, json)),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(f) => {
            if json {
                print_json(&json!({
                    "schema": JSON_SCHEMA,
                    "ok": false,
                    "code": f.code,
                    "error": f.message,
                }));
            } else {
                eprintln!("cc-moss: {}", f.message);
            }
            ExitCode::FAILURE
        }
    }
}

fn print_json(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

fn print_value(key: &str, value: &str) {
    print_json(&json!({
        "schema": JSON_SCHEMA,
        "ok": true,
        "key": key,
        "value": value,
    }));
}

fn get(key: &str, as_json: bool) -> Result<(), Failure> {
    // An unknown key is refused before the file is read.
    config::get_setting(&Config::default(), key).map_err(|e| Failure::setting(e, key, ""))?;
    let config = Config::load().map_err(|e| Failure::new("config", format!("{e:#}")))?;
    let value = config::get_setting(&config, key).map_err(|e| Failure::setting(e, key, ""))?;
    if as_json {
        print_value(key, &value);
    } else {
        println!("{value}");
    }
    Ok(())
}

fn set(key: &str, value: &str, as_json: bool) -> Result<(), Failure> {
    let state_dir = if std::env::var_os("CC_MOSS_STATE_DIR").is_some_and(|v| !v.is_empty()) {
        moss_core::store_dir::state_dir()
    } else {
        super::daemon::state()
    };
    super::proactive::refuse_any_agent_role(&state_dir, "modify cc-moss config (`config set`)")
        .map_err(|e| Failure::new("forbidden", format!("{e:#}")))?;
    let value = config::check_setting(key, value).map_err(|e| Failure::setting(e, key, value))?;
    // Through any symlink a dotfile manager made, as `alias add` does.
    let path = config_path();
    let path = std::fs::canonicalize(&path).unwrap_or(path);
    let _lock = acquire_config_lock(&path).map_err(Failure::other)?;
    let original = read_optional(&path).map_err(Failure::other)?;
    let text = config::set_in_text(original.as_deref().unwrap_or(""), key, &value)
        .map_err(|e| Failure::new("config", format!("{}: {e:#}", path.display())))?;
    if original.as_deref() != Some(text.as_str()) {
        files::write_atomically(&path, text.as_bytes()).map_err(Failure::other)?;
    }
    if as_json {
        print_value(key, &value);
    } else {
        println!(
            "{}",
            tr!(
                format!("{key} is now {value}. cc-moss uses it from the next run."),
                format!("{key} 已设为 {value}，cc-moss 下次运行时生效。")
            )
        );
    }
    Ok(())
}

/// Set `key` to `value` in the config file at `path` for another command
/// (`moss stop`, which writes the daemon's), the same way `config set` does.
pub fn store_at(path: &std::path::Path, key: &str, value: &str) -> anyhow::Result<()> {
    let value = config::check_setting(key, value)
        .map_err(|_| anyhow::anyhow!("bad setting {key}={value}"))?;
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let _lock = acquire_config_lock(&path)?;
    let original = read_optional(&path)?;
    let text = config::set_in_text(original.as_deref().unwrap_or(""), key, &value)
        .map_err(|e| anyhow::anyhow!("{}: {e:#}", path.display()))?;
    if original.as_deref() != Some(text.as_str()) {
        files::write_atomically(&path, text.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_store_at_serializes_without_losing_updates_or_temp_collisions() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");

        let handles: Vec<_> = (0..8)
            .map(|i| {
                let path = cfg_path.clone();
                std::thread::spawn(move || {
                    for j in 0..8 {
                        let key = if (i + j) % 2 == 0 {
                            "ui.language"
                        } else {
                            "moss.mode"
                        };
                        let val = if key == "ui.language" {
                            if j % 2 == 0 {
                                "en"
                            } else {
                                "zh"
                            }
                        } else if j % 2 == 0 {
                            "steward"
                        } else {
                            "host"
                        };
                        store_at(&path, key, val).expect("concurrent store_at must succeed");
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }

        // Resulting config.toml must be valid TOML containing both sections and zero leftover tmp files.
        let loaded = Config::load_from(&cfg_path).expect("config.toml must parse cleanly");
        let _ = loaded;
        let raw = std::fs::read_to_string(&cfg_path).unwrap();
        assert!(raw.contains("[ui]"), "missing [ui] section:\n{raw}");
        assert!(raw.contains("[moss]"), "missing [moss] section:\n{raw}");
        for entry in std::fs::read_dir(dir.path()).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            assert!(
                !name.ends_with(".tmp"),
                "leftover temp file after concurrent writes: {name}"
            );
        }
    }
}
