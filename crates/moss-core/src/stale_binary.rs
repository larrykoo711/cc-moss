//! Detect running runtime processes (`agy`, `claude`, `tmux`) whose on-disk
//! executable has been replaced or unlinked by an in-place/versioned update.
//!
//! On macOS, an auto-updater (such as `agy` rotating `antigravity.<ts>.old` and
//! unlinking the previous `.old`, `claude` pruning `~/.local/share/claude/versions/*`,
//! or `brew upgrade && brew cleanup` removing `/opt/homebrew/Cellar/tmux/<old>`)
//! can delete the binary backing a long-running process. When `sandboxd`/`tccd`
//! later re-validates that process for `~/Documents`, `proc_pidpath_audittoken()`
//! fails with `ENOENT`, which can poison the parent `tmux` server's macOS System
//! Policy cache with `EPERM` for every session inside it.
//!
//! This module uses kernel PID path lookup (`proc_pidpath` on macOS,
//! `/proc/<pid>/exe` on Linux) with zero external subprocesses (`lsof`),
//! classifying each live process as:
//! - `current`: running the current on-disk binary (same `(dev, ino)` or canonical path),
//! - `outdated`: running an older binary still present on disk (e.g. `.old` or an older
//!   versioned binary) that a subsequent update/cleanup may unlink,
//! - `unlinked`: the binary backing the live process no longer exists on disk (critical
//!   macOS TCC risk),
//! - `unknown`: process exited, owned by another user, or kernel query unavailable.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::os::unix::ffi::OsStrExt;

use serde::Serialize;

/// Health state of a running process's executable relative to what is installed on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BinaryState {
    Current,
    Outdated,
    Unlinked,
    Unknown,
}

impl BinaryState {
    pub fn as_str(self) -> &'static str {
        match self {
            BinaryState::Current => "current",
            BinaryState::Outdated => "outdated",
            BinaryState::Unlinked => "unlinked",
            BinaryState::Unknown => "unknown",
        }
    }

    /// True when restarting the process would move it onto the current binary.
    pub fn is_stale(self) -> bool {
        matches!(self, BinaryState::Outdated | BinaryState::Unlinked)
    }
}

/// Result of inspecting one live runtime process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BinaryObservation {
    pub pid: u32,
    pub runtime: String,
    pub state: BinaryState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_path: Option<String>,
}

/// Raw result of asking the OS kernel for a PID's executable path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PidPath {
    Found(PathBuf),
    /// Confirmed alive (same user, non-zombie), yet the kernel reports `ENOENT`
    /// (macOS `proc_pidpath`) or `" (deleted)"` (Linux `/proc/<pid>/exe`).
    Unlinked,
    /// Process gone, permission denied, or unsupported platform.
    Unavailable,
}

/// Resolve a configured or PATH-discovered command (`agy`, `claude`, `tmux`) to
/// the real underlying executable on disk:
/// 1. Follow symlinks (`fs::canonicalize`).
/// 2. If the file is a small shell wrapper (`#!` script, e.g. Homebrew's
///    `.homebrew-command-wrappers/agy` containing `exec "/opt/homebrew/Caskroom/..."`),
///    extract and canonicalize the `exec` target binary.
pub fn resolve_current_executable(path: &Path) -> Option<PathBuf> {
    let canon = fs::canonicalize(path).ok()?;
    let meta = fs::metadata(&canon).ok()?;
    if !meta.is_file() {
        return None;
    }
    if meta.len() <= 16 * 1024 {
        if let Ok(bytes) = fs::read(&canon) {
            if bytes.starts_with(b"#!") {
                if let Some(target) = parse_wrapper_exec_target(&String::from_utf8_lossy(&bytes)) {
                    if let Ok(resolved) = fs::canonicalize(&target) {
                        if resolved.is_file() {
                            return Some(resolved);
                        }
                    }
                }
            }
        }
    }
    Some(canon)
}

/// Parse an `exec "/abs/path/to/bin" ...` (or single-quoted / unquoted absolute
/// path) line from a small command wrapper script such as Homebrew's
/// `.homebrew-command-wrappers/agy`.
pub fn parse_wrapper_exec_target(script: &str) -> Option<PathBuf> {
    for line in script.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        // Locate standalone `exec` token (may follow inline VAR=VAL assignments).
        // Scan raw UTF-8 bytes so multi-byte characters (e.g. box drawing or CJK)
        // never trigger a non-char-boundary slice panic; `b"exec"` + ASCII whitespace
        // guarantees `after_idx` lands on a valid UTF-8 boundary.
        let bytes = trimmed.as_bytes();
        let mut idx = 0;
        while idx < bytes.len() {
            if bytes[idx..].starts_with(b"exec") {
                let before_ok = idx == 0 || bytes[idx - 1].is_ascii_whitespace();
                let after_idx = idx + 4;
                let after_ok = after_idx < bytes.len() && bytes[after_idx].is_ascii_whitespace();
                if before_ok && after_ok {
                    let rest = trimmed[after_idx..].trim_start();
                    // Skip optional `--` separator if present.
                    let rest = if let Some(after_dash) = rest.strip_prefix("--") {
                        if after_dash.starts_with(char::is_whitespace) {
                            after_dash.trim_start()
                        } else {
                            rest
                        }
                    } else {
                        rest
                    };
                    if let Some(candidate) = extract_shell_token(rest) {
                        if candidate.starts_with('/') {
                            return Some(PathBuf::from(candidate));
                        }
                    }
                }
            }
            idx += 1;
        }
    }
    None
}

