//! Pure-synchronous embedded localhost HTTP/1.1 + SSE Web Console server (`127.0.0.1`).
//!
//! Architecture & security invariants:
//! - Zero Tokio / zero async runtime: `tiny_http` + `std::thread`.
//! - Binds EXCLUSIVELY to `127.0.0.1:<port>` (never `0.0.0.0`).
//! - Enforces `Host` allowlist on every request, `HttpOnly; SameSite=Strict` cookie exchange,
//!   `Origin`/`Sec-Fetch-Site` + constant-time `X-Moss-CSRF` on every mutation, and strict
//!   security headers + response secret scrubbing.
//! - Physically registers ZERO Web approval routes: Step-Up, Ask, and `skills-user/` proposals
//!   are strictly Slack Owner-only.

pub mod api_audit_skills;
pub mod api_knowledge_contacts;
pub mod api_mesh;
pub mod api_overview_todos;
pub mod api_runtime_watch;
pub mod api_switches_sse;
pub mod api_team;
pub mod assets;
pub mod auth;

use std::fs::OpenOptions;
use std::io::{Cursor, Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use moss_core::config::{Config, MeshRole, DEFAULT_WEB_PORT};
use moss_core::daemon::Paths as DaemonPaths;
use moss_core::moss::home_dir as moss_home_dir;
use serde_json::{json, Value};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

use self::auth::{
    check_csrf, check_host, check_origin_and_fetch_site, ensure_web_token, format_session_cookie,
    read_bound_port, remove_bound_port_if_matches, rotate_web_token, scrub_json_value,
    write_bound_port, AuthState, CSRF_HEADER_NAME,
};

const MAX_REQUEST_BODY_BYTES: usize = 1024 * 1024;
const HTTP_WORKER_THREADS: usize = 8;
const HTTP_BODY_READ_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CONCURRENT_BODY_READS: usize = 16;

// ---------------------------------------------------------------- Shared Context & Response

/// Shared state across all synchronous HTTP/SSE request handlers.
pub struct WebContext {
    pub state_dir: PathBuf,
    pub cfg_path: PathBuf,
    pub port: u16,
    pub auth: Mutex<AuthState>,
    pub auth_epoch: AtomicU64,
    pub web_stop: Arc<AtomicBool>,
    pub daemon_stop: Arc<AtomicBool>,
    pub sse_active: Arc<AtomicUsize>,
    pub sse_workers: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl WebContext {
    pub fn should_stop(&self) -> bool {
        self.web_stop.load(Ordering::Relaxed) || self.daemon_stop.load(Ordering::Relaxed)
    }

    pub fn moss_home(&self) -> PathBuf {
        moss_home_dir(&self.state_dir)
    }

    pub fn current_token_snapshot(&self) -> String {
        self.auth
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .current_token()
            .to_string()
    }

    /// Reload `<state>/daemon/web-token`; if changed on disk, invalidate prior sessions and
    /// advance `auth_epoch` atomically under the auth lock so active SSE streams disconnect.
    pub fn sync_disk_token(&self) -> bool {
        let mut guard = self.auth.lock().unwrap_or_else(|p| p.into_inner());
        let changed = guard.sync_disk_token(&self.state_dir);
        if changed {
            self.auth_epoch.fetch_add(1, Ordering::SeqCst);
        }
        changed
    }

    pub fn exchange_url_token(&self, candidate: &str) -> Option<(String, String)> {
        let mut guard = self.auth.lock().unwrap_or_else(|p| p.into_inner());
        if guard.sync_disk_token(&self.state_dir) {
            self.auth_epoch.fetch_add(1, Ordering::SeqCst);
        }
        guard.exchange_token_synced(candidate)
    }

    pub fn authenticate_request(
        &self,
        cookie_hdr: Option<&str>,
        auth_hdr: Option<&str>,
    ) -> Option<(auth::SessionAuth, u64)> {
        let mut guard = self.auth.lock().unwrap_or_else(|p| p.into_inner());
        if guard.sync_disk_token(&self.state_dir) {
            self.auth_epoch.fetch_add(1, Ordering::SeqCst);
        }
        let session = guard.authenticate_synced(cookie_hdr, auth_hdr)?;
        let epoch = self.auth_epoch.load(Ordering::SeqCst);
        Some((session, epoch))
    }

    pub fn rotate_and_issue_session(&self) -> Result<(String, String)> {
        let mut guard = self.auth.lock().unwrap_or_else(|p| p.into_inner());
        let pair = guard.rotate_and_issue_session(&self.state_dir)?;
        self.auth_epoch.fetch_add(1, Ordering::SeqCst);
        Ok(pair)
    }

    pub fn json_ok(&self, value: Value) -> WebResponse {
        self.json_status(200, value)
    }

    pub fn json_status(&self, status: u16, mut value: Value) -> WebResponse {
        let tok = self.current_token_snapshot();
        scrub_json_value(&mut value, &tok);
        let body = serde_json::to_vec(&value).unwrap_or_else(|_| b"{}".to_vec());
        let mut resp = WebResponse::bytes(status, "application/json; charset=utf-8", body);
        resp.add_header("Cache-Control", "no-store");
        resp
    }

    pub fn json_error(&self, status: u16, code: &str, message: &str) -> WebResponse {
        self.json_status(
            status,
            json!({
                "error": code,
                "code": code,
                "message": message,
            }),
        )
    }
}

pub struct WebResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
    pub headers: Vec<(String, String)>,
}

impl WebResponse {
    pub fn bytes(status: u16, content_type: &'static str, body: Vec<u8>) -> Self {
        Self {
            status,
            content_type,
            body,
            headers: Vec::new(),
        }
    }

    pub fn text(status: u16, body: impl Into<String>) -> Self {
        Self::bytes(
            status,
            "text/plain; charset=utf-8",
            body.into().into_bytes(),
        )
    }

    pub fn redirect(location: &str) -> Self {
        let mut resp = Self::bytes(302, "text/plain; charset=utf-8", Vec::new());
        resp.add_header("Location", location);
        resp.add_header("Cache-Control", "no-store");
        resp
    }

    pub fn add_header(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.headers.push((name.into(), value.into()));
    }
}

pub fn send_response(request: Request, resp: WebResponse) {
    let mut headers: Vec<Header> = Vec::with_capacity(resp.headers.len() + 6);
    if let Ok(h) = Header::from_bytes("Content-Type", resp.content_type) {
        headers.push(h);
    }
    // Mandatory baseline security headers + Connection: close on every regular response.
    // Loopback TCP handshakes take <0.1ms; closing prevents Chrome's 6 parallel keep-alive
    // sockets from starving tiny_http's bounded reader thread pool during initial SPA load.
    for (k, v) in [
        ("Connection", "close"),
        ("X-Frame-Options", "DENY"),
        ("X-Content-Type-Options", "nosniff"),
        ("Referrer-Policy", "no-referrer"),
        ("Cross-Origin-Resource-Policy", "same-origin"),
        ("Cross-Origin-Opener-Policy", "same-origin"),
    ] {
        if let Ok(h) = Header::from_bytes(k, v) {
            headers.push(h);
        }
    }
    for (k, v) in resp.headers {
        if let Ok(h) = Header::from_bytes(k.as_bytes(), v.as_bytes()) {
            headers.push(h);
        }
    }
    let len = resp.body.len();
    let http_resp = Response::new(
        StatusCode(resp.status),
        headers,
        Cursor::new(resp.body),
        Some(len),
        None,
    );
    let _ = request.respond(http_resp);
}

// ---------------------------------------------------------------- Server Lifecycle

/// Handle to a running embedded localhost Web Console HTTP worker pool.
pub struct WebServerHandle {
    pub port: u16,
    state_dir: PathBuf,
    web_stop: Arc<AtomicBool>,
    server: Arc<Server>,
    workers: Vec<JoinHandle<()>>,
    sse_workers: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl WebServerHandle {
    pub fn has_dead_workers(&self) -> bool {
        self.workers.iter().any(|h| h.is_finished())
    }

    pub fn stop_and_join(&mut self) {
        self.web_stop.store(true, Ordering::SeqCst);
        let wakes = self.workers.len().max(1);
        for _ in 0..wakes {
            self.server.unblock();
        }
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
        let sse_handles: Vec<JoinHandle<()>> = {
            let mut guard = self.sse_workers.lock().unwrap_or_else(|p| p.into_inner());
            std::mem::take(&mut *guard)
        };
        for handle in sse_handles {
            let _ = handle.join();
        }
        remove_bound_port_if_matches(&self.state_dir, self.port);
    }
}

impl Drop for WebServerHandle {
    fn drop(&mut self) {
        self.stop_and_join();
    }
}

fn bind_loopback_listener(bind_addr: &str) -> Result<TcpListener> {
    let listener = TcpListener::bind(bind_addr)
        .map_err(|e| anyhow::anyhow!("cannot bind web console on {bind_addr}: {e}"))?;
    let snd_tv = libc::timeval {
        tv_sec: 5,
        tv_usec: 0,
    };
    // SAFETY: `listener` is a valid open socket fd and `snd_tv` is an initialized `timeval`.
    // Note: Do NOT set `SO_RCVTIMEO` on the listening socket because on Linux it causes
    // `accept()` to time out with `EAGAIN`, which exits `tiny_http`'s internal accept loop,
    // and on macOS `SO_RCVTIMEO` is not inherited by accepted connections. Non-SSE request
    // body read timeouts (`HTTP_BODY_READ_TIMEOUT` = 10s) are enforced per request via
    // `read_request_body_with_timeout` without disturbing long-lived SSE sockets.
    unsafe {
        let _ = libc::setsockopt(
            listener.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_SNDTIMEO,
            (&snd_tv as *const libc::timeval).cast::<libc::c_void>(),
            std::mem::size_of::<libc::timeval>() as libc::socklen_t,
        );
    }
    Ok(listener)
}

/// Bind and spawn the pure-sync localhost Web Console server on `127.0.0.1:<port>`.
/// Passing `port = 0` lets the OS allocate an ephemeral loopback port (used in isolated tests).
pub fn spawn_server(
    state_dir: PathBuf,
    cfg_path: PathBuf,
    port: u16,
    daemon_stop: Arc<AtomicBool>,
) -> Result<WebServerHandle> {
    let token = ensure_web_token(&state_dir).context("initialize web-token")?;
    let bind_addr = format!("127.0.0.1:{port}");
    let listener = bind_loopback_listener(&bind_addr)?;
    let server = Arc::new(
        Server::from_listener(listener, None)
            .map_err(|e| anyhow::anyhow!("cannot start web console on {bind_addr}: {e}"))?,
    );
    let actual_port = server
        .server_addr()
        .to_ip()
        .map(|a| a.port())
        .unwrap_or(port);
    let _ = write_bound_port(&state_dir, actual_port);

    let web_stop = Arc::new(AtomicBool::new(false));
    let sse_workers = Arc::new(Mutex::new(Vec::new()));
    let ctx = Arc::new(WebContext {
        state_dir: state_dir.clone(),
        cfg_path,
        port: actual_port,
        auth: Mutex::new(AuthState::new(token)),
        auth_epoch: AtomicU64::new(0),
        web_stop: Arc::clone(&web_stop),
        daemon_stop,
        sse_active: Arc::new(AtomicUsize::new(0)),
        sse_workers: Arc::clone(&sse_workers),
    });

    let body_read_active = Arc::new(AtomicUsize::new(0));
    let mut workers = Vec::with_capacity(HTTP_WORKER_THREADS);
    for idx in 0..HTTP_WORKER_THREADS {
        let srv = Arc::clone(&server);
        let worker_ctx = Arc::clone(&ctx);
        let body_counter = Arc::clone(&body_read_active);
        match std::thread::Builder::new()
            .name(format!("moss-web-http-{idx}"))
            .stack_size(8 * 1024 * 1024)
            .spawn(move || run_accept_loop(srv, worker_ctx, body_counter))
        {
            Ok(handle) => workers.push(handle),
            Err(err) => {
                // Only stop the web server pool — NEVER flip `daemon_stop`.
                web_stop.store(true, Ordering::SeqCst);
                for _ in 0..workers.len().max(1) {
                    server.unblock();
                }
                for handle in workers {
                    let _ = handle.join();
                }
                remove_bound_port_if_matches(&state_dir, actual_port);
                return Err(err).with_context(|| format!("spawn moss-web-http-{idx} thread"));
            }
        }
    }

    Ok(WebServerHandle {
        port: actual_port,
        state_dir,
        web_stop,
        server,
        workers,
        sse_workers,
    })
}

fn web_disabled_reason(cfg: &Config) -> Option<&'static str> {
    if !cfg.web.enabled {
        Some("web.enabled = false")
    } else {
        None
    }
}

/// Fail-closed check shared by the daemon supervisor and `cc-moss moss web`:
/// the Web Console is gated solely on `web.enabled` (available in both Steward and Host modes;
/// Host-only and Slack-only mutations enforce server-side capability guards via HTTP 409).
pub fn ensure_web_console_allowed(cfg: &Config) -> Result<()> {
    if !cfg.web.enabled {
        bail!(tr!(
            "Web Console is disabled by config (`web.enabled = false`).",
            "Web 控制台已在配置中关闭（`web.enabled = false`）。"
        ));
    }
    Ok(())
}

/// Single source of truth for live Web Console capabilities derived from `config.toml` and state.
pub(crate) fn capabilities_json(ctx: &WebContext) -> Value {
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    capabilities_json_with_cfg(ctx, &cfg)
}

pub(crate) fn capabilities_json_with_cfg(ctx: &WebContext, cfg: &Config) -> Value {
    let slack_status = moss_core::slack::read_status(&ctx.state_dir);
    let slack_connected = cfg.slack.enabled && slack_status.as_ref().is_some_and(|s| s.connected);
    let mesh_configured = cfg.mesh.role == MeshRole::Router || !cfg.peers.is_empty();
    json!({
        "daemon": true,
        "moss_enabled": cfg.moss.enabled,
        "moss_mode": cfg.moss.mode.as_str(),
        "host_mode": cfg.is_moss_kube_enabled(),
        "slack_enabled": cfg.slack.enabled,
        "slack_connected": slack_connected,
        "mesh_configured": mesh_configured,
        "mesh_role": cfg.mesh.role.as_str(),
        "agy_installed": super::launch::agy_bin().is_ok(),
    })
}

/// Fail-closed server-side guard for mutations that strictly require Moss Host mode (`moss-kube`).
pub(crate) fn require_host_mode(ctx: &WebContext) -> std::result::Result<(), WebResponse> {
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    if cfg.is_moss_kube_enabled() {
        return Ok(());
    }
    Err(ctx.json_status(
        409,
        json!({
            "error": "capability_required",
            "code": "capability_required",
            "required_capability": "host_mode",
            "message": "This action requires Moss Host mode (`moss.enabled = true` and `moss.mode = \"host\"`). Switch to Host mode in Settings › Moss.",
        }),
    ))
}

/// Fail-closed server-side guard for mutations that strictly require Slack to be enabled.
pub(crate) fn require_slack_enabled(ctx: &WebContext) -> std::result::Result<(), WebResponse> {
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    if cfg.slack.enabled {
        return Ok(());
    }
    Err(ctx.json_status(
        409,
        json!({
            "error": "capability_required",
            "code": "capability_required",
            "required_capability": "slack_enabled",
            "message": "This action requires Slack to be enabled (`slack.enabled = true`). Connect Slack in Settings › Slack first.",
        }),
    ))
}

/// Dynamic daemon supervisor for the embedded localhost Web Console.
///
/// Enforces hard isolation on `web.enabled`: when `web.enabled` is off, ZERO TCP socket is bound,
/// ZERO `moss-web-http-*` threads are spawned, and ZERO `web-token` / `web-port` files are created.
/// Toggling `web.enabled` dynamically starts or tears down the server without restarting the daemon.
pub struct WebConsoleSupervisor {
    state_dir: PathBuf,
    cfg_path: PathBuf,
    daemon_stop: Arc<AtomicBool>,
    handle: Option<WebServerHandle>,
    configured_port: Option<u16>,
    spawned_at: Option<Instant>,
    respawn_backoff: Duration,
    next_check: Instant,
    retry_after: Option<Instant>,
    last_disabled_reason: Option<&'static str>,
}

const WEB_CONFIG_CHECK_EVERY: Duration = Duration::from_secs(2);
const WEB_START_RETRY_BACKOFF: Duration = Duration::from_secs(15);
const WEB_RESPAWN_BACKOFF_MIN: Duration = Duration::from_secs(2);
const WEB_RESPAWN_BACKOFF_MAX: Duration = Duration::from_secs(15);
const WEB_HEALTHY_RESET_AFTER: Duration = Duration::from_secs(60);

impl WebConsoleSupervisor {
    pub fn new(state_dir: PathBuf, cfg_path: PathBuf, daemon_stop: Arc<AtomicBool>) -> Self {
        Self {
            state_dir,
            cfg_path,
            daemon_stop,
            handle: None,
            configured_port: None,
            spawned_at: None,
            respawn_backoff: WEB_RESPAWN_BACKOFF_MIN,
            next_check: Instant::now(),
            retry_after: None,
            last_disabled_reason: None,
        }
    }

    pub fn tick(&mut self, now: Instant, log_fn: &dyn Fn(&str)) {
        if now < self.next_check {
            return;
        }
        self.next_check = now + WEB_CONFIG_CHECK_EVERY;

        let cfg = Config::load_from(&self.cfg_path).unwrap_or_default();
        if let Some(reason) = web_disabled_reason(&cfg) {
            if let Some(mut handle) = self.handle.take() {
                let port = handle.port;
                handle.stop_and_join();
                self.configured_port = None;
                self.spawned_at = None;
                self.respawn_backoff = WEB_RESPAWN_BACKOFF_MIN;
                self.retry_after = None;
                log_fn(&format!(
                    "web console stopped on http://127.0.0.1:{port} ({reason})"
                ));
            } else if self.last_disabled_reason != Some(reason) {
                log_fn(&format!("web console not started ({reason})"));
            }
            self.last_disabled_reason = Some(reason);
            return;
        }

        self.last_disabled_reason = None;
        if let Some(handle) = self.handle.as_ref() {
            if self.configured_port == Some(cfg.web.port) {
                if !handle.has_dead_workers() {
                    if self.spawned_at.is_some_and(|t| {
                        now.saturating_duration_since(t) >= WEB_HEALTHY_RESET_AFTER
                    }) {
                        self.respawn_backoff = WEB_RESPAWN_BACKOFF_MIN;
                    }
                    return;
                }
                let mut dead = self.handle.take().unwrap();
                let old_port = dead.port;
                dead.stop_and_join();
                self.configured_port = None;
                self.spawned_at = None;
                let wait = self.respawn_backoff;
                self.respawn_backoff = (self.respawn_backoff * 2).min(WEB_RESPAWN_BACKOFF_MAX);
                self.retry_after = Some(now + wait);
                log_fn(&format!(
                    "error: web console worker thread(s) exited on 127.0.0.1:{old_port}; scheduling restart in {}s",
                    wait.as_secs()
                ));
                return;
            }
        }
        if let Some(mut old) = self.handle.take() {
            let old_port = old.port;
            old.stop_and_join();
            self.configured_port = None;
            self.spawned_at = None;
            log_fn(&format!(
                "web console restarting after port change (was 127.0.0.1:{old_port})"
            ));
        }
        if self.retry_after.is_some_and(|until| now < until) {
            return;
        }
        match spawn_server(
            self.state_dir.clone(),
            self.cfg_path.clone(),
            cfg.web.port,
            Arc::clone(&self.daemon_stop),
        ) {
            Ok(handle) => {
                let bound_port = handle.port;
                log_fn(&format!(
                    "web console listening on http://127.0.0.1:{bound_port}"
                ));
                if cfg.web.auto_open {
                    if let Ok(token) = ensure_web_token(&self.state_dir) {
                        let url = format!("http://127.0.0.1:{bound_port}/auth?token={token}");
                        let _ = open_in_browser(&url);
                    }
                }
                self.handle = Some(handle);
                self.configured_port = Some(cfg.web.port);
                self.spawned_at = Some(now);
                self.retry_after = None;
            }
            Err(e) => {
                log_fn(&format!(
                    "error: web console failed to start (daemon continues): {e:#}"
                ));
                self.retry_after = Some(now + WEB_START_RETRY_BACKOFF);
            }
        }
    }

    pub fn stop_and_join(&mut self) {
        if let Some(mut handle) = self.handle.take() {
            handle.stop_and_join();
        }
        self.configured_port = None;
        self.spawned_at = None;
    }

    #[cfg(test)]
    pub fn is_running(&self) -> bool {
        self.handle.is_some()
    }

    #[cfg(test)]
    pub fn bound_port(&self) -> Option<u16> {
        self.handle.as_ref().map(|h| h.port)
    }
}

fn run_accept_loop(server: Arc<Server>, ctx: Arc<WebContext>, body_read_active: Arc<AtomicUsize>) {
    while !ctx.should_stop() {
        match server.recv_timeout(Duration::from_millis(200)) {
            Ok(Some(request)) => {
                if ctx.should_stop() {
                    break;
                }
                let worker_ctx = Arc::clone(&ctx);
                let counter = Arc::clone(&body_read_active);
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                    handle_request(worker_ctx, request, counter);
                }));
                if result.is_err() {
                    let paths = DaemonPaths::new(&ctx.state_dir);
                    let stamped = format!(
                        "{} error: web console handler panicked; worker recovered",
                        moss_core::slot::rfc3339(moss_core::slot::now_ms())
                    );
                    let _ = moss_core::daemon::append_log(&paths.log, &stamped);
                }
            }
            Ok(None) => {}
            Err(err) => {
                if !ctx.should_stop() {
                    // `tiny_http` exits its internal accept thread and closes the listening
                    // TCP socket permanently on any `accept()` error (e.g. EMFILE/ECONNABORTED),
                    // delivering that error once via `recv_timeout`. Signal `web_stop` (NEVER
                    // `daemon_stop`) and break so `WebConsoleSupervisor` immediately rebinds.
                    let paths = DaemonPaths::new(&ctx.state_dir);
                    let stamped = format!(
                        "{} error: web console accept loop failed ({err}); restarting listener",
                        moss_core::slot::rfc3339(moss_core::slot::now_ms())
                    );
                    let _ = moss_core::daemon::append_log(&paths.log, &stamped);
                    ctx.web_stop.store(true, Ordering::SeqCst);
                    for _ in 0..HTTP_WORKER_THREADS {
                        server.unblock();
                    }
                }
                break;
            }
        }
    }
}

