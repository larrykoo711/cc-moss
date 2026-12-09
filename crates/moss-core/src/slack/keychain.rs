//! Credential storage for Slack Bot (`xoxb-...`) and App (`xapp-...`) tokens.
//!
//! - Production uses macOS Keychain via `/usr/bin/security` under service
//!   `"cc-moss.slack"`, accounts `"bot_token"` and `"app_token"`.
//! - Writes pass secrets exclusively through `security -i` stdin so tokens
//!   never appear in `argv` / process listings.
//! - Exit code `36` (`errSecInteractionNotAllowed`, locked Keychain) is
//!   explicitly mapped to [`SecretError::Locked`] and NEVER treated as
//!   [`SecretError::NotFound`] or allowed to clear saved credentials.
//! - Debug builds support `CC_MOSS_SLACK_TEST_SECRETS_FILE` ([`FileSecretStore`])
//!   so tests never touch the real macOS login Keychain.

use std::collections::BTreeMap;
use std::fmt;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::slack::{is_valid_app_token, is_valid_bot_token, redact_text};

/// Keychain service name for cc-moss Slack credentials.
pub const SERVICE: &str = "cc-moss.slack";
/// Keychain account name for the Slack Bot OAuth token (`xoxb-...`).
pub const ACCOUNT_BOT_TOKEN: &str = "bot_token";
/// Keychain account name for the Slack App-Level Socket Mode token (`xapp-...`).
pub const ACCOUNT_APP_TOKEN: &str = "app_token";

/// macOS `security(1)` exit code for `errSecInteractionNotAllowed` (locked Keychain).
pub const EXIT_KEYCHAIN_LOCKED: i32 = 36;
/// macOS `security(1)` exit code for `errSecItemNotFound`.
pub const EXIT_ITEM_NOT_FOUND: i32 = 44;

/// Debug-only environment variable pointing to a file-backed test secret store.
pub const TEST_SECRETS_FILE_ENV: &str = "CC_MOSS_SLACK_TEST_SECRETS_FILE";
/// Debug-only environment variable that panics if a test tries to call real `/usr/bin/security`.
pub const FORBID_KEYCHAIN_ENV: &str = "CC_MOSS_FORBID_KEYCHAIN";

/// Pair of Slack tokens stored in Keychain.
#[derive(Clone, PartialEq, Eq)]
pub struct SlackTokens {
    pub bot_token: String,
    pub app_token: String,
}

impl fmt::Debug for SlackTokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SlackTokens")
            .field("bot_token", &"[REDACTED]")
            .field("app_token", &"[REDACTED]")
            .finish()
    }
}

/// Errors returned by [`SecretStore`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretError {
    /// No credential is stored for the requested account.
    NotFound,
    /// The macOS login Keychain is locked (`errSecInteractionNotAllowed` / exit 36).
    /// Callers MUST NOT treat this as missing or overwrite/clear saved credentials.
    Locked,
    /// Any other I/O or validation error (always redacted).
    Io(String),
}

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecretError::NotFound => write!(f, "Slack credentials not found in Keychain"),
            SecretError::Locked => write!(
                f,
                "macOS Keychain is locked (errSecInteractionNotAllowed / exit 36); unlock login Keychain in desktop session"
            ),
            SecretError::Io(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for SecretError {}

/// Abstract secret storage backend (Keychain in production, file/memory in tests).
pub trait SecretStore: Send + Sync {
    fn get(&self, account: &str) -> Result<String, SecretError>;
    fn set(&self, account: &str, secret: &str) -> Result<(), SecretError>;
    fn delete(&self, account: &str) -> Result<(), SecretError>;
}

/// Load both Bot and App tokens from `store`.
/// Propagates [`SecretError::Locked`] immediately if either read hits a locked Keychain.
pub fn load_tokens(store: &dyn SecretStore) -> Result<SlackTokens, SecretError> {
    let bot_token = store.get(ACCOUNT_BOT_TOKEN)?;
    let app_token = store.get(ACCOUNT_APP_TOKEN)?;
    Ok(SlackTokens {
        bot_token,
        app_token,
    })
}

/// Validate and store both Bot and App tokens in `store`.
pub fn save_tokens(store: &dyn SecretStore, tokens: &SlackTokens) -> Result<(), SecretError> {
    let bot = tokens.bot_token.trim();
    let app = tokens.app_token.trim();
    if !is_valid_bot_token(bot) {
        return Err(SecretError::Io(
            "invalid bot_token format (expected xoxb-...)".into(),
        ));
    }
    if !is_valid_app_token(app) {
        return Err(SecretError::Io(
            "invalid app_token format (expected xapp-...)".into(),
        ));
    }
    store.set(ACCOUNT_BOT_TOKEN, bot)?;
    store.set(ACCOUNT_APP_TOKEN, app)?;
    Ok(())
}

/// Remove both Bot and App tokens from `store`.
/// Preserves [`SecretError::Locked`] without silently succeeding.
pub fn delete_tokens(store: &dyn SecretStore) -> Result<(), SecretError> {
    store.delete(ACCOUNT_BOT_TOKEN)?;
    store.delete(ACCOUNT_APP_TOKEN)?;
    Ok(())
}

/// Select the default [`SecretStore`]:
/// - In debug builds with `CC_MOSS_SLACK_TEST_SECRETS_FILE` set, uses [`FileSecretStore`].
/// - Otherwise uses [`MacKeychainStore`] for service `"cc-moss.slack"`.
pub fn default_store() -> Box<dyn SecretStore> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os(TEST_SECRETS_FILE_ENV).filter(|v| !v.is_empty()) {
        return Box::new(FileSecretStore::new(PathBuf::from(path)));
    }
    Box::new(MacKeychainStore::new())
}

