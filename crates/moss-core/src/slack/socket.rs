//! Synchronous Slack Socket Mode client (`tungstenite` + `native-tls`).
//!
//! - Immediately ACKs every `envelope_id` frame (`{"envelope_id":"..."}`) before
//!   dispatching business logic (Slack requires ACK within 3 seconds).
//! - Maintains a 120-second idle read watchdog to detect macOS sleep/wake
//!   half-open TCP connections and reconnect with a fresh `apps.connections.open`.
//! - Exponential reconnect backoff (`2s` -> `60s`), cleanly interruptible via
//!   `Arc<AtomicBool>`.

use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use serde_json::{json, Value};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Error as WsError, Message, WebSocket};

/// Idle watchdog timeout (macOS sleep/wake half-open connection detector).
pub const WATCHDOG_TIMEOUT: Duration = Duration::from_secs(120);
/// Wall-clock jump beyond monotonic elapsed time indicating macOS sleep/wake.
pub const SLEEP_WAKE_JUMP_THRESHOLD: Duration = Duration::from_secs(15);
/// Maximum wait for a Pong reply after sending an active post-wake Ping probe.
pub const WAKE_PING_DEADLINE: Duration = Duration::from_secs(5);
/// Minimum reconnect backoff.
pub const BACKOFF_MIN: Duration = Duration::from_secs(2);
/// Maximum reconnect backoff.
pub const BACKOFF_MAX: Duration = Duration::from_secs(60);
/// Bounded TCP connect timeout for Socket Mode handshakes.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Bounded TLS + WebSocket handshake read/write timeout.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
/// Maximum incoming WebSocket message size (2 MiB).
const MAX_WS_MESSAGE_BYTES: usize = 2 * 1024 * 1024;
/// Maximum incoming WebSocket frame size (1 MiB).
const MAX_WS_FRAME_BYTES: usize = 1024 * 1024;
/// Short socket poll slice so shutdown & `on_idle` ticks stay responsive.
const POLL_SLICE: Duration = Duration::from_millis(250);
/// Bounded frame queue capacity between the dedicated WS reader/ACK thread
/// and the worker loop so heavy business logic never stalls Slack's <3s ACK SLA.
const FRAME_QUEUE_CAPACITY: usize = 128;

/// Parsed Slack Socket Mode envelope frame.
#[derive(Debug, Clone, PartialEq)]
pub enum SocketFrame {
    Hello {
        num_connections: Option<u32>,
    },
    Disconnect {
        reason: String,
    },
    EventsApi {
        envelope_id: String,
        accepts_response_payload: bool,
        payload: Value,
    },
    Interactive {
        envelope_id: String,
        accepts_response_payload: bool,
        payload: Value,
    },
    Unknown {
        envelope_id: Option<String>,
        frame_type: String,
    },
}

impl SocketFrame {
    /// Envelope ID that must be ACKed immediately if present.
    pub fn envelope_id(&self) -> Option<&str> {
        match self {
            SocketFrame::EventsApi { envelope_id, .. }
            | SocketFrame::Interactive { envelope_id, .. } => Some(envelope_id.as_str()),
            SocketFrame::Unknown { envelope_id, .. } => envelope_id.as_deref(),
            SocketFrame::Hello { .. } | SocketFrame::Disconnect { .. } => None,
        }
    }

    /// True if Slack explicitly disabled Socket Mode (`disconnect` with `reason == "link_disabled"`).
    pub fn is_link_disabled(&self) -> bool {
        matches!(self, SocketFrame::Disconnect { reason } if reason == "link_disabled")
    }
}

