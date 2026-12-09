//! Zero-trust local authentication, Host/Origin/CSRF guards, session store,
//! and response secret scrubbing for the embedded localhost Web Console.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use anyhow::{bail, Context, Result};
use moss_core::brain::snapshot::sha256_hex;
use moss_core::daemon::Paths as DaemonPaths;
use moss_core::slack::redact_text;
use serde_json::Value;

/// Filename for the 64-hex CSPRNG web console token under `<state>/daemon/`.
/// Note: `<state>/daemon/` and `web-token` are already denied to all agents in `moss_core::moss::guard`.
pub const WEB_TOKEN_FILENAME: &str = "web-token";
/// Filename storing the live bound port under `<state>/daemon/` while the server runs.
pub const WEB_PORT_FILENAME: &str = "web-port";
/// Name of the HttpOnly session cookie exchanged at `GET /auth?token=<hex>`.
pub const SESSION_COOKIE_NAME: &str = "moss_session";
/// Request header carrying the per-session CSRF token on mutating requests.
pub const CSRF_HEADER_NAME: &str = "X-Moss-CSRF";

const TOKEN_BYTES: usize = 32;
const TOKEN_HEX_LEN: usize = TOKEN_BYTES * 2;
const MAX_SESSIONS: usize = 64;
const MAX_TOKEN_FILE_BYTES: usize = 1024;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// `<state>/daemon/web-token`.
pub fn web_token_path(state_dir: &Path) -> PathBuf {
    DaemonPaths::new(state_dir).dir.join(WEB_TOKEN_FILENAME)
}

/// `<state>/daemon/web-port`.
pub fn web_port_path(state_dir: &Path) -> PathBuf {
    DaemonPaths::new(state_dir).dir.join(WEB_PORT_FILENAME)
}

/// Constant-time equality over two byte slices.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Generate 32 CSPRNG bytes from `/dev/urandom` encoded as 64 lowercase hex characters.
pub fn generate_random_hex_32() -> Result<String> {
    let mut raw = [0u8; TOKEN_BYTES];
    let mut f = File::open("/dev/urandom").context("open /dev/urandom")?;
    f.read_exact(&mut raw).context("read CSPRNG bytes")?;
    Ok(encode_hex_lower(&raw))
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub fn is_valid_token_hex(raw: &str) -> bool {
    let s = raw.trim();
    s.len() == TOKEN_HEX_LEN && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn check_not_symlink(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => {
            bail!("refusing symbolic link at {}", path.display());
        }
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("stat {}", path.display())),
    }
}

fn ensure_daemon_dir_no_symlink(state_dir: &Path) -> Result<PathBuf> {
    check_not_symlink(state_dir)?;
    moss_core::store_dir::ensure_private_dir(state_dir)
        .with_context(|| format!("create state dir {}", state_dir.display()))?;
    let daemon_dir = DaemonPaths::new(state_dir).dir;
    check_not_symlink(&daemon_dir)?;
    moss_core::store_dir::ensure_private_dir(&daemon_dir)
        .with_context(|| format!("create daemon dir {}", daemon_dir.display()))?;
    Ok(daemon_dir)
}

fn read_token_file_no_follow(state_dir: &Path) -> Result<Option<String>> {
    check_not_symlink(state_dir)?;
    let daemon_dir = DaemonPaths::new(state_dir).dir;
    check_not_symlink(&daemon_dir)?;
    let path = web_token_path(state_dir);
    check_not_symlink(&path)?;
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("open {}", path.display())),
    };
    let meta = file.metadata()?;
    if !meta.file_type().is_file() {
        bail!("{} is not a regular file", path.display());
    }
    let mut raw = String::new();
    (&file)
        .take(MAX_TOKEN_FILE_BYTES as u64)
        .read_to_string(&mut raw)
        .with_context(|| format!("read {}", path.display()))?;
    let trimmed = raw.trim().to_ascii_lowercase();
    if is_valid_token_hex(&trimmed) {
        // Tighten permissions via the opened fd if wider than 0600 (no path TOCTOU).
        if (meta.permissions().mode() & 0o077) != 0 {
            let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
        }
        Ok(Some(trimmed))
    } else {
        Ok(None)
    }
}