fn extract_shell_token(s: &str) -> Option<&str> {
    if let Some(rest) = s.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some(&rest[..end]);
    }
    if let Some(rest) = s.strip_prefix('\'') {
        let end = rest.find('\'')?;
        return Some(&rest[..end]);
    }
    let end = s.find(char::is_whitespace).unwrap_or(s.len());
    let tok = &s[..end];
    (!tok.is_empty()).then_some(tok)
}

/// True when a running path's filename looks like an in-place updater backup
/// (e.g. `antigravity.1796910265377699000.old`).
pub fn is_old_backup_filename(path: &Path) -> bool {
    path.file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|name| name.ends_with(".old"))
}

/// True when a `tmux` path resides inside a versioned Homebrew Cellar directory
/// (`/Cellar/tmux/<ver>/bin/tmux`), where macOS ad-hoc TCC Full Disk Access
/// grants are pinned to the exact Cellar path and CDHash.
pub fn is_homebrew_cellar_tmux(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.contains("/Cellar/tmux/")
}

/// Classify `running` against `expected` on-disk executable.
pub fn classify_paths(running: &PidPath, expected: Option<&Path>) -> BinaryState {
    match running {
        PidPath::Unavailable => BinaryState::Unknown,
        PidPath::Unlinked => BinaryState::Unlinked,
        PidPath::Found(run_path) => {
            let Ok(run_meta) = fs::metadata(run_path) else {
                return BinaryState::Unlinked;
            };
            if is_old_backup_filename(run_path) {
                return BinaryState::Outdated;
            }
            if let Some(exp_path) = expected {
                if let Ok(exp_meta) = fs::metadata(exp_path) {
                    if run_meta.dev() == exp_meta.dev() && run_meta.ino() == exp_meta.ino() {
                        return BinaryState::Current;
                    }
                    let run_canon = fs::canonicalize(run_path).ok();
                    let exp_canon = fs::canonicalize(exp_path).ok();
                    if run_canon.is_some() && run_canon == exp_canon {
                        return BinaryState::Current;
                    }
                    return BinaryState::Outdated;
                }
            }
            BinaryState::Current
        }
    }
}

/// Inspect a live process `pid` for `runtime` (`"agy"`, `"claude"`, `"tmux"`)
/// against the resolved `expected_bin` on disk.
pub fn inspect_pid(pid: u32, runtime: &str, expected_bin: Option<&Path>) -> BinaryObservation {
    let running = pid_executable_path(pid);
    let state = classify_paths(&running, expected_bin);
    let running_path = match running {
        PidPath::Found(p) => Some(p.to_string_lossy().into_owned()),
        _ => None,
    };
    BinaryObservation {
        pid,
        runtime: runtime.to_string(),
        state,
        running_path,
        expected_path: expected_bin.map(|p| p.to_string_lossy().into_owned()),
    }
}