/// Parse a raw JSON text frame received over Slack Socket Mode.
pub fn parse_frame(raw: &str) -> Result<SocketFrame, String> {
    let val: Value =
        serde_json::from_str(raw).map_err(|e| format!("invalid socket frame JSON: {e}"))?;
    let frame_type = val
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| "socket frame missing `type`".to_string())?;
    let envelope_id = val
        .get("envelope_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let accepts_response_payload = val
        .get("accepts_response_payload")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    match frame_type {
        "hello" => Ok(SocketFrame::Hello {
            num_connections: val
                .get("num_connections")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok()),
        }),
        "disconnect" => Ok(SocketFrame::Disconnect {
            reason: val
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string(),
        }),
        "events_api" => {
            let envelope_id =
                envelope_id.ok_or_else(|| "events_api frame missing envelope_id".to_string())?;
            let payload = val.get("payload").cloned().unwrap_or(Value::Null);
            Ok(SocketFrame::EventsApi {
                envelope_id,
                accepts_response_payload,
                payload,
            })
        }
        "interactive" => {
            let envelope_id =
                envelope_id.ok_or_else(|| "interactive frame missing envelope_id".to_string())?;
            let payload = val.get("payload").cloned().unwrap_or(Value::Null);
            Ok(SocketFrame::Interactive {
                envelope_id,
                accepts_response_payload,
                payload,
            })
        }
        other => Ok(SocketFrame::Unknown {
            envelope_id,
            frame_type: other.to_string(),
        }),
    }
}

/// Build the immediate ACK frame (`{"envelope_id":"..."}`).
pub fn build_ack(envelope_id: &str) -> String {
    json!({ "envelope_id": envelope_id }).to_string()
}

/// Exponential reconnect backoff clamped to `[BACKOFF_MIN, BACKOFF_MAX]` (2s -> 60s).
pub fn next_backoff(current: Duration) -> Duration {
    if current < BACKOFF_MIN {
        BACKOFF_MIN
    } else {
        current.saturating_mul(2).min(BACKOFF_MAX)
    }
}

/// Detect a macOS sleep/wake wall-clock jump: on macOS `Instant` (`mach_absolute_time`)
/// pauses during system sleep while `SystemTime` advances across the sleep interval.
/// Returns `true` when `wall_elapsed` exceeds `mono_elapsed` by more than
/// [`SLEEP_WAKE_JUMP_THRESHOLD`] (15s).
pub fn detect_sleep_wake_jump(mono_elapsed: Duration, wall_elapsed: Duration) -> bool {
    wall_elapsed > mono_elapsed.saturating_add(SLEEP_WAKE_JUMP_THRESHOLD)
}

/// Return `true` when either monotonic or wall-clock idle time since the last valid
/// frame meets or exceeds `watchdog_timeout`.
pub fn watchdog_expired(
    mono_elapsed: Duration,
    wall_elapsed: Duration,
    watchdog_timeout: Duration,
) -> bool {
    mono_elapsed >= watchdog_timeout || wall_elapsed >= watchdog_timeout
}

/// Why a single Socket Mode connection ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionExit {
    Stopped,
    Disconnect(String),
    WatchdogTimeout,
    Closed(String),
}

/// Event delivered to the caller of [`run_socket_session`].
#[derive(Debug, Clone, PartialEq)]
pub enum SocketEvent {
    Frame(SocketFrame),
    Idle,
}

/// Control returned by the caller's event callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleAction {
    Continue,
    Close,
}

fn configure_read_timeout(stream: &MaybeTlsStream<TcpStream>, timeout: Duration) {
    match stream {
        MaybeTlsStream::Plain(tcp) => {
            let _ = tcp.set_read_timeout(Some(timeout));
            let _ = tcp.set_write_timeout(Some(Duration::from_secs(15)));
        }
        MaybeTlsStream::NativeTls(tls) => {
            let _ = tls.get_ref().set_read_timeout(Some(timeout));
            let _ = tls
                .get_ref()
                .set_write_timeout(Some(Duration::from_secs(15)));
        }
        _ => {}
    }
}

fn is_timeout_error(err: &WsError) -> bool {
    match err {
        WsError::Io(io_err) => matches!(
            io_err.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
        ),
        _ => false,
    }
}

/// Strip query strings (`?...`) from any `ws://` or `wss://` URL inside `text`
/// so Socket Mode tickets (`?ticket=...`) can never leak into logs or status files.
pub fn strip_ws_query_strings(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = find_ws_scheme(rest) {
        out.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        let url_end = tail
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '"' | '\'' | ')' | ']' | '}' | '>' | ',')
            })
            .unwrap_or(tail.len());
        let url_slice = &tail[..url_end];
        if let Some(q) = url_slice.find('?') {
            out.push_str(&url_slice[..q]);
        } else {
            out.push_str(url_slice);
        }
        rest = &tail[url_end..];
    }
    out.push_str(rest);
    out
}