// ---------------------------------------------------------------- Request Router & Middleware

fn header_value<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request
        .headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

/// Return a header value only when it appears at most once; duplicate security-critical
/// headers (`Host`, `Origin`, `Sec-Fetch-Site`) return `Err(())` so callers reject them.
fn single_header_value<'a>(
    request: &'a Request,
    name: &str,
) -> std::result::Result<Option<&'a str>, ()> {
    let mut found: Option<&'a str> = None;
    for h in request.headers() {
        if h.field.as_str().as_str().eq_ignore_ascii_case(name) {
            if found.is_some() {
                return Err(());
            }
            found = Some(h.value.as_str());
        }
    }
    Ok(found)
}

fn handle_request(ctx: Arc<WebContext>, request: Request, body_read_active: Arc<AtomicUsize>) {
    // 1. Strict Host allowlist on EVERY request (blocks DNS Rebinding and duplicate Host smuggling).
    let host_hdr = match single_header_value(&request, "Host") {
        Ok(v) => v,
        Err(()) => {
            send_response(
                request,
                ctx.json_error(
                    400,
                    "duplicate_host",
                    "Duplicate Host header is not allowed",
                ),
            );
            return;
        }
    };
    if !check_host(host_hdr, ctx.port) {
        send_response(
            request,
            ctx.json_error(403, "forbidden_host", "Host header is not allowed"),
        );
        return;
    }

    let method = request.method().clone();
    let raw_url = request.url().to_string();
    let (raw_path, query) = split_url(&raw_url);
    let path = normalize_path(raw_path);

    // 2. One-time URL token exchange: GET /auth?token=<hex>[&next=<local-path>]
    if path == "/auth" {
        if method != Method::Get {
            send_response(
                request,
                ctx.json_error(405, "method_not_allowed", "Use GET for /auth"),
            );
            return;
        }
        let Some(token_param) = url_query_param(query, "token") else {
            send_response(
                request,
                ctx.json_error(401, "unauthorized", "Missing token parameter"),
            );
            return;
        };
        let exchanged = ctx.exchange_url_token(&token_param);
        match exchanged {
            Some((sid, _csrf)) => {
                let next_param = url_query_param(query, "next");
                let redirect_to = sanitize_auth_next(next_param.as_deref());
                let mut resp = WebResponse::redirect(&redirect_to);
                resp.add_header("Set-Cookie", format_session_cookie(&sid));
                send_response(request, resp);
            }
            None => {
                send_response(
                    request,
                    ctx.json_error(401, "unauthorized", "Invalid web console token"),
                );
            }
        }
        return;
    }

    // 3. API surface (`/api/v1/*`)
    if path.starts_with("/api/") {
        let cookie_hdr = header_value(&request, "Cookie").map(str::to_string);
        let auth_hdr = header_value(&request, "Authorization").map(str::to_string);
        let origin_hdr = match single_header_value(&request, "Origin") {
            Ok(v) => v.map(str::to_string),
            Err(()) => {
                send_response(
                    request,
                    ctx.json_error(
                        400,
                        "duplicate_origin",
                        "Duplicate Origin header is not allowed",
                    ),
                );
                return;
            }
        };
        let sfs_hdr = match single_header_value(&request, "Sec-Fetch-Site") {
            Ok(v) => v.map(str::to_string),
            Err(()) => {
                send_response(
                    request,
                    ctx.json_error(
                        400,
                        "duplicate_sec_fetch_site",
                        "Duplicate Sec-Fetch-Site header is not allowed",
                    ),
                );
                return;
            }
        };
        let csrf_hdr = header_value(&request, CSRF_HEADER_NAME).map(str::to_string);

        let Some((session_auth, auth_epoch)) =
            ctx.authenticate_request(cookie_hdr.as_deref(), auth_hdr.as_deref())
        else {
            send_response(
                request,
                ctx.json_error(401, "unauthorized", "Authentication required"),
            );
            return;
        };

        let is_mutation = matches!(
            method,
            Method::Post | Method::Patch | Method::Delete | Method::Put
        );
        if is_mutation {
            if !check_origin_and_fetch_site(origin_hdr.as_deref(), sfs_hdr.as_deref(), ctx.port) {
                send_response(
                    request,
                    ctx.json_error(403, "forbidden_origin", "Cross-origin mutation rejected"),
                );
                return;
            }
            if !check_csrf(&session_auth, csrf_hdr.as_deref()) {
                send_response(
                    request,
                    ctx.json_error(403, "csrf_invalid", "Missing or invalid X-Moss-CSRF header"),
                );
                return;
            }
        }

        // SSE endpoint hands off ownership of `request` to a bounded sync worker thread.
        if path == "/api/v1/events" {
            if method != Method::Get {
                send_response(
                    request,
                    ctx.json_error(405, "method_not_allowed", "Use GET for /api/v1/events"),
                );
                return;
            }
            api_switches_sse::spawn_sse_stream(ctx, request, auth_epoch);
            return;
        }

        let (request, body) = if is_mutation {
            match read_request_body_with_timeout(request, &body_read_active, HTTP_BODY_READ_TIMEOUT)
            {
                BodyReadOutcome::Ready(req, b) => (req, b),
                BodyReadOutcome::Error(req, status) => {
                    let (code, msg) = match status {
                        413 => ("payload_too_large", "Request body too large"),
                        503 => ("busy", "Too many concurrent request body reads"),
                        _ => ("body_error", "Request body invalid or too large"),
                    };
                    send_response(req, ctx.json_error(status, code, msg));
                    return;
                }
                BodyReadOutcome::TimedOut => {
                    // Request body stalled beyond `HTTP_BODY_READ_TIMEOUT`; worker is freed.
                    return;
                }
            }
        } else {
            (request, Vec::new())
        };

        let resp = route_api(&ctx, &method, &path, query, &body, &session_auth);
        send_response(request, resp);
        return;
    }

    // 4. Static frontend / SPA fallback
    if method == Method::Get {
        let resp = assets::serve_static_or_placeholder(&path, ctx.port);
        send_response(request, resp);
    } else {
        send_response(
            request,
            ctx.json_error(405, "method_not_allowed", "Method not allowed"),
        );
    }
}

