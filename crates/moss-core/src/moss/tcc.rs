//! macOS TCC (`~/Documents`) `readdir` probe and guardrail against spawning
//! an EPERM-poisoned default tmux server from a TCC-less launchd daemon.
//!
//! `stat()` on `~/Documents` succeeds even without TCC permission on macOS,
//! whereas `opendir()`/`readdir()` triggers the real privacy check and fails
//! with `EPERM` (`ErrorKind::PermissionDenied`).

use std::ffi::OsString;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{mpsc, Mutex};
use std::time::Duration;

/// Debug-only override for deterministic TCC testing (`allow` | `deny` | `none`).
pub const TEST_TCC_DOCUMENTS_ENV: &str = "CC_MOSS_TEST_TCC_DOCUMENTS";

/// Maximum wait for a live macOS TCC directory probe before treating it as blocked.
///
/// On macOS 27, `opendir`/`readdir` on an ungranted TCC-protected directory
/// (`~/Documents`, `~/Library/Safari`) blocks the calling thread for 10–15 seconds
/// before aborting with `EINTR`, whereas a granted probe completes in <1 ms.
pub const TCC_PROBE_TIMEOUT: Duration = Duration::from_millis(1500);

/// Detailed outcome of probing `<home>/Documents` for macOS TCC access.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentsAccessOutcome {
    /// Directory enumerated cleanly (<1 ms).
    Allowed,
    /// Kernel rejected access immediately (`EPERM` / `EACCES`).
    Denied,
    /// Probe timed out (`>= TCC_PROBE_TIMEOUT`) or aborted with `EINTR`
    /// (`ErrorKind::Interrupted`), indicating a pending modal macOS TCC dialog
    /// or `tccd` stall blocking directory enumeration.
    BlockedTimeout,
}

impl DocumentsAccessOutcome {
    pub fn as_bool(self) -> bool {
        matches!(self, Self::Allowed)
    }
}

/// Probe whether this process can enumerate `<home>/Documents`, distinguishing
/// immediate kernel denial from a modal TCC dialog / `tccd` timeout stall.
pub fn probe_documents_access_detailed(home: &Path) -> Option<DocumentsAccessOutcome> {
    #[cfg(debug_assertions)]
    if let Ok(raw) = std::env::var(TEST_TCC_DOCUMENTS_ENV) {
        if let Some(overridden) = parse_test_override_detailed(&raw) {
            return overridden;
        }
    }
    probe_dir_detailed_with_timeout(home.join("Documents"), TCC_PROBE_TIMEOUT)
}

/// Probe `<HOME>/Documents` with detailed outcome classification.
pub fn probe_current_home_detailed() -> Option<DocumentsAccessOutcome> {
    #[cfg(debug_assertions)]
    if let Ok(raw) = std::env::var(TEST_TCC_DOCUMENTS_ENV) {
        if let Some(overridden) = parse_test_override_detailed(&raw) {
            return overridden;
        }
    }
    let home = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)?;
    probe_dir_detailed_with_timeout(home.join("Documents"), TCC_PROBE_TIMEOUT)
}

/// Probe whether this process can enumerate `<home>/Documents`.
///
/// Returns:
/// - `Some(true)` when `<home>/Documents` can be read,
/// - `Some(false)` when access is denied (`PermissionDenied` / `Interrupted` / macOS TCC EPERM)
///   or when the probe times out (indicating macOS TCC is blocking/prompting),
/// - `None` when `<home>/Documents` does not exist or another non-permission I/O error occurs.
///
/// In debug builds, `CC_MOSS_TEST_TCC_DOCUMENTS` (`allow`, `deny`, `timeout`, or `none`) overrides
/// the live filesystem probe for deterministic testing.
pub fn probe_documents_access(home: &Path) -> Option<bool> {
    probe_documents_access_detailed(home).map(DocumentsAccessOutcome::as_bool)
}