fn find_ws_scheme(s: &str) -> Option<usize> {
    match (s.find("wss://"), s.find("ws://")) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// Pin release Socket Mode connections strictly to `wss://*.slack.com[:443]`.
#[cfg_attr(debug_assertions, allow(dead_code))]
pub(crate) fn validate_slack_wss_url(url: &str) -> Result<(), String> {
    if url
        .bytes()
        .any(|b| b < 0x20 || b == 0x7f || b.is_ascii_whitespace())
        || url.contains('\\')
    {
        return Err("refusing Socket Mode URL with control characters or backslashes".into());
    }
    let Some(rest) = url.strip_prefix("wss://") else {
        return Err("refusing non-wss Socket Mode URL".into());
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err("refusing Socket Mode URL with missing host or userinfo".into());
    }
    let (raw_host, port_part) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    if let Some(port) = port_part {
        if port != "443" {
            return Err("refusing Socket Mode URL with non-443 port".into());
        }
    }
    let host = raw_host.to_ascii_lowercase();
    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        || !(host == "slack.com" || host.ends_with(".slack.com"))
    {
        return Err("refusing Socket Mode URL outside *.slack.com".into());
    }
    Ok(())
}

fn parse_ws_target(url: &str) -> Result<(bool, String, u16), String> {
    if url
        .bytes()
        .any(|b| b < 0x20 || b == 0x7f || b.is_ascii_whitespace())
        || url.contains('\\')
    {
        return Err("invalid WebSocket URL: control characters or backslash".into());
    }
    let (is_tls, default_port, rest) = if let Some(rest) = url.strip_prefix("wss://") {
        (true, 443u16, rest)
    } else if let Some(rest) = url.strip_prefix("ws://") {
        (false, 80u16, rest)
    } else {
        return Err("invalid WebSocket URL scheme".into());
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err("invalid WebSocket URL authority".into());
    }
    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let Some((ipv6, tail)) = after_open.split_once(']') else {
            return Err("invalid IPv6 WebSocket URL authority".into());
        };
        let port = if tail.is_empty() {
            default_port
        } else if let Some(raw_port) = tail.strip_prefix(':') {
            raw_port
                .parse::<u16>()
                .ok()
                .filter(|&p| p > 0)
                .ok_or_else(|| "invalid WebSocket URL port".to_string())?
        } else {
            return Err("invalid IPv6 WebSocket URL port".into());
        };
        (ipv6.to_string(), port)
    } else if let Some((h, raw_port)) = authority.split_once(':') {
        let port = raw_port
            .parse::<u16>()
            .ok()
            .filter(|&p| p > 0)
            .ok_or_else(|| "invalid WebSocket URL port".to_string())?;
        (h.to_string(), port)
    } else {
        (authority.to_string(), default_port)
    };
    if host.is_empty() {
        return Err("invalid WebSocket URL host".into());
    }
    Ok((is_tls, host, port))
}