/// Dispatch authenticated `/api/v1/*` routes.
///
/// HARD INVARIANT: Physically ZERO approval/decision routes are registered anywhere here.
fn route_api(
    ctx: &WebContext,
    method: &Method,
    path: &str,
    query: &str,
    body: &[u8],
    auth: &auth::SessionAuth,
) -> WebResponse {
    match (method, path) {
        // Auth & Identity
        (Method::Get, "/api/v1/auth/session") => ctx.json_ok(json!({
            "authenticated": true,
            "csrf_token": auth.csrf_token(),
            "port": ctx.port,
            "approval_channel": "slack_owner_only",
            "capabilities": capabilities_json(ctx),
        })),
        (Method::Get, "/api/v1/identity") => api_overview_todos::handle_identity(ctx),
        (Method::Get, "/api/v1/identity/avatar") => api_overview_todos::handle_identity_avatar(ctx),

        // 01 Overview
        (Method::Get, "/api/v1/overview") => api_overview_todos::handle_overview(ctx),
        (Method::Post, "/api/v1/overview/dispatch-diagnose") => {
            api_overview_todos::handle_overview_dispatch_diagnose(ctx, body)
        }

        // 02 Todos / Deliverables / Inbox / Media
        (Method::Get, "/api/v1/todos") => api_overview_todos::handle_todos_list(ctx),
        (Method::Post, "/api/v1/todos") => api_overview_todos::handle_todos_create(ctx, body),
        (Method::Post, "/api/v1/todos/dispatch") => {
            api_overview_todos::handle_todos_dispatch(ctx, body)
        }
        (Method::Get, "/api/v1/deliverables") => {
            api_overview_todos::handle_deliverables(ctx, query)
        }
        (Method::Get, "/api/v1/inbox") => api_overview_todos::handle_inbox(ctx, query),
        (Method::Post, "/api/v1/inbox/dispatch-action") => {
            api_overview_todos::handle_inbox_dispatch_action(ctx, body)
        }
        (Method::Get, "/api/v1/files/media") => api_overview_todos::handle_files_media(ctx, query),
        (Method::Get, "/api/v1/files/text-chunk") => {
            api_overview_todos::handle_files_text_chunk(ctx, query)
        }

        // 03 Knowledge
        (Method::Get, "/api/v1/knowledge/memory") => {
            api_knowledge_contacts::handle_knowledge_memory(ctx, query)
        }
        (Method::Get, "/api/v1/knowledge/persona") => {
            api_knowledge_contacts::handle_knowledge_persona(ctx)
        }
        (Method::Post, "/api/v1/knowledge/persona/dials") => {
            api_knowledge_contacts::handle_update_persona_dials(ctx, body)
        }
        (Method::Get, "/api/v1/knowledge/dream") => {
            api_knowledge_contacts::handle_knowledge_dream_get(ctx)
        }
        (Method::Post, "/api/v1/knowledge/dream/config") => {
            api_knowledge_contacts::handle_knowledge_dream_config(ctx, body)
        }
        (Method::Post, "/api/v1/knowledge/dream/run") => {
            api_knowledge_contacts::handle_knowledge_dream_run(ctx, body)
        }
        (Method::Post, "/api/v1/knowledge/open-finder") => {
            api_knowledge_contacts::handle_knowledge_open_finder(ctx, body)
        }
        (Method::Post, "/api/v1/knowledge/sync-identity") => {
            api_knowledge_contacts::handle_knowledge_sync_identity(ctx)
        }
        (Method::Post, "/api/v1/knowledge/dispatch-tidy") => {
            api_knowledge_contacts::handle_knowledge_dispatch_tidy(ctx, body)
        }
        (Method::Put, "/api/v1/knowledge/doc") => {
            api_knowledge_contacts::handle_knowledge_doc_put(ctx, body)
        }

        // 04 Contacts & Team (`moss-team`)
        (Method::Get, "/api/v1/contacts") => api_knowledge_contacts::handle_contacts(ctx),
        (Method::Get, "/api/v1/team/topology") => api_team::handle_team_topology(ctx),
        (Method::Post, "/api/v1/team/enroll") => api_team::handle_team_enroll(ctx, body),
        (Method::Post, "/api/v1/team/unenroll") => api_team::handle_team_unenroll(ctx, body),
        (Method::Patch, "/api/v1/team/member") => api_team::handle_team_member_patch(ctx, body),
        (Method::Post, "/api/v1/team/links") => api_team::handle_team_links_create(ctx, body),
        (Method::Delete, "/api/v1/team/links") => api_team::handle_team_links_delete(ctx, body),
        (Method::Post, "/api/v1/team/sync") => api_team::handle_team_sync(ctx, body),

        // 05 Audit (Strictly Read-Only + Safe Triage Dispatch)
        (Method::Get, "/api/v1/audit") => api_audit_skills::handle_audit(ctx, query),
        (Method::Get, "/api/v1/audit/board") => api_audit_skills::handle_audit_board(ctx, query),
        (Method::Get, "/api/v1/audit/export") => api_audit_skills::handle_audit_export(ctx),
        (Method::Post, "/api/v1/audit/dispatch-triage") => {
            api_audit_skills::handle_audit_dispatch_triage(ctx, body)
        }

        // 06 Skills (Read-Only + Override Reset + Upgrade Dispatch; ZERO proposal approve/deny routes)
        (Method::Get, "/api/v1/skills") => api_audit_skills::handle_skills(ctx, query),
        (Method::Post, "/api/v1/skills/check-updates") => {
            api_audit_skills::handle_skills_check_updates(ctx)
        }
        (Method::Post, "/api/v1/skills/dispatch-upgrade") => {
            api_audit_skills::handle_skills_dispatch_upgrade(ctx, body)
        }

        // 07 Runtime & 5-Watch Patrol Inspector
        (Method::Get, "/api/v1/runtime/watch") => api_runtime_watch::handle_runtime_watch(ctx),
        (Method::Get, "/api/v1/agy/accounts") => api_runtime_watch::handle_agy_accounts(ctx),
        (Method::Post, "/api/v1/agy/quota/refresh") => {
            api_runtime_watch::handle_agy_quota_refresh(ctx)
        }
        (Method::Post, "/api/v1/runtime/check") => api_runtime_watch::handle_runtime_check(ctx),
        (Method::Post, "/api/v1/runtime/reconcile") => {
            api_runtime_watch::handle_runtime_reconcile(ctx)
        }
        (Method::Post, "/api/v1/runtime/dispatch-upgrade") => {
            api_runtime_watch::handle_runtime_dispatch_upgrade(ctx, body)
        }
        (Method::Post, "/api/v1/debug/client-event") => {
            api_runtime_watch::handle_debug_client_event(ctx, body)
        }

        // 08 P2P Mesh Topology, Ping & Outbox Flush
        (Method::Get, "/api/v1/mesh/topology") => api_mesh::handle_mesh_topology(ctx),
        (Method::Post, "/api/v1/mesh/ping") => api_mesh::handle_mesh_ping(ctx, body),
        (Method::Post, "/api/v1/mesh/flush") => api_mesh::handle_mesh_flush(ctx, body),

        // Footer 3 Exclusive Runtime Switches & Unified Fleet Cron
        (Method::Get, "/api/v1/switches") => api_switches_sse::handle_switches_get(ctx),
        (Method::Patch, "/api/v1/switches") => api_switches_sse::handle_switches_patch(ctx, body),
        (Method::Post, "/api/v1/switches/rotate-token") => {
            api_switches_sse::handle_switches_rotate_token(ctx)
        }
        (Method::Get, "/api/v1/cron") => api_switches_sse::handle_cron_list(ctx),
        (Method::Post, "/api/v1/cron") => api_switches_sse::handle_cron_create(ctx, body),

        // Dynamic path parameters
        _ => route_dynamic_api(ctx, method, path, query, body),
    }
}