fn write_daemon_file_atomic_0600(
    state_dir: &Path,
    filename: &str,
    content: &[u8],
) -> Result<PathBuf> {
    let daemon_dir = ensure_daemon_dir_no_symlink(state_dir)?;
    let target = daemon_dir.join(filename);
    check_not_symlink(&target)?;

    let pid = std::process::id();
    let (tmp, mut file) = loop {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = daemon_dir.join(format!(".{filename}.{pid}.{seq}.tmp"));
        match OpenOptions::new()
            .create_new(true)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(&candidate)
        {
            Ok(f) => break (candidate, f),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(e).with_context(|| format!("create temp {}", candidate.display()));
            }
        }
    };
    let res = (|| -> Result<()> {
        file.write_all(content)?;
        file.sync_all()?;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
        drop(file);
        std::fs::rename(&tmp, &target)
            .with_context(|| format!("rename into {}", target.display()))?;
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res?;
    Ok(target)
}

/// Ensure `<state>/daemon/web-token` exists with `0o600` permissions and return its 64-hex token.
pub fn ensure_web_token(state_dir: &Path) -> Result<String> {
    if let Some(existing) = read_token_file_no_follow(state_dir)? {
        return Ok(existing);
    }
    rotate_web_token(state_dir)
}

/// Atomically write a fresh 32-byte CSPRNG hex token (`0o600`, `O_NOFOLLOW`) to `<state>/daemon/web-token`.
pub fn rotate_web_token(state_dir: &Path) -> Result<String> {
    let token = generate_random_hex_32()?;
    let mut bytes = token.as_bytes().to_vec();
    bytes.push(b'\n');
    write_daemon_file_atomic_0600(state_dir, WEB_TOKEN_FILENAME, &bytes)?;
    Ok(token)
}

/// Record the live bound port at `<state>/daemon/web-port` (`0o600`, `O_NOFOLLOW`).
pub fn write_bound_port(state_dir: &Path, port: u16) -> Result<()> {
    let text = format!("{port}\n");
    write_daemon_file_atomic_0600(state_dir, WEB_PORT_FILENAME, text.as_bytes())?;
    Ok(())
}

/// Read the live bound port from `<state>/daemon/web-port`, if present and valid.
pub fn read_bound_port(state_dir: &Path) -> Option<u16> {
    let path = web_port_path(state_dir);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return None;
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path)
        .ok()?;
    let mut text = String::new();
    file.take(32).read_to_string(&mut text).ok()?;
    text.trim().parse::<u16>().ok().filter(|&p| p > 0)
}

/// Remove `<state>/daemon/web-port` if it matches `expected_port` and is a regular file.
pub fn remove_bound_port_if_matches(state_dir: &Path, expected_port: u16) {
    if read_bound_port(state_dir) == Some(expected_port) {
        let _ = std::fs::remove_file(web_port_path(state_dir));
    }
}

/// Authenticated caller context for `/api/v1/*`.
#[derive(Debug, Clone)]
pub enum SessionAuth {
    /// Browser session authenticated via `HttpOnly; SameSite=Strict` cookie (`X-Moss-CSRF` mandatory on mutations).
    Cookie { csrf_token: String },
    /// Local CLI/test caller authenticated via `Authorization: Bearer <web-token>`.
    Bearer { csrf_token: String },
}

impl SessionAuth {
    pub fn csrf_token(&self) -> &str {
        match self {
            SessionAuth::Cookie { csrf_token } | SessionAuth::Bearer { csrf_token } => csrf_token,
        }
    }
}

struct SessionEntry {
    session_id: String,
    csrf_token: String,
    created_at: Instant,
}