fn connect_socket_with_timeouts(
    url: &str,
    connect_timeout: Duration,
    handshake_timeout: Duration,
) -> Result<WebSocket<MaybeTlsStream<TcpStream>>, String> {
    let (is_tls, host, port) = parse_ws_target(url)?;
    let addrs: Vec<_> = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| strip_ws_query_strings(&format!("websocket DNS resolve failed: {e}")))?
        .collect();
    if addrs.is_empty() {
        return Err("websocket DNS resolve returned no addresses".into());
    }

    let connect_deadline = Instant::now() + connect_timeout;
    let mut last_err: Option<io::Error> = None;
    let mut tcp_opt: Option<TcpStream> = None;
    for addr in addrs {
        let remaining = connect_deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            last_err = Some(io::Error::new(
                io::ErrorKind::TimedOut,
                "TCP connect timed out",
            ));
            break;
        }
        match TcpStream::connect_timeout(&addr, remaining) {
            Ok(stream) => {
                tcp_opt = Some(stream);
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    let tcp = tcp_opt.ok_or_else(|| {
        let detail = last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "no reachable address".into());
        strip_ws_query_strings(&format!("websocket connect failed: {detail}"))
    })?;

    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(handshake_timeout));
    let _ = tcp.set_write_timeout(Some(handshake_timeout));

    let ws_config = WebSocketConfig {
        max_message_size: Some(MAX_WS_MESSAGE_BYTES),
        max_frame_size: Some(MAX_WS_FRAME_BYTES),
        ..WebSocketConfig::default()
    };

    let stream = if is_tls {
        let tls = native_tls::TlsConnector::new()
            .map_err(|e| format!("TLS connector init failed: {e}"))?;
        // Perform the native-tls handshake explicitly instead of letting
        // tungstenite::client_tls_with_config panic on HandshakeError::WouldBlock
        // when SO_RCVTIMEO/SO_SNDTIMEO triggers during a slow macOS handshake.
        let tls_stream = match tls.connect(&host, tcp) {
            Ok(s) => s,
            Err(native_tls::HandshakeError::WouldBlock(_)) => {
                return Err("websocket TLS handshake timed out".into());
            }
            Err(native_tls::HandshakeError::Failure(e)) => {
                return Err(strip_ws_query_strings(&format!(
                    "websocket TLS handshake failed: {e}"
                )));
            }
        };
        MaybeTlsStream::NativeTls(tls_stream)
    } else {
        MaybeTlsStream::Plain(tcp)
    };

    let (socket, _resp) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        tungstenite::client::client_with_config(url, stream, Some(ws_config))
            .map_err(|e| strip_ws_query_strings(&format!("websocket handshake failed: {e}")))
    }))
    .map_err(|_| "websocket handshake panicked unexpectedly".to_string())??;
    Ok(socket)
}

struct ReaderThreadGuard {
    reader_stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<SessionExit>>,
}

impl ReaderThreadGuard {
    fn stop_and_join(&mut self) -> SessionExit {
        self.reader_stop.store(true, Ordering::SeqCst);
        self.join_only()
    }

    fn join_only(&mut self) -> SessionExit {
        match self.handle.take() {
            Some(h) => match h.join() {
                Ok(exit) => exit,
                Err(_) => SessionExit::Closed("websocket reader thread panicked".into()),
            },
            None => SessionExit::Stopped,
        }
    }
}