fn route_dynamic_api(
    ctx: &WebContext,
    method: &Method,
    path: &str,
    query: &str,
    body: &[u8],
) -> WebResponse {
    // `/api/v1/mesh/peers/:peer/sessions` and `/api/v1/mesh/peers/:peer/send`
    if let Some(rest) = path.strip_prefix("/api/v1/mesh/peers/") {
        if let Some(raw_peer) = rest.strip_suffix("/sessions") {
            if !raw_peer.contains('/') && !raw_peer.is_empty() {
                if *method == Method::Get {
                    let peer = percent_decode_path(raw_peer);
                    return api_mesh::handle_mesh_peer_sessions(ctx, &peer, query);
                }
                return ctx.json_error(405, "method_not_allowed", "Method not allowed");
            }
        } else if let Some(raw_peer) = rest.strip_suffix("/send") {
            if !raw_peer.contains('/') && !raw_peer.is_empty() {
                if *method == Method::Post {
                    let peer = percent_decode_path(raw_peer);
                    return api_mesh::handle_mesh_peer_send(ctx, &peer, body);
                }
                return ctx.json_error(405, "method_not_allowed", "Method not allowed");
            }
        }
    }

    // `/api/v1/cron/:id/run` and `/api/v1/cron/:id`
    if let Some(rest) = path.strip_prefix("/api/v1/cron/") {
        if let Some(raw_id) = rest.strip_suffix("/run") {
            if !raw_id.contains('/') && !raw_id.is_empty() {
                if *method == Method::Post {
                    let id = percent_decode_path(raw_id);
                    return api_switches_sse::handle_cron_run(ctx, &id);
                }
                return ctx.json_error(405, "method_not_allowed", "Method not allowed");
            }
        } else if !rest.contains('/') && !rest.is_empty() {
            let id = percent_decode_path(rest);
            return match method {
                Method::Put | Method::Patch => api_switches_sse::handle_cron_update(ctx, &id, body),
                Method::Delete => api_switches_sse::handle_cron_delete(ctx, &id),
                _ => ctx.json_error(405, "method_not_allowed", "Method not allowed"),
            };
        }
    }

    // `/api/v1/team/member/:slot_id/mute-stop`
    if let Some(rest) = path.strip_prefix("/api/v1/team/member/") {
        if let Some(raw_slot_id) = rest.strip_suffix("/mute-stop") {
            if !raw_slot_id.contains('/') && !raw_slot_id.is_empty() {
                if *method == Method::Post {
                    let slot_id = percent_decode_path(raw_slot_id);
                    return api_switches_sse::handle_team_member_mute_stop(ctx, &slot_id, body);
                }
                return ctx.json_error(405, "method_not_allowed", "Method not allowed");
            }
        }
    }

    // `/api/v1/todos/:id/move`, `/api/v1/todos/:id/dispatch`, and `/api/v1/todos/:id`
    if let Some(rest) = path.strip_prefix("/api/v1/todos/") {
        if let Some(raw_id) = rest.strip_suffix("/move") {
            if !raw_id.contains('/') && !raw_id.is_empty() {
                if *method == Method::Post {
                    let id = percent_decode_path(raw_id);
                    return api_overview_todos::handle_todos_move(ctx, &id, body);
                }
                return ctx.json_error(405, "method_not_allowed", "Method not allowed");
            }
        } else if let Some(raw_id) = rest.strip_suffix("/dispatch") {
            if !raw_id.contains('/') && !raw_id.is_empty() {
                if *method == Method::Post {
                    let id = percent_decode_path(raw_id);
                    return api_overview_todos::handle_todo_item_dispatch(ctx, &id, body);
                }
                return ctx.json_error(405, "method_not_allowed", "Method not allowed");
            }
        } else if !rest.contains('/') && !rest.is_empty() {
            let id = percent_decode_path(rest);
            return match method {
                Method::Patch => api_overview_todos::handle_todos_patch(ctx, &id, body),
                Method::Delete => api_overview_todos::handle_todos_delete(ctx, &id),
                _ => ctx.json_error(405, "method_not_allowed", "Method not allowed"),
            };
        }
    }

    // `/api/v1/contacts/:uid/reveal-notes`, `/api/v1/contacts/:uid/follow`, `/api/v1/contacts/:uid/profile`, and `/api/v1/contacts/:uid/avatar`
    if let Some(rest) = path.strip_prefix("/api/v1/contacts/") {
        if let Some(raw_uid) = rest.strip_suffix("/reveal-notes") {
            if !raw_uid.contains('/') && !raw_uid.is_empty() {
                if *method == Method::Post {
                    let uid = percent_decode_path(raw_uid);
                    return api_knowledge_contacts::handle_contacts_reveal_notes(ctx, &uid);
                }
                return ctx.json_error(405, "method_not_allowed", "Method not allowed");
            }
        } else if let Some(raw_uid) = rest.strip_suffix("/follow") {
            if !raw_uid.contains('/') && !raw_uid.is_empty() {
                if *method == Method::Post {
                    let uid = percent_decode_path(raw_uid);
                    return api_knowledge_contacts::handle_contacts_follow(ctx, &uid, body);
                }
                return ctx.json_error(405, "method_not_allowed", "Method not allowed");
            }
        } else if let Some(raw_uid) = rest.strip_suffix("/profile") {
            if !raw_uid.contains('/') && !raw_uid.is_empty() {
                if *method == Method::Post {
                    let uid = percent_decode_path(raw_uid);
                    return api_knowledge_contacts::handle_contacts_profile_update(ctx, &uid, body);
                }
                return ctx.json_error(405, "method_not_allowed", "Method not allowed");
            }
        } else if let Some(raw_uid) = rest.strip_suffix("/avatar") {
            if !raw_uid.contains('/') && !raw_uid.is_empty() {
                if *method == Method::Get {
                    let uid = percent_decode_path(raw_uid);
                    return api_knowledge_contacts::handle_contact_avatar(ctx, &uid);
                }
                return ctx.json_error(405, "method_not_allowed", "Method not allowed");
            }
        }
    }

    // `/api/v1/channels/:cid/roles`
    if let Some(rest) = path.strip_prefix("/api/v1/channels/") {
        if let Some(raw_cid) = rest.strip_suffix("/roles") {
            if !raw_cid.contains('/') && !raw_cid.is_empty() {
                if matches!(*method, Method::Post | Method::Put) {
                    let cid = percent_decode_path(raw_cid);
                    return api_knowledge_contacts::handle_channel_roles(ctx, &cid, body);
                }
                return ctx.json_error(405, "method_not_allowed", "Method not allowed");
            }
        }
    }

    // `/api/v1/audit/:id` (GET only — single sanitized audit row lookup for in-place drawer)
    if let Some(raw_id) = path.strip_prefix("/api/v1/audit/") {
        if !raw_id.contains('/') && !raw_id.is_empty() {
            if *method == Method::Get {
                let id = percent_decode_path(raw_id);
                return api_audit_skills::handle_audit_detail(ctx, &id);
            }
            return ctx.json_error(405, "method_not_allowed", "Method not allowed");
        }
    }

    // `/api/v1/skills/builtin/:name/override/reset`
    if let Some(rest) = path.strip_prefix("/api/v1/skills/builtin/") {
        if let Some(raw_name) = rest.strip_suffix("/override/reset") {
            if !raw_name.contains('/') && !raw_name.is_empty() {
                if *method == Method::Post {
                    let name = percent_decode_path(raw_name);
                    return api_audit_skills::handle_skill_builtin_override_reset(ctx, &name);
                }
                return ctx.json_error(405, "method_not_allowed", "Method not allowed");
            }
        }
    }

    // `/api/v1/skills/:id` (GET only — strictly NO proposal approve/deny/reject endpoints!)
    if let Some(raw_id) = path.strip_prefix("/api/v1/skills/") {
        if !raw_id.contains('/') && !raw_id.is_empty() {
            if *method == Method::Get {
                let id = percent_decode_path(raw_id);
                return api_audit_skills::handle_skill_detail(ctx, &id);
            }
            return ctx.json_error(405, "method_not_allowed", "Method not allowed");
        }
    }

    ctx.json_error(404, "not_found", "Endpoint not found")
}