/// In-memory session store synchronized with `<state>/daemon/web-token`.
pub struct AuthState {
    disk_token: String,
    sessions: Vec<SessionEntry>,
}

impl AuthState {
    pub fn new(initial_token: String) -> Self {
        Self {
            disk_token: initial_token,
            sessions: Vec::new(),
        }
    }

    /// Reload `<state>/daemon/web-token`; if changed on disk (e.g., rotated via CLI),
    /// immediately invalidate all existing browser sessions and return `true`.
    pub fn sync_disk_token(&mut self, state_dir: &Path) -> bool {
        if let Ok(Some(on_disk)) = read_token_file_no_follow(state_dir) {
            if !ct_eq(on_disk.as_bytes(), self.disk_token.as_bytes()) {
                self.disk_token = on_disk;
                self.sessions.clear();
                return true;
            }
        }
        false
    }

    pub fn current_token(&self) -> &str {
        &self.disk_token
    }

    /// Exchange a one-time URL token at `GET /auth?token=<hex>` for a new `(session_id, csrf_token)`.
    #[allow(dead_code)]
    pub fn exchange_token(
        &mut self,
        state_dir: &Path,
        candidate: &str,
    ) -> Option<(String, String)> {
        let _ = self.sync_disk_token(state_dir);
        self.exchange_token_synced(candidate)
    }

    /// Exchange a one-time URL token assuming [`Self::sync_disk_token`] has already run.
    pub fn exchange_token_synced(&mut self, candidate: &str) -> Option<(String, String)> {
        let clean = candidate.trim().to_ascii_lowercase();
        if !is_valid_token_hex(&clean) {
            return None;
        }
        if !ct_eq(clean.as_bytes(), self.disk_token.as_bytes()) {
            return None;
        }
        self.issue_session().ok()
    }

    /// Rotate `<state>/daemon/web-token`, invalidate every prior session, and issue a fresh session.
    pub fn rotate_and_issue_session(&mut self, state_dir: &Path) -> Result<(String, String)> {
        let new_token = rotate_web_token(state_dir)?;
        self.disk_token = new_token;
        self.sessions.clear();
        self.issue_session()
    }

    fn issue_session(&mut self) -> Result<(String, String)> {
        let sid = generate_random_hex_32()?;
        let csrf = generate_random_hex_32()?;
        if self.sessions.len() >= MAX_SESSIONS {
            if let Some((idx, _)) = self
                .sessions
                .iter()
                .enumerate()
                .min_by_key(|(_, entry)| entry.created_at)
            {
                self.sessions.remove(idx);
            }
        }
        self.sessions.push(SessionEntry {
            session_id: sid.clone(),
            csrf_token: csrf.clone(),
            created_at: Instant::now(),
        });
        Ok((sid, csrf))
    }

    /// Authenticate an API request via `moss_session` cookie or `Authorization: Bearer <token>`.
    #[allow(dead_code)]
    pub fn authenticate(
        &mut self,
        state_dir: &Path,
        cookie_header: Option<&str>,
        auth_header: Option<&str>,
    ) -> Option<SessionAuth> {
        let _ = self.sync_disk_token(state_dir);
        self.authenticate_synced(cookie_header, auth_header)
    }