impl Drop for ReaderThreadGuard {
    fn drop(&mut self) {
        self.reader_stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Connect to a Socket Mode URL (`wss://...` or `ws://127.0.0.1:...` in tests),
/// spawn a dedicated lightweight WS reader/ACK thread that immediately ACKs every
/// envelope frame and handles Ping/Pong without ever waiting on business logic,
/// and forward parsed frames over a bounded `sync_channel` to the caller's worker loop.
pub fn run_socket_session<F>(
    url: &str,
    stop: &Arc<AtomicBool>,
    watchdog_timeout: Duration,
    mut on_event: F,
) -> Result<SessionExit, String>
where
    F: FnMut(SocketEvent) -> IdleAction,
{
    #[cfg(not(debug_assertions))]
    validate_slack_wss_url(url)?;
    let mut socket = connect_socket_with_timeouts(url, CONNECT_TIMEOUT, HANDSHAKE_TIMEOUT)?;
    configure_read_timeout(socket.get_ref(), POLL_SLICE);

    let (tx, rx) = mpsc::sync_channel::<SocketFrame>(FRAME_QUEUE_CAPACITY);
    let reader_stop = Arc::new(AtomicBool::new(false));
    let reader_stop_bg = Arc::clone(&reader_stop);
    let stop_bg = Arc::clone(stop);

    let handle = std::thread::Builder::new()
        .name("cc-moss-slack-ws".into())
        .spawn(move || {
            let mut last_activity = Instant::now();
            let mut last_activity_wall = SystemTime::now();
            let mut last_loop_mono = Instant::now();
            let mut last_loop_wall = SystemTime::now();
            let mut pending_wake_ping: Option<Instant> = None;
            loop {
                if stop_bg.load(Ordering::Relaxed) || reader_stop_bg.load(Ordering::Relaxed) {
                    let _ = socket.close(None);
                    return SessionExit::Stopped;
                }
                match socket.read() {
                    Ok(Message::Text(text)) => {
                        let now_mono = Instant::now();
                        let now_wall = SystemTime::now();
                        last_activity = now_mono;
                        last_activity_wall = now_wall;
                        last_loop_mono = now_mono;
                        last_loop_wall = now_wall;
                        pending_wake_ping = None;
                        match parse_frame(&text) {
                            Ok(frame) => {
                                // ACK IMMEDIATELY before forwarding to the worker queue
                                // so Slack's 3-second ACK SLA is never blocked by worker I/O.
                                if let Some(env_id) = frame.envelope_id() {
                                    let ack = build_ack(env_id);
                                    if let Err(e) = socket.send(Message::Text(ack)) {
                                        return SessionExit::Closed(format!(
                                            "send ack failed: {e}"
                                        ));
                                    }
                                }
                                if let SocketFrame::Disconnect { reason } = frame {
                                    let _ = socket.close(None);
                                    return SessionExit::Disconnect(reason);
                                }
                                let mut pending = Some(frame);
                                while let Some(f) = pending.take() {
                                    if stop_bg.load(Ordering::Relaxed)
                                        || reader_stop_bg.load(Ordering::Relaxed)
                                    {
                                        let _ = socket.close(None);
                                        return SessionExit::Stopped;
                                    }
                                    match tx.try_send(f) {
                                        Ok(()) => break,
                                        Err(TrySendError::Disconnected(_)) => {
                                            let _ = socket.close(None);
                                            return SessionExit::Stopped;
                                        }
                                        Err(TrySendError::Full(returned)) => {
                                            pending = Some(returned);
                                            std::thread::sleep(Duration::from_millis(10));
                                        }
                                    }
                                }
                            }
                            Err(_) => {
                                // Ignore malformed frames without crashing the daemon.
                            }
                        }
                    }
                    Ok(Message::Ping(data)) => {
                        let now_mono = Instant::now();
                        let now_wall = SystemTime::now();
                        last_activity = now_mono;
                        last_activity_wall = now_wall;
                        last_loop_mono = now_mono;
                        last_loop_wall = now_wall;
                        pending_wake_ping = None;
                        if let Err(e) = socket.send(Message::Pong(data)) {
                            return SessionExit::Closed(format!("send pong failed: {e}"));
                        }
                    }
                    Ok(Message::Pong(_)) | Ok(Message::Binary(_)) | Ok(Message::Frame(_)) => {
                        let now_mono = Instant::now();
                        let now_wall = SystemTime::now();
                        last_activity = now_mono;
                        last_activity_wall = now_wall;
                        last_loop_mono = now_mono;
                        last_loop_wall = now_wall;
                        pending_wake_ping = None;
                    }
                    Ok(Message::Close(frame)) => {
                        let reason = frame
                            .map(|f| f.reason.into_owned())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "remote close".into());
                        return SessionExit::Closed(reason);
                    }
                    Err(ref e) if is_timeout_error(e) => {
                        if stop_bg.load(Ordering::Relaxed) || reader_stop_bg.load(Ordering::Relaxed)
                        {
                            let _ = socket.close(None);
                            return SessionExit::Stopped;
                        }
                        let now_mono = Instant::now();
                        let now_wall = SystemTime::now();
                        let mono_step = now_mono.saturating_duration_since(last_loop_mono);
                        let wall_step = now_wall.duration_since(last_loop_wall).unwrap_or_default();
                        last_loop_mono = now_mono;
                        last_loop_wall = now_wall;

                        if detect_sleep_wake_jump(mono_step, wall_step)
                            && pending_wake_ping.is_none()
                        {
                            if let Err(e) = socket.send(Message::Ping(b"wake".to_vec())) {
                                return SessionExit::Closed(format!("wake ping failed: {e}"));
                            }
                            pending_wake_ping = Some(Instant::now());
                        }
                        if let Some(ping_sent) = pending_wake_ping {
                            if ping_sent.elapsed() >= WAKE_PING_DEADLINE {
                                let _ = socket.close(None);
                                return SessionExit::WatchdogTimeout;
                            }
                        }
                        let mono_idle = now_mono.saturating_duration_since(last_activity);
                        let wall_idle = now_wall
                            .duration_since(last_activity_wall)
                            .unwrap_or_default();
                        if watchdog_expired(mono_idle, wall_idle, watchdog_timeout) {
                            let _ = socket.close(None);
                            return SessionExit::WatchdogTimeout;
                        }
                    }
                    Err(e) => {
                        return SessionExit::Closed(format!("websocket read error: {e}"));
                    }
                }
            }
        })
        .map_err(|e| format!("failed to spawn websocket reader thread: {e}"))?;

    let mut guard = ReaderThreadGuard {
        reader_stop,
        handle: Some(handle),
    };
    let mut last_idle = Instant::now();

    loop {
        if stop.load(Ordering::Relaxed) {
            drop(rx);
            let _ = guard.stop_and_join();
            return Ok(SessionExit::Stopped);
        }
        match rx.recv_timeout(POLL_SLICE) {
            Ok(frame) => {
                if on_event(SocketEvent::Frame(frame)) == IdleAction::Close {
                    drop(rx);
                    let _ = guard.stop_and_join();
                    return Ok(SessionExit::Stopped);
                }
                if last_idle.elapsed() >= POLL_SLICE {
                    last_idle = Instant::now();
                    if on_event(SocketEvent::Idle) == IdleAction::Close {
                        drop(rx);
                        let _ = guard.stop_and_join();
                        return Ok(SessionExit::Stopped);
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if stop.load(Ordering::Relaxed) {
                    drop(rx);
                    let _ = guard.stop_and_join();
                    return Ok(SessionExit::Stopped);
                }
                last_idle = Instant::now();
                if on_event(SocketEvent::Idle) == IdleAction::Close {
                    drop(rx);
                    let _ = guard.stop_and_join();
                    return Ok(SessionExit::Stopped);
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                drop(rx);
                return Ok(guard.join_only());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn parses_all_socket_frames_and_builds_ack() {
        assert_eq!(
            parse_frame(r#"{"type":"hello","num_connections":1}"#).unwrap(),
            SocketFrame::Hello {
                num_connections: Some(1)
            }
        );

        let disc = parse_frame(r#"{"type":"disconnect","reason":"link_disabled"}"#).unwrap();
        assert!(disc.is_link_disabled());

        let ev = parse_frame(
            r#"{"type":"events_api","envelope_id":"env-123","accepts_response_payload":false,"payload":{"event":{"type":"app_mention"}}}"#,
        )
        .unwrap();
        assert_eq!(ev.envelope_id(), Some("env-123"));
        assert_eq!(build_ack("env-123"), r#"{"envelope_id":"env-123"}"#);

        assert_eq!(
            strip_ws_query_strings(
                "websocket connect failed: wss://wss-primary.slack.com/link/?ticket=secret123&app_id=A1 (refused)"
            ),
            "websocket connect failed: wss://wss-primary.slack.com/link/ (refused)"
        );

        let inter = parse_frame(
            r#"{"type":"interactive","envelope_id":"env-456","payload":{"type":"block_actions"}}"#,
        )
        .unwrap();
        assert_eq!(inter.envelope_id(), Some("env-456"));
    }

    #[test]
    fn backoff_scales_from_2s_to_60s() {
        assert_eq!(next_backoff(Duration::ZERO), Duration::from_secs(2));
        assert_eq!(next_backoff(Duration::from_secs(2)), Duration::from_secs(4));
        assert_eq!(next_backoff(Duration::from_secs(4)), Duration::from_secs(8));
        assert_eq!(
            next_backoff(Duration::from_secs(32)),
            Duration::from_secs(60)
        );
        assert_eq!(
            next_backoff(Duration::from_secs(60)),
            Duration::from_secs(60)
        );
    }

    #[test]
    fn loopback_socket_mode_acks_envelope_and_handles_disconnect() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            ws.send(Message::Text(
                r#"{"type":"hello","num_connections":1}"#.into(),
            ))
            .unwrap();
            ws.send(Message::Text(
                r#"{"type":"events_api","envelope_id":"env-99","payload":{"event":{"type":"message","text":"hi"}}}"#.into(),
            ))
            .unwrap();
            let ack = ws.read().unwrap();
            let ack_text = match ack {
                Message::Text(t) => t,
                other => panic!("expected text ack, got {other:?}"),
            };
            ws.send(Message::Text(
                r#"{"type":"disconnect","reason":"refresh_requested"}"#.into(),
            ))
            .unwrap();
            ack_text
        });

        let stop = Arc::new(AtomicBool::new(false));
        let mut received = Vec::new();
        let exit = run_socket_session(
            &format!("ws://{addr}"),
            &stop,
            Duration::from_secs(5),
            |ev| {
                if let SocketEvent::Frame(frame) = ev {
                    received.push(frame);
                }
                IdleAction::Continue
            },
        )
        .unwrap();

        let ack_text = server.join().unwrap();
        assert_eq!(ack_text, r#"{"envelope_id":"env-99"}"#);
        assert_eq!(exit, SessionExit::Disconnect("refresh_requested".into()));
        assert_eq!(received.len(), 2);
        assert!(matches!(received[0], SocketFrame::Hello { .. }));
        assert!(matches!(received[1], SocketFrame::EventsApi { .. }));
    }

    #[test]
    fn loopback_socket_mode_watchdog_triggers_on_silent_peer() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            // Stay silent so client hits watchdog timeout.
            let _ = ws.read();
        });

        let stop = Arc::new(AtomicBool::new(false));
        let exit = run_socket_session(
            &format!("ws://{addr}"),
            &stop,
            Duration::from_millis(400),
            |_| IdleAction::Continue,
        )
        .unwrap();
        assert_eq!(exit, SessionExit::WatchdogTimeout);
        let _ = server.join();
    }

    #[test]
    fn release_wss_url_validator_pins_to_slack_domain() {
        assert!(validate_slack_wss_url("wss://wss-primary.slack.com/link/?ticket=abc").is_ok());
        assert!(validate_slack_wss_url("wss://wss-primary.slack.com:443/link/?ticket=abc").is_ok());
        assert!(validate_slack_wss_url("wss://slack.com/link/").is_ok());
        assert!(validate_slack_wss_url("ws://wss-primary.slack.com/link/").is_err());
        assert!(validate_slack_wss_url("wss://evil.example.com/link/").is_err());
        assert!(validate_slack_wss_url("wss://evil.com@wss-primary.slack.com/link/").is_err());
        // Reject non-443 ports, backslashes, and control characters.
        assert!(validate_slack_wss_url("wss://wss-primary.slack.com:8443/link/").is_err());
        assert!(validate_slack_wss_url("wss://wss-primary.slack.com:80/link/").is_err());
        assert!(validate_slack_wss_url("wss://wss-primary.slack.com:/link/").is_err());
        assert!(validate_slack_wss_url("wss://wss-primary.slack.com\\@evil.com/link/").is_err());
        assert!(
            validate_slack_wss_url("wss://wss-primary.slack.com/link/\r\nX-Inject: 1").is_err()
        );
        assert!(validate_slack_wss_url("wss://wss-primary.slack.com/link/\0").is_err());
    }

    #[test]
    fn connect_socket_times_out_when_peer_stalls_during_handshake() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();

        let server = std::thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            // Hold TCP socket open without sending HTTP 101 handshake reply.
            let _ = done_rx.recv_timeout(Duration::from_secs(5));
        });

        let start = Instant::now();
        let res = connect_socket_with_timeouts(
            &format!("ws://{addr}/link/?ticket=secret-value"),
            Duration::from_millis(500),
            Duration::from_millis(200),
        );
        let elapsed = start.elapsed();
        let _ = done_tx.send(());
        let _ = server.join();

        let err = res.expect_err("stalled handshake must time out");
        assert!(
            !err.contains("secret-value"),
            "error must scrub ticket query string: {err}"
        );
        assert!(
            elapsed < Duration::from_secs(2),
            "handshake timeout took too long: {elapsed:?}"
        );
    }

    #[test]
    fn decoupled_reader_acks_envelope_while_worker_is_blocked() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let worker_blocked = Arc::new(AtomicBool::new(false));
        let worker_blocked_srv = Arc::clone(&worker_blocked);

        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            ws.send(Message::Text(
                r#"{"type":"hello","num_connections":1}"#.into(),
            ))
            .unwrap();
            // Wait until the worker callback is actively blocked inside `Hello` handling.
            let wait_start = Instant::now();
            while !worker_blocked_srv.load(Ordering::SeqCst)
                && wait_start.elapsed() < Duration::from_secs(3)
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(
                worker_blocked_srv.load(Ordering::SeqCst),
                "worker should be blocked"
            );

            // Send an envelope while worker is blocked for 600ms; ACK must arrive well before worker unblocks!
            let sent_at = Instant::now();
            ws.send(Message::Text(
                r#"{"type":"interactive","envelope_id":"env-fast-ack","payload":{"type":"block_actions"}}"#.into(),
            ))
            .unwrap();
            let ack = ws.read().unwrap();
            let ack_elapsed = sent_at.elapsed();
            let ack_text = match ack {
                Message::Text(t) => t,
                other => panic!("expected text ack, got {other:?}"),
            };
            ws.send(Message::Text(
                r#"{"type":"disconnect","reason":"refresh_requested"}"#.into(),
            ))
            .unwrap();
            (ack_text, ack_elapsed)
        });