/// Ask the OS kernel for the executable path backing `pid`.
#[cfg(target_os = "macos")]
pub fn pid_executable_path(pid: u32) -> PidPath {
    let Ok(raw) = libc::pid_t::try_from(pid) else {
        return PidPath::Unavailable;
    };
    if !same_user_live_non_zombie(raw) {
        return PidPath::Unavailable;
    }
    // macOS `PROC_PIDPATHINFO_MAXSIZE` is `4 * MAXPATHLEN` (4096 bytes).
    let mut buf = vec![0u8; 4096];
    // SAFETY: `buf` has valid writable memory of `buf.len()` bytes.
    let rc = unsafe { libc::proc_pidpath(raw, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if rc > 0 {
        let len = (rc as usize).min(buf.len());
        let slice = &buf[..len];
        let trimmed = slice
            .iter()
            .position(|&b| b == 0)
            .map_or(slice, |n| &slice[..n]);
        if trimmed.is_empty() {
            return PidPath::Unavailable;
        }
        return PidPath::Found(PathBuf::from(OsStr::from_bytes(trimmed)));
    }
    let err = std::io::Error::last_os_error().raw_os_error();
    if err == Some(libc::ENOENT) && same_user_live_non_zombie(raw) {
        return PidPath::Unlinked;
    }
    PidPath::Unavailable
}

#[cfg(target_os = "macos")]
fn same_user_live_non_zombie(pid: libc::pid_t) -> bool {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: `info` is a valid zeroed `proc_bsdinfo` of `size` bytes.
    let got = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    if got != size || info.pbi_status == libc::SZOMB {
        return false;
    }
    // SAFETY: `geteuid()` has no preconditions.
    let euid = unsafe { libc::geteuid() };
    info.pbi_uid == euid
}

#[cfg(target_os = "linux")]
pub fn pid_executable_path(pid: u32) -> PidPath {
    if !crate::proc::may_be_running(pid) {
        return PidPath::Unavailable;
    }
    match fs::read_link(format!("/proc/{pid}/exe")) {
        Ok(target) => {
            if target.to_string_lossy().ends_with(" (deleted)") {
                PidPath::Unlinked
            } else {
                PidPath::Found(target)
            }
        }
        Err(_) => PidPath::Unavailable,
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn pid_executable_path(_pid: u32) -> PidPath {
    PidPath::Unavailable
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn parses_homebrew_agy_wrapper_exec_target() {
        let script = "#!/bin/bash\nAGY_CLI_DISABLE_AUTO_UPDATE=\"true\" exec \"/opt/homebrew/Caskroom/antigravity-cli/1.5.13,5999302598852608/antigravity\"  \"$@\"\n";
        assert_eq!(
            parse_wrapper_exec_target(script),
            Some(PathBuf::from(
                "/opt/homebrew/Caskroom/antigravity-cli/1.5.13,5999302598852608/antigravity"
            ))
        );
    }

    #[test]
    fn parses_single_quoted_and_unquoted_exec_targets() {
        assert_eq!(
            parse_wrapper_exec_target("#!/bin/sh\nexec '/usr/local/bin/claude' \"$@\"\n"),
            Some(PathBuf::from("/usr/local/bin/claude"))
        );
        assert_eq!(
            parse_wrapper_exec_target("#!/bin/sh\nexec -- /opt/homebrew/bin/tmux \"$@\"\n"),
            Some(PathBuf::from("/opt/homebrew/bin/tmux"))
        );
        assert_eq!(
            parse_wrapper_exec_target("#!/bin/sh\n# exec /ignored\necho hi\n"),
            None
        );
    }

    #[test]
    fn resolve_current_executable_follows_symlink_and_wrapper() {
        let dir = TempDir::new().unwrap();
        let real_bin = dir.path().join("antigravity");
        fs::write(&real_bin, b"\xCF\xFA\xED\xFEfake-macho").unwrap();
        let wrapper = dir.path().join("agy-wrapper");
        fs::write(
            &wrapper,
            format!(
                "#!/bin/bash\nFOO=1 exec \"{}\" \"$@\"\n",
                real_bin.display()
            ),
        )
        .unwrap();
        let link = dir.path().join("agy");
        std::os::unix::fs::symlink(&wrapper, &link).unwrap();

        let resolved = resolve_current_executable(&link).unwrap();
        assert_eq!(resolved, fs::canonicalize(&real_bin).unwrap());
    }

    #[test]
    fn classify_paths_distinguishes_current_outdated_old_and_unlinked() {
        let dir = TempDir::new().unwrap();
        let v1 = dir.path().join("2.1.340");
        let v2 = dir.path().join("2.1.345");
        let old = dir.path().join("antigravity.1796910265.old");
        let missing = dir.path().join("deleted.old");
        fs::write(&v1, b"v1").unwrap();
        fs::write(&v2, b"v2").unwrap();
        fs::write(&old, b"old").unwrap();

        assert_eq!(
            classify_paths(&PidPath::Found(v2.clone()), Some(&v2)),
            BinaryState::Current
        );
        assert_eq!(
            classify_paths(&PidPath::Found(v1.clone()), Some(&v2)),
            BinaryState::Outdated
        );
        assert_eq!(
            classify_paths(&PidPath::Found(old.clone()), Some(&old)),
            BinaryState::Outdated,
            ".old backup filename is always outdated even if expected matches"
        );
        assert_eq!(
            classify_paths(&PidPath::Found(missing), Some(&v2)),
            BinaryState::Unlinked
        );
        assert_eq!(
            classify_paths(&PidPath::Unlinked, Some(&v2)),
            BinaryState::Unlinked
        );
        assert_eq!(
            classify_paths(&PidPath::Unavailable, Some(&v2)),
            BinaryState::Unknown
        );
    }

    #[test]
    fn inspect_self_pid_is_current() {
        let me = std::env::current_exe().unwrap();
        let obs = inspect_pid(std::process::id(), "test", Some(&me));
        assert_eq!(obs.state, BinaryState::Current, "obs={obs:?}");
        assert!(obs.running_path.is_some());
    }

    #[test]
    fn parses_wrapper_with_multibyte_utf8_without_panicking() {
        let script = "#!/bin/bash\nprintf '────────\\n❯ 中文\\n'\nexec \"/opt/homebrew/bin/real-bin\" \"$@\"\n";
        assert_eq!(
            parse_wrapper_exec_target(script),
            Some(PathBuf::from("/opt/homebrew/bin/real-bin"))
        );
        let no_exec = "#!/bin/bash\nprintf '────────\\n❯ 中文\\n'\n";
        assert_eq!(parse_wrapper_exec_target(no_exec), None);
    }

    #[test]
    fn homebrew_cellar_tmux_helper_matches_cellar_paths() {
        assert!(is_homebrew_cellar_tmux(Path::new(
            "/opt/homebrew/Cellar/tmux/3.8/bin/tmux"
        )));
        assert!(!is_homebrew_cellar_tmux(Path::new("/usr/bin/tmux")));
    }
}