    /// Authenticate an API request assuming [`Self::sync_disk_token`] has already run.
    pub fn authenticate_synced(
        &self,
        cookie_header: Option<&str>,
        auth_header: Option<&str>,
    ) -> Option<SessionAuth> {
        if let Some(raw_cookie) = cookie_header {
            if let Some(sid) = extract_cookie_value(raw_cookie, SESSION_COOKIE_NAME) {
                let mut matched_csrf: Option<String> = None;
                for entry in &self.sessions {
                    if ct_eq(entry.session_id.as_bytes(), sid.as_bytes()) {
                        matched_csrf = Some(entry.csrf_token.clone());
                    }
                }
                if let Some(csrf_token) = matched_csrf {
                    return Some(SessionAuth::Cookie { csrf_token });
                }
            }
        }

        if let Some(raw_auth) = auth_header {
            let trimmed = raw_auth.trim();
            if let Some(rest) = trimmed
                .strip_prefix("Bearer ")
                .or_else(|| trimmed.strip_prefix("bearer "))
            {
                let candidate = rest.trim().to_ascii_lowercase();
                if is_valid_token_hex(&candidate)
                    && ct_eq(candidate.as_bytes(), self.disk_token.as_bytes())
                {
                    let csrf_token =
                        sha256_hex(format!("moss-bearer-csrf:{}", self.disk_token).as_bytes());
                    return Some(SessionAuth::Bearer { csrf_token });
                }
            }
        }

        None
    }
}

/// Format the `Set-Cookie` header value for `moss_session`.
pub fn format_session_cookie(session_id: &str) -> String {
    format!("{SESSION_COOKIE_NAME}={session_id}; HttpOnly; SameSite=Strict; Path=/")
}

/// Extract a named cookie value from an HTTP `Cookie` header.
pub fn extract_cookie_value<'a>(cookie_header: &'a str, name: &str) -> Option<&'a str> {
    for part in cookie_header.split(';') {
        let trimmed = part.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim() == name {
                let val = v.trim();
                if !val.is_empty() {
                    return Some(val);
                }
            }
        }
    }
    None
}

/// Strict `Host` allowlist check rejecting DNS Rebinding (`127.0.0.1:<port>`, `localhost:<port>`, `[::1]:<port>`).
pub fn check_host(host: Option<&str>, port: u16) -> bool {
    let Some(raw) = host else {
        return false;
    };
    let normalized = raw.trim().to_ascii_lowercase();
    normalized == format!("127.0.0.1:{port}")
        || normalized == format!("localhost:{port}")
        || normalized == format!("[::1]:{port}")
}

/// Strict `Origin` and `Sec-Fetch-Site` check blocking cross-origin / cross-site mutations.
pub fn check_origin_and_fetch_site(
    origin: Option<&str>,
    sec_fetch_site: Option<&str>,
    port: u16,
) -> bool {
    if let Some(raw_origin) = origin {
        let norm = raw_origin.trim().to_ascii_lowercase();
        let allowed = norm == format!("http://127.0.0.1:{port}")
            || norm == format!("http://localhost:{port}")
            || norm == format!("http://[::1]:{port}");
        if !allowed {
            return false;
        }
    }
    if let Some(raw_sfs) = sec_fetch_site {
        let norm = raw_sfs.trim().to_ascii_lowercase();
        if norm != "same-origin" && norm != "none" {
            return false;
        }
    }
    true
}

/// Verify `X-Moss-CSRF` header in constant time.
/// Mandatory for Cookie-authenticated sessions; validated if supplied for Bearer callers.
pub fn check_csrf(auth: &SessionAuth, csrf_header: Option<&str>) -> bool {
    match auth {
        SessionAuth::Cookie { csrf_token } => csrf_header
            .map(str::trim)
            .is_some_and(|hdr| ct_eq(hdr.as_bytes(), csrf_token.as_bytes())),
        SessionAuth::Bearer { csrf_token } => match csrf_header.map(str::trim) {
            Some(hdr) if !hdr.is_empty() => ct_eq(hdr.as_bytes(), csrf_token.as_bytes()),
            _ => true,
        },
    }
}

/// Scrub Slack tokens, API keys, Bearer headers, and the current web-token from text.
pub fn scrub_secrets(input: &str, web_token: &str) -> String {
    let mut out = redact_text(input);
    if web_token.len() >= 16 {
        if out.contains(web_token) {
            out = out.replace(web_token, "[REDACTED]");
        }
        let upper = web_token.to_ascii_uppercase();
        if out.contains(&upper) {
            out = out.replace(&upper, "[REDACTED]");
        }
    }
    out = redact_prefixed_token(&out, "xoxb-", 8);
    out = redact_prefixed_token(&out, "xapp-", 8);
    out = redact_prefixed_token(&out, "xoxp-", 8);
    out = redact_prefixed_token(&out, "xoxc-", 8);
    out = redact_prefixed_token(&out, "sk-", 10);
    out = redact_bearer_tokens(&out);
    out
}