        let stop = Arc::new(AtomicBool::new(false));
        let mut received = Vec::new();
        let exit = run_socket_session(
            &format!("ws://{addr}"),
            &stop,
            Duration::from_secs(5),
            |ev| {
                if let SocketEvent::Frame(frame) = ev {
                    if matches!(frame, SocketFrame::Hello { .. }) {
                        worker_blocked.store(true, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(600));
                    }
                    received.push(frame);
                }
                IdleAction::Continue
            },
        )
        .unwrap();

        let (ack_text, ack_elapsed) = server.join().unwrap();
        assert_eq!(ack_text, r#"{"envelope_id":"env-fast-ack"}"#);
        assert!(
            ack_elapsed < Duration::from_millis(350),
            "WS reader must ACK immediately while worker is blocked (took {ack_elapsed:?})"
        );
        assert_eq!(exit, SessionExit::Disconnect("refresh_requested".into()));
        assert_eq!(received.len(), 2);
        assert!(matches!(received[1], SocketFrame::Interactive { .. }));
    }

    #[test]
    fn sleep_wake_jump_and_wall_clock_watchdog_detection() {
        // Normal poll ticks (wall matches monotonic, or small jitter <= 15s) -> false.
        assert!(!detect_sleep_wake_jump(
            Duration::from_millis(250),
            Duration::from_millis(260)
        ));
        assert!(!detect_sleep_wake_jump(
            Duration::from_secs(2),
            Duration::from_secs(17)
        ));

        // Sleep/wake jump: monotonic paused (2s) while wall-clock jumped (60s) -> true.
        assert!(detect_sleep_wake_jump(
            Duration::from_secs(2),
            Duration::from_secs(60)
        ));
        assert!(detect_sleep_wake_jump(
            Duration::from_millis(250),
            Duration::from_secs(16)
        ));

        // Clock skew backwards (`duration_since` falls back to ZERO) -> false.
        assert!(!detect_sleep_wake_jump(
            Duration::from_secs(2),
            Duration::ZERO
        ));
        assert!(!detect_sleep_wake_jump(
            Duration::from_secs(10),
            Duration::from_secs(1)
        ));

        // Watchdog triggers when EITHER monotonic or wall-clock meets/exceeds timeout.
        assert!(!watchdog_expired(
            Duration::from_secs(5),
            Duration::from_secs(119),
            WATCHDOG_TIMEOUT
        ));
        assert!(watchdog_expired(
            Duration::from_secs(1),
            Duration::from_secs(120),
            WATCHDOG_TIMEOUT
        ));
        assert!(watchdog_expired(
            Duration::from_secs(120),
            Duration::ZERO,
            WATCHDOG_TIMEOUT
        ));
        assert!(watchdog_expired(
            Duration::from_secs(1),
            Duration::from_secs(8 * 3600),
            WATCHDOG_TIMEOUT
        ));
    }
}