/// Probe `<HOME>/Documents` for the current process environment.
pub fn probe_current_home() -> Option<bool> {
    probe_current_home_detailed().map(DocumentsAccessOutcome::as_bool)
}

#[cfg(any(debug_assertions, test))]
fn parse_test_override_detailed(raw: &str) -> Option<Option<DocumentsAccessOutcome>> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "allow" | "true" | "1" => Some(Some(DocumentsAccessOutcome::Allowed)),
        "deny" | "false" | "0" => Some(Some(DocumentsAccessOutcome::Denied)),
        "timeout" | "blocked" => Some(Some(DocumentsAccessOutcome::BlockedTimeout)),
        "none" => Some(None),
        _ => None,
    }
}

#[cfg(test)]
fn parse_test_override(raw: &str) -> Option<Option<bool>> {
    parse_test_override_detailed(raw).map(|opt| opt.map(DocumentsAccessOutcome::as_bool))
}

/// Probe whether the current process can enumerate `dir` without blocking longer
/// than `timeout`, distinguishing immediate `PermissionDenied` from a modal
/// macOS TCC dialog timeout / `EINTR` stall.
pub fn probe_dir_detailed_with_timeout(
    dir: PathBuf,
    timeout: Duration,
) -> Option<DocumentsAccessOutcome> {
    probe_detailed_with_timeout(timeout, move || probe_dir_fs_detailed(&dir))
}

/// Probe whether the current process can enumerate `dir` without blocking longer
/// than `timeout`.
///
/// Returns:
/// - `Some(true)` when `dir` can be enumerated (typically <1 ms when granted),
/// - `Some(false)` when access is denied (`PermissionDenied` / `Interrupted`) or
///   the probe exceeds `timeout` (macOS TCC is blocking/prompting),
/// - `None` when `dir` does not exist (`NotFound`) or another non-permission I/O error occurs.
pub fn probe_dir_with_timeout(dir: PathBuf, timeout: Duration) -> Option<bool> {
    probe_dir_detailed_with_timeout(dir, timeout).map(DocumentsAccessOutcome::as_bool)
}

fn probe_detailed_with_timeout<F>(timeout: Duration, probe: F) -> Option<DocumentsAccessOutcome>
where
    F: FnOnce() -> Option<DocumentsAccessOutcome> + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("cc-moss-tcc-probe".into())
        .spawn(move || {
            let result = probe();
            let _ = tx.send(result);
        });
    if spawned.is_err() {
        return None;
    }
    match rx.recv_timeout(timeout) {
        Ok(res) => res,
        Err(mpsc::RecvTimeoutError::Timeout) => Some(DocumentsAccessOutcome::BlockedTimeout),
        Err(mpsc::RecvTimeoutError::Disconnected) => None,
    }
}

fn probe_dir_fs_detailed(dir: &Path) -> Option<DocumentsAccessOutcome> {
    match std::fs::read_dir(dir) {
        Ok(mut entries) => match entries.next() {
            Some(Err(e)) if e.kind() == io::ErrorKind::PermissionDenied => {
                Some(DocumentsAccessOutcome::Denied)
            }
            Some(Err(e)) if e.kind() == io::ErrorKind::Interrupted => {
                Some(DocumentsAccessOutcome::BlockedTimeout)
            }
            _ => Some(DocumentsAccessOutcome::Allowed),
        },
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            Some(DocumentsAccessOutcome::Denied)
        }
        // macOS 27 TCC aborts ungranted/stalled non-interactive `opendir` with EINTR
        // (`ErrorKind::Interrupted`) after waiting on a modal consent dialog.
        Err(e) if e.kind() == io::ErrorKind::Interrupted => {
            Some(DocumentsAccessOutcome::BlockedTimeout)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(_) => None,
    }
}

#[cfg(test)]
fn probe_documents_access_fs(home: &Path) -> Option<bool> {
    probe_dir_with_timeout(home.join("Documents"), TCC_PROBE_TIMEOUT)
}