// ---------------------------------------------------------------- CLI (`cc-moss moss web`)

pub struct WebCliArgs {
    pub print_url: bool,
    pub no_open: bool,
    pub rotate_token: bool,
    pub port: Option<u16>,
    pub serve: bool,
}

/// `cc-moss moss web [--print-url] [--no-open] [--rotate-token] [--port <u16>] [--serve]`
pub fn run_cli(args: WebCliArgs) -> Result<()> {
    let state_dir = effective_state_dir();
    super::proactive::refuse_any_agent_role(&state_dir, "manage or launch the Web Console")?;
    let cfg_path = effective_config_path();
    let cfg = Config::load_from(&cfg_path).unwrap_or_default();
    ensure_web_console_allowed(&cfg)?;

    let token = if args.rotate_token {
        rotate_web_token(&state_dir).context("rotate web-token")?
    } else {
        ensure_web_token(&state_dir).context("ensure web-token")?
    };

    if args.serve {
        #[cfg(unix)]
        let _ = super::daemon::raise_nofile_rlimit(8192);
        let requested_port = args.port.unwrap_or(cfg.web.port);
        if requested_port != 0 && requested_port < 1024 {
            bail!("invalid web console port `{requested_port}` (expected 0 or 1024..=65535)");
        }
        let stop = Arc::new(AtomicBool::new(false));
        for sig in [
            signal_hook::consts::SIGTERM,
            signal_hook::consts::SIGINT,
            signal_hook::consts::SIGHUP,
        ] {
            let _ = signal_hook::flag::register(sig, Arc::clone(&stop));
        }
        let mut handle = spawn_server(state_dir, cfg_path, requested_port, Arc::clone(&stop))?;
        let url = format!("http://127.0.0.1:{}/auth?token={token}", handle.port);
        if args.print_url || args.no_open {
            println!("{url}");
            let _ = std::io::stdout().flush();
        } else {
            let _ = open_in_browser(&url);
            println!("http://127.0.0.1:{}", handle.port);
            let _ = std::io::stdout().flush();
        }
        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
        }
        handle.stop_and_join();
        return Ok(());
    }

    let port = args
        .port
        .or_else(|| read_bound_port(&state_dir))
        .unwrap_or(cfg.web.port.max(1));
    let port = if port == 0 { DEFAULT_WEB_PORT } else { port };
    let url = format!("http://127.0.0.1:{port}/auth?token={token}");

    if args.print_url || args.no_open {
        // Print ONLY the authenticated URL to stdout (never logged to audit.jsonl or daemon.log).
        println!("{url}");
        return Ok(());
    }

    open_in_browser(&url)?;
    println!(
        "{}",
        tr!(
            format!("Opened Moss Web Console at http://127.0.0.1:{port}"),
            format!("已在浏览器打开控制台：http://127.0.0.1:{port}")
        )
    );
    Ok(())
}