/// Classify a `/usr/bin/security` exit code and stderr into [`SecretError`].
///
/// Crucially distinguishes exit `36` (`errSecInteractionNotAllowed`) as
/// [`SecretError::Locked`] from exit `44` (`errSecItemNotFound`) as
/// [`SecretError::NotFound`].
pub fn classify_security_exit(code: Option<i32>, stderr: &str) -> SecretError {
    let lower = stderr.to_ascii_lowercase();
    if code == Some(EXIT_KEYCHAIN_LOCKED)
        || lower.contains("user interaction is not allowed")
        || lower.contains("errsecinteractionnotallowed")
        || stderr.contains("-25308")
    {
        return SecretError::Locked;
    }
    if code == Some(EXIT_ITEM_NOT_FOUND)
        || lower.contains("could not be found in the keychain")
        || lower.contains("errsecitemnotfound")
        || stderr.contains("-25300")
    {
        return SecretError::NotFound;
    }
    let clean = redact_text(stderr.trim());
    let detail = if clean.is_empty() {
        format!("security command failed (exit {:?})", code)
    } else {
        format!("security command failed (exit {:?}): {clean}", code)
    };
    SecretError::Io(detail)
}

/// Build the single `security -i` interactive stdin command line for storing a password.
/// Rejects control characters or quotes that could break interactive command tokenization.
pub fn format_security_stdin_set(
    service: &str,
    account: &str,
    secret: &str,
) -> Result<String, SecretError> {
    for (field, val) in [
        ("service", service),
        ("account", account),
        ("secret", secret),
    ] {
        if val.is_empty()
            || val
                .chars()
                .any(|c| c.is_control() || c == '"' || c == '\\' || c.is_whitespace())
        {
            return Err(SecretError::Io(format!(
                "invalid characters in keychain {field}"
            )));
        }
    }
    Ok(format!(
        "add-generic-password -U -s \"{service}\" -a \"{account}\" -w \"{secret}\"\n"
    ))
}

/// macOS Keychain secret store backed by `/usr/bin/security`.
#[derive(Debug, Clone)]
pub struct MacKeychainStore {
    service: String,
    security_bin: PathBuf,
}

impl Default for MacKeychainStore {
    fn default() -> Self {
        Self::new()
    }
}

impl MacKeychainStore {
    pub fn new() -> Self {
        Self {
            service: SERVICE.to_string(),
            security_bin: PathBuf::from("/usr/bin/security"),
        }
    }

    /// Construct with a custom `security` binary path (for isolated unit tests).
    pub fn with_binary(service: impl Into<String>, security_bin: impl Into<PathBuf>) -> Self {
        Self {
            service: service.into(),
            security_bin: security_bin.into(),
        }
    }

    fn check_forbid_real_keychain(&self) {
        if cfg!(debug_assertions)
            && self.security_bin == Path::new("/usr/bin/security")
            && std::env::var_os(FORBID_KEYCHAIN_ENV).is_some()
        {
            panic!(
                "a test attempted to access real macOS Keychain (/usr/bin/security) while {FORBID_KEYCHAIN_ENV} is set"
            );
        }
    }
}