#[cfg(test)]
fn probe_with_timeout<F>(timeout: Duration, probe: F) -> Option<bool>
where
    F: FnOnce() -> Option<bool> + Send + 'static,
{
    probe_detailed_with_timeout(timeout, move || {
        probe().map(|ok| {
            if ok {
                DocumentsAccessOutcome::Allowed
            } else {
                DocumentsAccessOutcome::Denied
            }
        })
    })
    .map(DocumentsAccessOutcome::as_bool)
}

/// Lexically normalize `.` and `..` components without touching the filesystem.
fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn strip_macos_private_prefix(path: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix("/private").ok()?;
    let mut normalized = PathBuf::from("/");
    normalized.push(rest);
    Some(normalized)
}

/// Returns `true` when `cwd` is `<home>/Documents`, `<home>/Desktop`, or
/// `<home>/Downloads`, or any path inside them.
///
/// Pure lexical check (zero syscalls) so checking a macOS TCC-blocked path can
/// never itself trigger a kernel `EINTR` or consent-dialog stall.
pub fn is_tcc_protected_user_dir(cwd: &Path, home: &Path) -> bool {
    const PROTECTED: [&str; 3] = ["Documents", "Desktop", "Downloads"];
    let norm_cwd = lexical_normalize(cwd);
    let norm_home = lexical_normalize(home);
    if PROTECTED
        .iter()
        .any(|dir| norm_cwd.starts_with(norm_home.join(dir)))
    {
        return true;
    }
    let alt_cwd = strip_macos_private_prefix(&norm_cwd).unwrap_or(norm_cwd);
    let alt_home = strip_macos_private_prefix(&norm_home).unwrap_or(norm_home);
    PROTECTED
        .iter()
        .any(|dir| alt_cwd.starts_with(alt_home.join(dir)))
}

/// Cached once-per-process probe of [`probe_current_home`] (1.5s bounded timeout).
///
/// Keyed by `HOME` and bypassed whenever the debug test override env
/// `CC_MOSS_TEST_TCC_DOCUMENTS` is set so unit tests never poison each other.
pub fn cached_tcc_documents_access() -> Option<bool> {
    #[cfg(debug_assertions)]
    if std::env::var_os(TEST_TCC_DOCUMENTS_ENV).is_some() {
        return probe_current_home();
    }
    static CACHE: Mutex<Option<(OsString, Option<bool>)>> = Mutex::new(None);
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty())?;
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((ref cached_home, cached_val)) = *guard {
        if *cached_home == home {
            return cached_val;
        }
    }
    let probed = probe_current_home();
    *guard = Some((home, probed));
    probed
}

/// Pure predicate: skip opening `path` when macOS TCC Documents access is denied/blocking
/// (`Some(false)`) and `path` lies under `<home>/Documents`, `<home>/Desktop`, or `<home>/Downloads`.
pub fn should_skip_tcc_path(
    path: &Path,
    home: Option<&Path>,
    tcc_documents_access: Option<bool>,
) -> bool {
    if tcc_documents_access != Some(false) {
        return false;
    }
    let Some(home) = home else {
        return false;
    };
    is_tcc_protected_user_dir(path, home)
}

/// Fast-path TCC guard: checks the pure lexical path match first (0 syscalls) and
/// only consults [`cached_tcc_documents_access`] when `path` is actually inside a
/// TCC-protected user directory.
pub fn path_blocked_by_tcc(path: &Path) -> bool {
    #[cfg(not(any(target_os = "macos", debug_assertions)))]
    {
        let _ = path;
        false
    }
    #[cfg(any(target_os = "macos", debug_assertions))]
    {
        let Some(home) = std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
        else {
            return false;
        };
        if !is_tcc_protected_user_dir(path, &home) {
            return false;
        }
        should_skip_tcc_path(path, Some(&home), cached_tcc_documents_access())
    }
}