fn effective_state_dir() -> PathBuf {
    if std::env::var_os("CC_MOSS_STATE_DIR").is_some_and(|v| !v.is_empty()) {
        return moss_core::store_dir::state_dir();
    }
    super::daemon::state()
}

fn effective_config_path() -> PathBuf {
    if std::env::var_os("CC_MOSS_CONFIG").is_some_and(|v| !v.is_empty()) {
        return moss_core::config::config_path();
    }
    super::daemon::pinned_config().unwrap_or_else(moss_core::config::config_path)
}

fn open_in_browser(url: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(not(target_os = "macos"))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    let status = cmd
        .status()
        .context("failed to open web console in browser")?;
    if !status.success() {
        bail!("browser launcher exited with status {status}");
    }
    Ok(())
}

// ---------------------------------------------------------------- Shared HTTP Helpers

struct BodyReadSlotGuard(Arc<AtomicUsize>);

impl Drop for BodyReadSlotGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn try_acquire_body_read_slot(active: &Arc<AtomicUsize>) -> Option<BodyReadSlotGuard> {
    let mut cur = active.load(Ordering::Acquire);
    while cur < MAX_CONCURRENT_BODY_READS {
        match active.compare_exchange_weak(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return Some(BodyReadSlotGuard(Arc::clone(active))),
            Err(next) => cur = next,
        }
    }
    None
}