impl SecretStore for MacKeychainStore {
    fn get(&self, account: &str) -> Result<String, SecretError> {
        self.check_forbid_real_keychain();
        let output = Command::new(&self.security_bin)
            .args([
                "find-generic-password",
                "-s",
                &self.service,
                "-a",
                account,
                "-w",
            ])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| SecretError::Io(format!("cannot run security: {e}")))?;
        if output.status.success() {
            let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if value.is_empty() {
                return Err(SecretError::NotFound);
            }
            return Ok(value);
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(classify_security_exit(output.status.code(), &stderr))
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), SecretError> {
        self.check_forbid_real_keychain();
        let cmd_line = format_security_stdin_set(&self.service, account, secret)?;
        // Pass token ONLY via `security -i` stdin; NEVER in argv!
        let mut child = Command::new(&self.security_bin)
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| SecretError::Io(format!("cannot run security -i: {e}")))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(cmd_line.as_bytes())
                .map_err(|e| SecretError::Io(format!("cannot write security -i stdin: {e}")))?;
        }
        let output = child
            .wait_with_output()
            .map_err(|e| SecretError::Io(format!("cannot wait on security -i: {e}")))?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        // `security -i` may exit 0 even when an interactive command fails, writing
        // `security: SecKeychainItem...` to stderr. Inspect both status and stderr!
        if !output.status.success() || stderr.contains("security:") {
            return Err(classify_security_exit(output.status.code(), &stderr));
        }
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), SecretError> {
        self.check_forbid_real_keychain();
        let output = Command::new(&self.security_bin)
            .args([
                "delete-generic-password",
                "-s",
                &self.service,
                "-a",
                account,
            ])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| SecretError::Io(format!("cannot run security: {e}")))?;
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        match classify_security_exit(output.status.code(), &stderr) {
            SecretError::NotFound => Ok(()),
            other => Err(other),
        }
    }
}

/// JSON structure persisted by [`FileSecretStore`] (test/debug backend only).
#[derive(Debug, Default, Serialize, Deserialize)]
struct TestSecretFile {
    #[serde(default)]
    locked: bool,
    #[serde(default)]
    secrets: BTreeMap<String, String>,
}

/// File-backed [`SecretStore`] strictly for isolated debug/integration tests.
#[derive(Debug, Clone)]
pub struct FileSecretStore {
    path: PathBuf,
}

impl FileSecretStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Toggle simulated Keychain locked state (exit 36) without touching stored secrets.
    pub fn set_locked(&self, locked: bool) -> Result<(), SecretError> {
        let mut data = self.read_raw()?;
        data.locked = locked;
        self.write_raw(&data)
    }

    fn read_raw(&self) -> Result<TestSecretFile, SecretError> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|e| SecretError::Io(format!("invalid test secret file: {e}"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(TestSecretFile::default()),
            Err(e) => Err(SecretError::Io(format!(
                "cannot read test secret file: {e}"
            ))),
        }
    }

    fn write_raw(&self, data: &TestSecretFile) -> Result<(), SecretError> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| SecretError::Io(format!("cannot create test secret dir: {e}")))?;
        }
        let text = serde_json::to_string_pretty(data)
            .map_err(|e| SecretError::Io(format!("cannot encode test secret file: {e}")))?;
        let tmp = self
            .path
            .with_extension(format!("json.{}.tmp", std::process::id()));
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| SecretError::Io(format!("cannot open test secret tmp: {e}")))?;
        file.write_all(text.as_bytes())
            .map_err(|e| SecretError::Io(format!("cannot write test secret tmp: {e}")))?;
        file.sync_all()
            .map_err(|e| SecretError::Io(format!("cannot sync test secret tmp: {e}")))?;
        drop(file);
        std::fs::rename(&tmp, &self.path)
            .map_err(|e| SecretError::Io(format!("cannot rename test secret file: {e}")))
    }
}

impl SecretStore for FileSecretStore {
    fn get(&self, account: &str) -> Result<String, SecretError> {
        let data = self.read_raw()?;
        if data.locked {
            return Err(SecretError::Locked);
        }
        data.secrets
            .get(account)
            .cloned()
            .ok_or(SecretError::NotFound)
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), SecretError> {
        let mut data = self.read_raw()?;
        if data.locked {
            return Err(SecretError::Locked);
        }
        data.secrets.insert(account.to_string(), secret.to_string());
        self.write_raw(&data)
    }