/// Canonicalize the deepest existing ancestor of `path` and rejoin any non-existent
/// suffix, so symlinked roots (such as macOS `/tmp` -> `/private/tmp` or `/var` ->
/// `/private/var`) compare equal even when the leaf does not exist yet.
fn canonicalize_best_effort(path: &Path) -> PathBuf {
    let norm = lexical_normalize(path);
    if let Ok(canon) = std::fs::canonicalize(&norm) {
        return canon;
    }
    let mut tail = Vec::new();
    let mut cur = norm.as_path();
    while let Some(name) = cur.file_name() {
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent;
        if let Ok(mut canon) = std::fs::canonicalize(cur) {
            for part in tail.into_iter().rev() {
                canon.push(part);
            }
            return canon;
        }
    }
    norm
}

/// Whether `target` is `<home>/Documents` or a path inside it (checking both
/// lexically normalized and canonicalized forms).
pub fn path_is_under_documents(home: &Path, target: &Path) -> bool {
    let docs = home.join("Documents");
    let norm_docs = lexical_normalize(&docs);
    let norm_target = lexical_normalize(target);
    if norm_target.starts_with(&norm_docs) {
        return true;
    }
    let canon_docs = canonicalize_best_effort(&docs);
    let canon_target = canonicalize_best_effort(target);
    canon_target.starts_with(&canon_docs)
}