fn read_request_body(request: &mut Request) -> Result<Vec<u8>, u16> {
    if let Some(len) = request.body_length() {
        if len > MAX_REQUEST_BODY_BYTES {
            return Err(413);
        }
    }
    let mut buf = Vec::new();
    request
        .as_reader()
        .take((MAX_REQUEST_BODY_BYTES as u64) + 1)
        .read_to_end(&mut buf)
        .map_err(|_| 400u16)?;
    if buf.len() > MAX_REQUEST_BODY_BYTES {
        return Err(413);
    }
    Ok(buf)
}

enum BodyReadOutcome {
    Ready(Request, Vec<u8>),
    Error(Request, u16),
    TimedOut,
}

/// Read an HTTP request body with a hard wall-clock timeout so a stalled or half-open
/// client cannot permanently pin one of the bounded HTTP worker threads.
fn read_request_body_with_timeout(
    mut request: Request,
    active: &Arc<AtomicUsize>,
    timeout: Duration,
) -> BodyReadOutcome {
    if let Some(len) = request.body_length() {
        if len == 0 {
            return BodyReadOutcome::Ready(request, Vec::new());
        }
        if len > MAX_REQUEST_BODY_BYTES {
            return BodyReadOutcome::Error(request, 413);
        }
    }
    let Some(guard) = try_acquire_body_read_slot(active) else {
        return BodyReadOutcome::Error(request, 503);
    };
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let spawned = std::thread::Builder::new()
        .name("moss-web-body-read".into())
        .spawn(move || {
            let _guard = guard;
            let res = read_request_body(&mut request);
            let _ = tx.send((request, res));
        });
    if spawned.is_err() {
        return BodyReadOutcome::TimedOut;
    }
    match rx.recv_timeout(timeout) {
        Ok((req, Ok(body))) => BodyReadOutcome::Ready(req, body),
        Ok((req, Err(status))) => BodyReadOutcome::Error(req, status),
        Err(_) => BodyReadOutcome::TimedOut,
    }
}

fn split_url(raw: &str) -> (&str, &str) {
    match raw.split_once('?') {
        Some((p, q)) => (p, q),
        None => (raw, ""),
    }
}

fn normalize_path(raw: &str) -> String {
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Validate an optional `/auth?token=<hex>&next=<path>` redirect target.
///
/// Accepts ONLY local relative paths starting with a single `/` (e.g. `/status?tab=mesh`,
/// `/work`), rejecting protocol-relative (`//...`), backslash (`/\...`, any `\`), empty,
/// whitespace/control/non-ASCII characters, overly long values, or scheme prefixes
/// (`http:`, `https:`, `javascript:`, `data:`). Any invalid or missing input safely falls back to `"/"`.
pub(crate) fn sanitize_auth_next(raw: Option<&str>) -> String {
    let Some(s) = raw else {
        return "/".to_string();
    };
    if s.is_empty() || s.len() > 512 {
        return "/".to_string();
    }
    if !s.starts_with('/') || s.starts_with("//") || s.starts_with("/\\") {
        return "/".to_string();
    }
    if s.contains('\\') || !s.bytes().all(|b| b.is_ascii_graphic()) {
        return "/".to_string();
    }
    let path_only = s.split(['?', '#']).next().unwrap_or(s);
    if path_only.contains("://") {
        return "/".to_string();
    }
    let lower = path_only.to_ascii_lowercase();
    if lower.starts_with("/http:")
        || lower.starts_with("/https:")
        || lower.starts_with("/javascript:")
        || lower.starts_with("/data:")
    {
        return "/".to_string();
    }
    s.to_string()
}

pub(crate) fn url_query_param(query: &str, key: &str) -> Option<String> {
    if query.is_empty() {
        return None;
    }
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        if percent_decode_query(k) == key {
            return Some(percent_decode_query(v));
        }
    }
    None
}

/// Percent-decode a URL path segment (RFC 3986: preserves literal `+` as `+`).
pub(crate) fn percent_decode_path(raw: &str) -> String {
    percent_decode_impl(raw, false)
}

/// Percent-decode an `application/x-www-form-urlencoded` query component (`+` -> space).
pub(crate) fn percent_decode_query(raw: &str) -> String {
    percent_decode_impl(raw, true)
}