    fn delete(&self, account: &str) -> Result<(), SecretError> {
        let mut data = self.read_raw()?;
        if data.locked {
            return Err(SecretError::Locked);
        }
        data.secrets.remove(account);
        self.write_raw(&data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn classify_exit_36_as_locked_and_44_as_not_found() {
        assert_eq!(
            classify_security_exit(Some(36), "security: User interaction is not allowed."),
            SecretError::Locked
        );
        assert_eq!(classify_security_exit(Some(36), ""), SecretError::Locked);
        assert_eq!(
            classify_security_exit(
                Some(0),
                "security: SecKeychainItemCreateFromContent: User interaction is not allowed."
            ),
            SecretError::Locked
        );
        assert_eq!(
            classify_security_exit(
                Some(44),
                "security: SecKeychainSearchCopyNext: The specified item could not be found in the keychain."
            ),
            SecretError::NotFound
        );
        let io = classify_security_exit(Some(1), concat!("boom xox", "b-1234567890-abcdef123456"));
        match io {
            SecretError::Io(msg) => {
                assert!(!msg.contains("xoxb-"), "token leaked: {msg}");
                assert!(msg.contains("[REDACTED]"), "{msg}");
            }
            other => panic!("expected Io, got {other:?}"),
        }
    }

    #[test]
    fn mac_keychain_passes_secret_via_stdin_never_argv_and_handles_exit_36() {
        let dir = tempfile::tempdir().unwrap();
        let argv_log = dir.path().join("argv.log");
        let stdin_log = dir.path().join("stdin.log");
        let mode_file = dir.path().join("mode.txt");
        let stub = dir.path().join("fake-security");
        let script = format!(
            concat!(
                "#!/bin/sh\n\
             echo \"$@\" >> \"{}\"\n\
             mode=$(cat \"{}\" 2>/dev/null || echo ok)\n\
             if [ \"$1\" = \"-i\" ]; then\n\
               cat >> \"{}\"\n\
               if [ \"$mode\" = \"locked\" ]; then\n\
                 echo 'security: User interaction is not allowed.' >&2\n\
                 exit 36\n\
               fi\n\
               exit 0\n\
             fi\n\
             if [ \"$mode\" = \"locked\" ]; then\n\
               echo 'security: User interaction is not allowed.' >&2\n\
               exit 36\n\
             fi\n\
             if [ \"$mode\" = \"missing\" ]; then\n\
               echo 'security: The specified item could not be found in the keychain.' >&2\n\
               exit 44\n\
             fi\n\
             echo 'xox",
                "b-1234567890-abcdef12345'\n"
            ),
            argv_log.display(),
            mode_file.display(),
            stdin_log.display(),
        );
        std::fs::write(&stub, script).unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o700)).unwrap();

        let store = MacKeychainStore::with_binary(SERVICE, &stub);
        let bot = concat!("xox", "b-1234567890-abcdef12345");
        store.set(ACCOUNT_BOT_TOKEN, bot).unwrap();

        let argv_seen = std::fs::read_to_string(&argv_log).unwrap();
        assert!(
            !argv_seen.contains(bot),
            "token MUST NEVER appear in argv: {argv_seen}"
        );
        assert!(argv_seen.contains("-i"), "{argv_seen}");

        let stdin_seen = std::fs::read_to_string(&stdin_log).unwrap();
        assert!(
            stdin_seen.contains("add-generic-password -U"),
            "{stdin_seen}"
        );
        assert!(stdin_seen.contains(bot), "{stdin_seen}");

        // Locked keychain returns SecretError::Locked (never NotFound).
        std::fs::write(&mode_file, "locked").unwrap();
        assert_eq!(store.get(ACCOUNT_BOT_TOKEN), Err(SecretError::Locked));
        assert_eq!(store.set(ACCOUNT_BOT_TOKEN, bot), Err(SecretError::Locked));
        assert_eq!(store.delete(ACCOUNT_BOT_TOKEN), Err(SecretError::Locked));

        // Missing item returns SecretError::NotFound (delete is idempotent Ok).
        std::fs::write(&mode_file, "missing").unwrap();
        assert_eq!(store.get(ACCOUNT_BOT_TOKEN), Err(SecretError::NotFound));
        assert_eq!(store.delete(ACCOUNT_BOT_TOKEN), Ok(()));
    }

    #[test]
    fn file_secret_store_preserves_tokens_across_lock_and_unlock() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileSecretStore::new(dir.path().join("secrets.json"));
        let tokens = SlackTokens {
            bot_token: concat!("xox", "b-1234567890-abcdef12345").into(),
            app_token: concat!("xap", "p-1-A01234567-1234567890-abcdef").into(),
        };
        save_tokens(&store, &tokens).unwrap();
        assert_eq!(load_tokens(&store).unwrap(), tokens);

        // Lock: get/set/delete all return Locked without clearing stored secrets.
        store.set_locked(true).unwrap();
        assert_eq!(load_tokens(&store), Err(SecretError::Locked));
        assert_eq!(delete_tokens(&store), Err(SecretError::Locked));

        // Unlock: tokens are still intact!
        store.set_locked(false).unwrap();
        assert_eq!(load_tokens(&store).unwrap(), tokens);

        // Delete removes them cleanly.
        delete_tokens(&store).unwrap();
        assert_eq!(load_tokens(&store), Err(SecretError::NotFound));
    }
}