/// Guardrail preventing a TCC-less daemon from starting the *default* tmux server
/// for a session under `~/Documents`, which would poison the default tmux server
/// with EPERM for all subsequent sessions until `tmux kill-server`.
pub fn daemon_tmux_launch_allowed(
    home: &Path,
    target_cwd: &Path,
    custom_socket: bool,
    default_server_running: bool,
    tcc_access: Option<bool>,
) -> Result<(), String> {
    if !custom_socket
        && !default_server_running
        && tcc_access == Some(false)
        && path_is_under_documents(home, target_cwd)
    {
        return Err(format!(
            "refusing to start the default tmux server from the cc-moss daemon for {} \
             because the daemon lacks macOS Documents access (TCC). Starting default tmux \
             without TCC would poison the server with EPERM for future sessions. Start tmux \
             from your terminal first (`tmux new-session -d`), grant Full Disk Access to \
             cc-moss in System Settings > Privacy & Security, or configure an isolated \
             [tmux] socket.",
            target_cwd.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_documents_access_fs_handles_present_and_missing_dirs() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(probe_documents_access_fs(dir.path()), None);

        let docs = dir.path().join("Documents");
        std::fs::create_dir_all(&docs).unwrap();
        assert_eq!(probe_documents_access_fs(dir.path()), Some(true));

        std::fs::write(docs.join("note.txt"), "hi").unwrap();
        assert_eq!(probe_documents_access_fs(dir.path()), Some(true));
    }

    #[test]
    fn probe_with_timeout_treats_blocking_probe_as_denied() {
        let start = std::time::Instant::now();
        let res = probe_with_timeout(Duration::from_millis(30), || {
            std::thread::sleep(Duration::from_millis(250));
            Some(true)
        });
        let elapsed = start.elapsed();
        assert_eq!(res, Some(false));
        assert!(
            elapsed < Duration::from_millis(200),
            "timed-out TCC probe blocked too long: {elapsed:?}"
        );
    }

    #[test]
    fn probe_dir_with_timeout_handles_readable_missing_and_denied_dirs() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            probe_dir_with_timeout(dir.path().join("missing"), TCC_PROBE_TIMEOUT),
            None
        );

        let ok_dir = dir.path().join("ok");
        std::fs::create_dir_all(&ok_dir).unwrap();
        assert_eq!(
            probe_dir_with_timeout(ok_dir, TCC_PROBE_TIMEOUT),
            Some(true)
        );

        #[cfg(unix)]
        if unsafe { libc::geteuid() } != 0 {
            use std::os::unix::fs::PermissionsExt;
            let denied = dir.path().join("denied");
            std::fs::create_dir_all(&denied).unwrap();
            std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o000)).unwrap();
            let result = probe_dir_with_timeout(denied.clone(), TCC_PROBE_TIMEOUT);
            std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(result, Some(false));
        }
    }

    #[test]
    fn parse_test_override_supports_allow_deny_timeout_none() {
        assert_eq!(parse_test_override("allow"), Some(Some(true)));
        assert_eq!(parse_test_override("ALLOW"), Some(Some(true)));
        assert_eq!(parse_test_override("deny"), Some(Some(false)));
        assert_eq!(parse_test_override("timeout"), Some(Some(false)));
        assert_eq!(
            parse_test_override_detailed("timeout"),
            Some(Some(DocumentsAccessOutcome::BlockedTimeout))
        );
        assert_eq!(
            parse_test_override_detailed("deny"),
            Some(Some(DocumentsAccessOutcome::Denied))
        );
        assert_eq!(parse_test_override("none"), Some(None));
        assert_eq!(parse_test_override("invalid"), None);

        // Timed-out probe classifies as BlockedTimeout rather than Denied.
        let timed_out = probe_detailed_with_timeout(Duration::from_millis(20), || {
            std::thread::sleep(Duration::from_millis(120));
            Some(DocumentsAccessOutcome::Allowed)
        });
        assert_eq!(timed_out, Some(DocumentsAccessOutcome::BlockedTimeout));
    }

    #[test]
    fn path_is_under_documents_handles_nested_siblings_parent_and_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let docs = home.join("Documents");
        let proj = docs.join("project");
        let sibling = home.join("DocumentsBackup/project");
        let desktop = home.join("Desktop");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&sibling).unwrap();
        std::fs::create_dir_all(&desktop).unwrap();

        assert!(path_is_under_documents(&home, &docs));
        assert!(path_is_under_documents(&home, &proj));
        assert!(path_is_under_documents(
            &home,
            &proj.join("nonexistent/sub")
        ));
        assert!(!path_is_under_documents(&home, &sibling));
        assert!(!path_is_under_documents(&home, &desktop));
        assert!(!path_is_under_documents(&home, &docs.join("../Desktop")));

        // Symlinked alias to the home still resolves under Documents.
        let link_home = dir.path().join("home-link");
        std::os::unix::fs::symlink(&home, &link_home).unwrap();
        assert!(path_is_under_documents(&link_home, &proj));
        assert!(path_is_under_documents(
            &home,
            &link_home.join("Documents/project")
        ));
    }

    #[test]
    fn daemon_tmux_launch_guardrail_blocks_only_tccless_default_server_creation() {
        let home = Path::new("/Users/tester");
        let under_docs = Path::new("/Users/tester/Documents/app");
        let outside_docs = Path::new("/Users/tester/code/app");

        // Blocked: default socket, no running server, TCC denied, under Documents.
        let err = daemon_tmux_launch_allowed(home, under_docs, false, false, Some(false))
            .expect_err("must block TCC-less daemon default tmux creation");
        assert!(err.contains("TCC"), "{err}");
        assert!(err.contains("Full Disk Access"), "{err}");

        // Allowed when custom tmux socket is configured.
        assert!(daemon_tmux_launch_allowed(home, under_docs, true, false, Some(false)).is_ok());

        // Allowed when default tmux server is already running.
        assert!(daemon_tmux_launch_allowed(home, under_docs, false, true, Some(false)).is_ok());

        // Allowed when TCC is granted or N/A.
        assert!(daemon_tmux_launch_allowed(home, under_docs, false, false, Some(true)).is_ok());
        assert!(daemon_tmux_launch_allowed(home, under_docs, false, false, None).is_ok());

        // Allowed when target path is outside ~/Documents.
        assert!(daemon_tmux_launch_allowed(home, outside_docs, false, false, Some(false)).is_ok());
    }
}