/// Recursively scrub secret material from all string values in a JSON tree.
pub fn scrub_json_value(val: &mut Value, web_token: &str) {
    match val {
        Value::String(s) => {
            *s = scrub_secrets(s, web_token);
        }
        Value::Array(arr) => {
            for item in arr {
                scrub_json_value(item, web_token);
            }
        }
        Value::Object(map) => {
            for (_, v) in map.iter_mut() {
                scrub_json_value(v, web_token);
            }
        }
        _ => {}
    }
}

fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')
}

fn redact_prefixed_token(input: &str, prefix: &str, min_tail_len: usize) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find(prefix) {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + prefix.len()..];
        let tail_len = after
            .as_bytes()
            .iter()
            .take_while(|&&b| is_token_byte(b))
            .count();
        if tail_len >= min_tail_len {
            out.push_str("[REDACTED]");
            rest = &after[tail_len..];
        } else {
            out.push_str(prefix);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn redact_bearer_tokens(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let needle = "bearer ";
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while let Some(rel) = lower[cursor..].find(needle) {
        let start = cursor + rel;
        let tok_start = start + needle.len();
        let tok_len = input.as_bytes()[tok_start..]
            .iter()
            .take_while(|&&b| is_token_byte(b))
            .count();
        if tok_len >= 12 {
            out.push_str(&input[cursor..tok_start]);
            out.push_str("[REDACTED]");
            cursor = tok_start + tok_len;
        } else {
            out.push_str(&input[cursor..tok_start]);
            cursor = tok_start;
        }
    }
    out.push_str(&input[cursor..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_and_origin_guards_reject_forged_values() {
        assert!(check_host(Some("127.0.0.1:17420"), 17420));
        assert!(check_host(Some("localhost:17420"), 17420));
        assert!(check_host(Some("LOCALHOST:17420"), 17420));
        assert!(check_host(Some("[::1]:17420"), 17420));

        assert!(!check_host(None, 17420));
        assert!(!check_host(Some("127.0.0.1:9999"), 17420));
        assert!(!check_host(Some("evil.example:17420"), 17420));
        assert!(!check_host(Some("127.0.0.1.evil.example:17420"), 17420));

        assert!(check_origin_and_fetch_site(
            Some("http://127.0.0.1:17420"),
            Some("same-origin"),
            17420
        ));
        assert!(!check_origin_and_fetch_site(
            Some("https://evil.example"),
            Some("same-origin"),
            17420
        ));
        assert!(!check_origin_and_fetch_site(
            Some("http://127.0.0.1:17420"),
            Some("cross-site"),
            17420
        ));
    }

    #[test]
    fn scrub_secrets_removes_web_token_and_slack_tokens() {
        let tok = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";
        let raw = format!(
            "web={tok} bot={} app={} key={} auth=Bearer secret_token_123456",
            concat!("xox", "b-1234567890-abcdef12345"),
            concat!("xap", "p-1-A01234567-1234567890-xyz"),
            concat!("sk-", "ant-api03-1234567890abcdef"),
        );
        let cleaned = scrub_secrets(&raw, tok);
        assert!(!cleaned.contains(tok), "{cleaned}");
        assert!(!cleaned.contains("xoxb-"), "{cleaned}");
        assert!(!cleaned.contains("xapp-"), "{cleaned}");
        assert!(!cleaned.contains("sk-ant-"), "{cleaned}");
        assert!(!cleaned.contains("secret_token_123456"), "{cleaned}");
    }
}