fn percent_decode_impl(raw: &str, plus_as_space: bool) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        } else if plus_as_space && bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn percent_encode_query(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Strictly read a regular non-symlink UTF-8 text file capped at `max_bytes`.
pub(crate) fn read_regular_text_no_follow(path: &Path, max_bytes: usize) -> Option<String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    if !file.metadata().ok()?.file_type().is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(max_bytes as u64).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_normalization_and_percent_decoding_distinguish_path_and_query() {
        assert_eq!(normalize_path(""), "/");
        assert_eq!(normalize_path("/"), "/");
        assert_eq!(normalize_path("//"), "/");
        assert_eq!(normalize_path("///"), "/");
        assert_eq!(normalize_path("/api/v1/todos/"), "/api/v1/todos");

        assert_eq!(percent_decode_path("a+b%20c"), "a+b c");
        assert_eq!(percent_decode_query("a+b%20c"), "a b c");
    }

    #[test]
    fn sanitize_auth_next_accepts_safe_local_paths_and_blocks_open_redirects() {
        // Valid local relative paths
        assert_eq!(sanitize_auth_next(Some("/")), "/");
        assert_eq!(sanitize_auth_next(Some("/work")), "/work");
        assert_eq!(
            sanitize_auth_next(Some("/status?tab=mesh")),
            "/status?tab=mesh"
        );
        assert_eq!(
            sanitize_auth_next(Some("/knowledge?scope=channel:C0123456789#top")),
            "/knowledge?scope=channel:C0123456789#top"
        );

        // Missing or empty -> "/"
        assert_eq!(sanitize_auth_next(None), "/");
        assert_eq!(sanitize_auth_next(Some("")), "/");

        // Open-redirect, scheme, backslash, control-char, and header-injection payloads -> "/"
        for evil in [
            "//evil.com",
            "//evil.com/status",
            "/\\evil.com",
            "/status\\evil",
            "https://evil.com",
            "http://127.0.0.1:17420/status",
            "javascript:alert(1)",
            "data:text/html,hi",
            "/http://evil.com",
            "/https:evil.com",
            "/javascript:alert(1)",
            "/status\r\nSet-Cookie: pwn=1",
            "/status\nLocation: https://evil.com",
            "/status\0/extra",
            " /status",
            "/status with spaces",
            "status?tab=mesh",
        ] {
            assert_eq!(
                sanitize_auth_next(Some(evil)),
                "/",
                "must reject unsafe next redirect `{evil:?}`"
            );
        }
    }

    #[test]
    fn dropping_web_server_handle_never_sets_daemon_stop() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("state");
        let cfg_path = dir.path().join("config.toml");
        let daemon_stop = Arc::new(AtomicBool::new(false));
        let mut handle =
            spawn_server(state_dir, cfg_path, 0, Arc::clone(&daemon_stop)).expect("spawn server");
        handle.stop_and_join();
        drop(handle);
        assert!(
            !daemon_stop.load(Ordering::SeqCst),
            "WebServerHandle shutdown/Drop must NEVER flip daemon_stop"
        );
    }

    #[cfg(unix)]
    #[test]
    fn daemon_nofile_rlimit_raises_soft_limit_safely() {
        let res = super::super::daemon::raise_nofile_rlimit(4096);
        assert!(res.is_some(), "raise_nofile_rlimit should succeed on Unix");
        let (_, after) = res.unwrap();
        assert!(
            after >= 256,
            "effective soft RLIMIT_NOFILE must never drop below default (got {after})"
        );
    }

    #[test]
    fn web_console_supervisor_enforces_moss_kube_isolation_and_hot_toggles() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("state");
        let cfg_path = dir.path().join("config.toml");
        std::fs::create_dir_all(&state_dir).unwrap();
        let daemon_stop = Arc::new(AtomicBool::new(false));
        let mut sup = WebConsoleSupervisor::new(
            state_dir.clone(),
            cfg_path.clone(),
            Arc::clone(&daemon_stop),
        );
        let noop = |_: &str| {};
        let t0 = Instant::now();

        // 1. web.enabled = false (even in Host mode) -> zero server, zero web-token, zero web-port
        std::fs::write(
            &cfg_path,
            "[moss]\nenabled = true\nmode = \"host\"\n[web]\nenabled = false\nport = 0\n",
        )
        .unwrap();
        sup.tick(t0, &noop);
        assert!(!sup.is_running());
        assert!(!state_dir.join("daemon/web-token").exists());
        assert!(!state_dir.join("daemon/web-port").exists());

        // 2. Moss disabled + web.enabled = true -> starts dynamically in universal console mode!
        std::fs::write(
            &cfg_path,
            "[moss]\nenabled = false\n[web]\nenabled = true\nport = 0\n",
        )
        .unwrap();
        sup.tick(t0 + Duration::from_secs(3), &noop);
        assert!(sup.is_running());
        let port = sup.bound_port().expect("bound ephemeral port");
        assert!(port >= 1024);
        assert!(state_dir.join("daemon/web-token").exists());
        assert!(state_dir.join("daemon/web-port").exists());
        assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());

        // 3. Moss Steward mode + web.enabled = true -> stays running seamlessly!
        std::fs::write(
            &cfg_path,
            "[moss]\nenabled = true\nmode = \"steward\"\n[web]\nenabled = true\nport = 0\n",
        )
        .unwrap();
        sup.tick(t0 + Duration::from_secs(6), &noop);
        assert!(sup.is_running());
        assert_eq!(sup.bound_port(), Some(port));

        // 4. Moss Host mode + web.enabled = true -> stays running seamlessly!
        std::fs::write(
            &cfg_path,
            "[moss]\nenabled = true\nmode = \"host\"\n[web]\nenabled = true\nport = 0\n",
        )
        .unwrap();
        sup.tick(t0 + Duration::from_secs(9), &noop);
        assert!(sup.is_running());
        assert_eq!(sup.bound_port(), Some(port));

        // 5. Disable web.enabled -> stops immediately, unbinds port, removes web-port!
        std::fs::write(
            &cfg_path,
            "[moss]\nenabled = true\nmode = \"host\"\n[web]\nenabled = false\nport = 0\n",
        )
        .unwrap();
        sup.tick(t0 + Duration::from_secs(12), &noop);
        assert!(!sup.is_running());
        assert!(!state_dir.join("daemon/web-port").exists());
        // `tiny_http::Server::drop()` signals its internal accept thread asynchronously
        // without joining it, so wait briefly for the OS listener socket to unbind.
        let unbind_deadline = Instant::now() + Duration::from_secs(2);
        while std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            assert!(
                Instant::now() < unbind_deadline,
                "loopback port must be unbound after web.enabled turns off"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        sup.stop_and_join();
    }

    #[test]
    fn capability_guards_enforce_host_mode_and_slack_enabled() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("state");
        let cfg_path = dir.path().join("config.toml");
        std::fs::create_dir_all(&state_dir).unwrap();
        std::fs::write(
            &cfg_path,
            "[moss]\nenabled = true\nmode = \"steward\"\n[slack]\nenabled = false\n",
        )
        .unwrap();
        let ctx = WebContext {
            state_dir,
            cfg_path: cfg_path.clone(),
            port: 17420,
            auth: Mutex::new(AuthState::new("deadbeef".repeat(8))),
            auth_epoch: AtomicU64::new(0),
            web_stop: Arc::new(AtomicBool::new(false)),
            daemon_stop: Arc::new(AtomicBool::new(false)),
            sse_active: Arc::new(AtomicUsize::new(0)),
            sse_workers: Arc::new(Mutex::new(Vec::new())),
        };

        let host_err = require_host_mode(&ctx).unwrap_err();
        assert_eq!(host_err.status, 409);
        let host_json: Value = serde_json::from_slice(&host_err.body).unwrap();
        assert_eq!(host_json["error"], "capability_required");
        assert_eq!(host_json["code"], "capability_required");
        assert_eq!(host_json["required_capability"], "host_mode");

        let slack_err = require_slack_enabled(&ctx).unwrap_err();
        assert_eq!(slack_err.status, 409);
        let slack_json: Value = serde_json::from_slice(&slack_err.body).unwrap();
        assert_eq!(slack_json["error"], "capability_required");
        assert_eq!(slack_json["code"], "capability_required");
        assert_eq!(slack_json["required_capability"], "slack_enabled");

        std::fs::write(
            &cfg_path,
            "[moss]\nenabled = true\nmode = \"host\"\n[slack]\nenabled = true\n",
        )
        .unwrap();
        assert!(require_host_mode(&ctx).is_ok());
        assert!(require_slack_enabled(&ctx).is_ok());
    }

    #[test]
    fn web_console_supervisor_detects_dead_worker_and_respawns_with_backoff() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("state");
        let cfg_path = dir.path().join("config.toml");
        std::fs::create_dir_all(&state_dir).unwrap();
        std::fs::write(
            &cfg_path,
            "[moss]\nenabled = true\nmode = \"host\"\n[web]\nenabled = true\nport = 0\n",
        )
        .unwrap();

        let daemon_stop = Arc::new(AtomicBool::new(false));
        let mut sup = WebConsoleSupervisor::new(
            state_dir.clone(),
            cfg_path.clone(),
            Arc::clone(&daemon_stop),
        );
        let logs = std::cell::RefCell::new(Vec::<String>::new());
        let log_fn = |line: &str| logs.borrow_mut().push(line.to_string());
        let t0 = Instant::now();

        sup.tick(t0, &log_fn);
        assert!(sup.is_running());
        assert!(!sup.handle.as_ref().unwrap().has_dead_workers());

        // Simulate a worker thread exiting unexpectedly.
        let dead_worker = std::thread::spawn(|| {});
        while !dead_worker.is_finished() {
            std::thread::sleep(Duration::from_millis(5));
        }
        sup.handle.as_mut().unwrap().workers.push(dead_worker);
        assert!(sup.handle.as_ref().unwrap().has_dead_workers());

        // Next tick reaps the degraded server and schedules a backoff respawn.
        sup.tick(t0 + Duration::from_secs(3), &log_fn);
        assert!(!sup.is_running());
        assert!(logs
            .borrow()
            .iter()
            .any(|l| l.contains("worker thread(s) exited")));

        // Before backoff elapses, supervisor waits.
        sup.tick(t0 + Duration::from_secs(4), &log_fn);
        assert!(!sup.is_running());

        // Once backoff elapses, supervisor respawns cleanly.
        sup.tick(t0 + Duration::from_secs(6), &log_fn);
        assert!(sup.is_running());
        assert!(!sup.handle.as_ref().unwrap().has_dead_workers());

        sup.stop_and_join();
    }
}
