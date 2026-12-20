//! Pure-sync zero-Tokio P2P WebSocket Mesh supervisor (`MeshSupervisor`).
//!
//! Manages:
//! - For `role = "router"` (Always-On Hub): a strictly validated private/Tailscale TCP
//!   listener (`:17421`, never `0.0.0.0`) accepting mutually authenticated HMAC-SHA256
//!   WebSocket peers and maintaining per-SED parent Outbox buffering during sleep/restore.
//! - For `role = "sed"` (Multi-Homed Controller, e.g. laptop): **zero** inbound TCP ports;
//!   spawns one isolated outbound WebSocket supervisor per configured `[zones.<name>]`
//!   (with automatic intra-zone hub failover and zero cross-zone metadata leakage).
//! - Local Unix Domain Socket (`<state_dir>/mesh/mesh.sock`, `0o600` + peer UID check)
//!   so `cc-moss send <peer>:<slot>` and `cc-moss peer ping|flush|status` reuse live WS
//!   connections in <15ms and fall back cleanly to SSH when WS is unavailable.
//! - Sleep/wake integration: reads `network-hint.json` `power_state` (`"sleeping"` from
//!   macOS `willSleepNotification`) to broadcast `WILL_SLEEP` before suspend, and runs
//!   dual-clock wake jump detection (`wall_delta - mono_delta > 15s`) -> 5s `PING(wake)`
//!   to immediately clear half-open zombie TCP sockets after lid-open.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use moss_core::config::{Config, MeshRole, PeerConfig};
use moss_core::fs_atomic::ensure_private_dir;
use moss_core::mesh::{
    outbox_ack, outbox_enqueue, outbox_export_for_device, outbox_list, validate_slug, MeshEnvelope,
};
use moss_core::mesh_p2p::{
    check_zone_isolation, compute_handshake_mac, compute_origin_mac, default_psk_store,
    filter_route_advert_for_zone, generate_random_hex, load_peer_psk, mesh_uds_socket_path,
    resolve_outbound_zone_targets, resolve_router_backbone_targets,
    should_prefer_outbound_router_link, validate_forward_hop, validate_handshake_timestamp,
    validate_mesh_bind_addr, validate_ws_url, verify_handshake_mac, verify_inbound_peer_zone,
    verify_origin_mac, write_runtime_status, LocalMeshRequest, LocalMeshResponse,
    MeshRuntimeStatus, MeshWireFrame, NodeReadiness, PeerLinkState, PeerRuntimeStatus,
    PeerTelemetry, RemoteSessionSummary, RouteAdvertEntry, WireAckStatus, HANDSHAKE_NONCE_BYTES,
    MAX_MESH_HOPS, MAX_WIRE_FRAME_BYTES, MESH_WIRE_SCHEMA, ROUTE_ADVERT_INTERVAL_SECS,
    ROUTE_ENTRY_TTL_SECS, RUNTIME_STATUS_SCHEMA,
};
use moss_core::network::read_fresh_hint;
use moss_core::proc;
use moss_core::registry::Registry;
use moss_core::slot::{now_ms, Status};
use tungstenite::client::client_with_config;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{accept_with_config, Message, WebSocket};

use super::peer::{ingest_into_state_dir, DeliveryTransport, IngestOutcome, RemoteDeliveryOutcome};

const WS_IO_POLL_MS: u64 = 20;
const WS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const WS_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const WS_RPC_ACK_TIMEOUT: Duration = Duration::from_secs(5);
const WS_SESSIONS_RELAY_TIMEOUT: Duration = Duration::from_secs(4);
const WS_SESSIONS_LOCAL_TIMEOUT: Duration = Duration::from_millis(4800);
const UDS_CLIENT_TIMEOUT: Duration = Duration::from_secs(6);
const MAX_REMOTE_SESSIONS: usize = 40;
const MAX_SESSION_LABEL_CHARS: usize = 128;
const MAX_CWD_LABEL_CHARS: usize = 64;
const SLEEP_JUMP_THRESHOLD_MS: i64 = 15_000;
/// Fast failover delay when switching from a dropped primary hub to a standby hub in the same zone (<2s SLA).
const INTRA_ZONE_FAILOVER_FAST_DELAY: Duration = Duration::from_millis(250);
/// Backoff after cycling through all hubs in a zone when every hub is unreachable.
const INTRA_ZONE_FAILOVER_DELAY: Duration = Duration::from_secs(2);
/// Startup stagger for the lexicographically larger router `device_id` to prevent simultaneous dual-dial churn.
const ROUTER_COALESCE_STAGGER: Duration = Duration::from_millis(200);
const MAX_MISSED_KEEPALIVES: u32 = 3;
const BOOT_RESTORING_MAX_SECS: u64 = 45;
/// Refresh interval for cached local peer telemetry (at most once every 30s).
const LOCAL_TELEMETRY_CACHE_TTL: Duration = Duration::from_secs(30);
const MAX_TELEMETRY_STR_CHARS: usize = 64;

fn sanitize_bounded_str(raw: Option<&str>, max_chars: usize) -> Option<String> {
    let s = raw?;
    let clean: String = s
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect();
    let trimmed = clean.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn sanitize_telemetry_str(raw: Option<String>) -> Option<String> {
    sanitize_bounded_str(raw.as_deref(), MAX_TELEMETRY_STR_CHARS)
}

fn lexical_cwd_label_with_home(raw_cwd: &str, home_opt: Option<&str>) -> Option<String> {
    let scrubbed: String = raw_cwd.trim().chars().filter(|c| !c.is_control()).collect();
    let trimmed = scrubbed.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed == "/" {
        return Some("/".to_string());
    }
    let no_trail = trimmed.trim_end_matches('/');
    if no_trail.is_empty() {
        return Some("/".to_string());
    }
    if let Some(home_raw) = home_opt {
        let home = home_raw.trim().trim_end_matches('/');
        if !home.is_empty() {
            if no_trail == home {
                return Some("~".to_string());
            }
            if let Some(rel) = no_trail
                .strip_prefix(home)
                .and_then(|rest| rest.strip_prefix('/'))
            {
                let segs: Vec<&str> = rel.split('/').filter(|s| !s.is_empty()).collect();
                let label = if segs.is_empty() {
                    "~".to_string()
                } else if segs.len() <= 2 {
                    format!("~/{}", segs.join("/"))
                } else {
                    format!("~/…/{}/{}", segs[segs.len() - 2], segs[segs.len() - 1])
                };
                return Some(label.chars().take(MAX_CWD_LABEL_CHARS).collect());
            }
        }
    }
    let last = no_trail
        .rsplit('/')
        .find(|s| !s.is_empty())
        .unwrap_or(no_trail);
    Some(last.chars().take(MAX_CWD_LABEL_CHARS).collect())
}

fn lexical_cwd_label(raw_cwd: &str) -> Option<String> {
    let home = std::env::var("HOME").ok();
    lexical_cwd_label_with_home(raw_cwd, home.as_deref())
}

fn sanitize_remote_sessions(sessions: Vec<RemoteSessionSummary>) -> Vec<RemoteSessionSummary> {
    sessions
        .into_iter()
        .take(MAX_REMOTE_SESSIONS)
        .filter_map(|s| {
            let slot_id = sanitize_bounded_str(Some(&s.slot_id), MAX_SESSION_LABEL_CHARS)?;
            let name = sanitize_bounded_str(Some(&s.name), MAX_SESSION_LABEL_CHARS)
                .unwrap_or_else(|| slot_id.clone());
            let agent =
                sanitize_bounded_str(Some(&s.agent), 32).unwrap_or_else(|| "claude".to_string());
            let status = match s.status.trim() {
                "running" => "running",
                "interrupted" => "interrupted",
                "closed" => "closed",
                _ => "interrupted",
            }
            .to_string();
            let activity = match s.activity.trim() {
                "waiting" => "waiting",
                "working" => "working",
                "idle" => "idle",
                "interrupted" => "interrupted",
                "closed" => "closed",
                _ => "idle",
            }
            .to_string();
            Some(RemoteSessionSummary {
                slot_id,
                name,
                agent,
                status,
                activity,
                busy: s.busy,
                attention: sanitize_bounded_str(s.attention.as_deref(), 64),
                cwd_label: sanitize_bounded_str(s.cwd_label.as_deref(), MAX_CWD_LABEL_CHARS),
                last_active_ms: s.last_active_ms,
            })
        })
        .collect()
}

/// Collect lightweight local session summaries strictly from `<state_dir>/registry.db`
/// plus `proc::is_alive`.
///
/// Hard invariants:
/// - Zero TCC-sensitive filesystem reads (`~/Documents`, `~/Desktop`, `~/Downloads`):
///   NEVER opens transcripts, `.git`, or worktrees; `cwd_label` is computed purely lexically.
/// - Excludes Moss slots (`is_moss()`) and archived slots (`is_archived()`).
/// - Unless `include_all` is true, keeps active (`Running` / `Interrupted`) slots only.
/// - Caps at 40 sessions sorted `Running` busy -> `Running` idle -> `Interrupted` -> `Closed`,
///   then newest `last_active_at_ms`.
pub(crate) fn collect_local_sessions(
    state_dir: &Path,
    include_all: bool,
) -> Vec<RemoteSessionSummary> {
    let db = state_dir.join("registry.db");
    if !db.exists() {
        return Vec::new();
    }
    let Ok(reg) = Registry::open_read_only(&db) else {
        return Vec::new();
    };
    let Ok(slots) = reg.slots() else {
        return Vec::new();
    };

    let mut rows: Vec<(Status, moss_core::slot::Slot)> = slots
        .into_iter()
        .filter(|s| !s.is_moss() && !s.is_archived())
        .map(|s| (s.effective_status(proc::is_alive), s))
        .filter(|(st, _)| include_all || matches!(*st, Status::Running | Status::Interrupted))
        .collect();

    rows.sort_by_key(|(st, s)| {
        let rank = match *st {
            Status::Running if s.busy => 0u8,
            Status::Running => 1u8,
            Status::Interrupted => 2u8,
            Status::Closed => 3u8,
        };
        (rank, std::cmp::Reverse(s.last_active_at_ms))
    });
    rows.truncate(MAX_REMOTE_SESSIONS);

    rows.into_iter()
        .map(|(st, s)| {
            let busy = st == Status::Running && s.busy;
            let attention = if st == Status::Running {
                sanitize_bounded_str(s.attention.as_deref(), 64)
            } else {
                None
            };
            let activity = match st {
                Status::Running => {
                    if attention.is_some() {
                        "waiting"
                    } else if busy {
                        "working"
                    } else {
                        "idle"
                    }
                }
                Status::Interrupted => "interrupted",
                Status::Closed => "closed",
            }
            .to_string();
            let name = sanitize_bounded_str(s.name.as_deref(), MAX_SESSION_LABEL_CHARS)
                .unwrap_or_else(|| s.slot_id.clone());
            let agent =
                sanitize_bounded_str(Some(s.agent.as_str()), 32).unwrap_or_else(|| "claude".into());
            RemoteSessionSummary {
                slot_id: s.slot_id,
                name,
                agent,
                status: st.as_str().to_string(),
                activity,
                busy,
                attention,
                cwd_label: lexical_cwd_label(&s.cwd),
                last_active_ms: (s.last_active_at_ms > 0).then_some(s.last_active_at_ms),
            }
        })
        .collect()
}

fn sanitize_peer_telemetry(telemetry: PeerTelemetry) -> PeerTelemetry {
    PeerTelemetry {
        app_version: sanitize_telemetry_str(telemetry.app_version),
        moss_name: sanitize_telemetry_str(telemetry.moss_name),
        host_mode: telemetry.host_mode,
        running_sessions: telemetry.running_sessions,
        slack_connected: telemetry.slack_connected,
    }
}

/// Collect lightweight local runtime telemetry strictly from local `state_dir` and `cfg`.
///
/// Invariants:
/// - Zero subprocess spawns (no `tmux`, no shell).
/// - Zero TCC-protected directory reads (never touches `~/Documents`, `~/Desktop`, `~/Downloads`).
/// - Reads ONLY `<state_dir>/registry.db` (read-only), `<state_dir>/slack/status.json`,
///   `<state_dir>/moss/IDENTITY.md`, and the already-loaded `Config`.
fn collect_local_telemetry(state_dir: &Path, cfg: &Config) -> PeerTelemetry {
    let running_sessions = {
        let db = state_dir.join("registry.db");
        if db.exists() {
            Registry::open_read_only(&db)
                .ok()
                .and_then(|reg| reg.slots().ok())
                .map(|slots| {
                    slots
                        .iter()
                        .filter(|s| !s.is_moss() && !s.is_archived() && s.status == Status::Running)
                        .count() as u32
                })
                .unwrap_or(0)
        } else {
            0
        }
    };

    let slack_status = moss_core::slack::read_status(state_dir);
    let slack_connected = slack_status.as_ref().is_some_and(|s| s.connected);
    let moss_name = slack_status
        .as_ref()
        .and_then(|s| s.bot_display_name.as_deref().or(s.bot_name.as_deref()))
        .and_then(crate::cmd::moss::sanitize_persona_name)
        .or_else(|| crate::cmd::moss::parse_identity_name(&state_dir.join("moss")))
        .unwrap_or_else(|| "Moss".to_string());

    PeerTelemetry {
        app_version: Some(env!("CARGO_PKG_VERSION").to_string()),
        moss_name: Some(moss_name),
        host_mode: cfg.is_moss_kube_enabled(),
        running_sessions,
        slack_connected,
    }
}

enum PendingAckTarget {
    Local {
        reply_tx: Option<mpsc::SyncSender<LocalMeshResponse>>,
        from_outbox: bool,
    },
    Relay {
        ack_tx: mpsc::SyncSender<OutboundOp>,
    },
}

enum PendingSessionsTarget {
    Local {
        reply_tx: mpsc::SyncSender<LocalMeshResponse>,
        target_peer: String,
        zone: Option<String>,
        hop_count: u8,
        via_hub: Option<String>,
    },
    Relay {
        resp_tx: mpsc::SyncSender<OutboundOp>,
    },
}

#[allow(clippy::large_enum_variant)]
enum OutboundOp {
    SendEnvelope {
        envelope: MeshEnvelope,
        hop_count: u8,
        via: Vec<String>,
        origin_mac: Option<String>,
        target: PendingAckTarget,
    },
    SendAck(MeshWireFrame),
    ListSessionsReq {
        request_id: String,
        target_device: String,
        include_all: bool,
        hop_count: u8,
        via: Vec<String>,
        target: PendingSessionsTarget,
    },
    SendListSessionsResp(MeshWireFrame),
    SendRouteAdvert,
    Ping {
        reason: String,
        reply_tx: Option<mpsc::SyncSender<LocalMeshResponse>>,
    },
    WillSleep {
        est_ttl_secs: u64,
        reason: String,
    },
    WakeReady {
        node_state: NodeReadiness,
    },
    FlushOutbox {
        reply_tx: Option<mpsc::SyncSender<LocalMeshResponse>>,
    },
    Shutdown {
        reason: String,
    },
}

enum LinkRegisterOutcome {
    Registered(u64),
    CoalescedDuplicate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WsLoopExit {
    Disconnected,
    Coalesced,
}

struct ActiveLink {
    generation: u64,
    zone: Option<String>,
    remote_role: MeshRole,
    is_inbound: bool,
    tx: mpsc::SyncSender<OutboundOp>,
    peer_state: NodeReadiness,
}

#[derive(Debug, Clone)]
struct LearnedRoute {
    device_id: String,
    via_hub: String,
    zone: Option<String>,
    hop_count: u8,
    node_state: NodeReadiness,
    rtt_ms: Option<u64>,
    telemetry: Option<PeerTelemetry>,
    updated_at: Instant,
}

struct MeshRuntime {
    state_dir: PathBuf,
    cfg_path: PathBuf,
    stop: Arc<AtomicBool>,
    next_gen: AtomicU64,
    local_node_state: Mutex<NodeReadiness>,
    uds_active: AtomicBool,
    active_links: Mutex<HashMap<String, ActiveLink>>,
    known_peer_state: Mutex<HashMap<String, NodeReadiness>>,
    peer_statuses: Mutex<BTreeMap<String, PeerRuntimeStatus>>,
    learned_routes: Mutex<HashMap<String, LearnedRoute>>,
    active_listen_addr: Mutex<Option<String>>,
    wake_generation: AtomicU64,
    local_telemetry_cache: Mutex<Option<(Instant, PeerTelemetry)>>,
}

impl MeshRuntime {
    fn load_cfg(&self) -> Config {
        Config::load_from(&self.cfg_path).unwrap_or_default()
    }

    fn cached_local_telemetry(&self, cfg: &Config) -> PeerTelemetry {
        let mut cache = self.local_telemetry_cache.lock().unwrap();
        if let Some((collected_at, ref telemetry)) = *cache {
            if collected_at.elapsed() < LOCAL_TELEMETRY_CACHE_TTL {
                return telemetry.clone();
            }
        }
        let fresh = collect_local_telemetry(&self.state_dir, cfg);
        *cache = Some((Instant::now(), fresh.clone()));
        fresh
    }

    fn current_local_state(&self) -> NodeReadiness {
        *self.local_node_state.lock().unwrap()
    }

    fn set_local_state(&self, state: NodeReadiness) {
        *self.local_node_state.lock().unwrap() = state;
    }

    fn has_active_link(&self, peer: &str) -> bool {
        self.active_links.lock().unwrap().contains_key(peer)
    }

    #[allow(clippy::too_many_arguments)]
    fn register_link(
        &self,
        peer: &str,
        zone: Option<String>,
        remote_role: MeshRole,
        is_inbound: bool,
        peer_state: NodeReadiness,
        peer_telemetry: Option<PeerTelemetry>,
        tx: mpsc::SyncSender<OutboundOp>,
    ) -> LinkRegisterOutcome {
        let cfg = self.load_cfg();
        let local_device = cfg.mesh.effective_device_id();
        let is_router = cfg.mesh.role == MeshRole::Router;
        let gen = self.next_gen.fetch_add(1, Ordering::SeqCst) + 1;

        {
            let mut links = self.active_links.lock().unwrap();
            if let Some(existing) = links.get(peer) {
                if is_router
                    && remote_role == MeshRole::Router
                    && existing.remote_role == MeshRole::Router
                    && existing.is_inbound != is_inbound
                {
                    // Deterministic Router<->Router coalescing: smaller device_id owns the canonical outbound link.
                    let prefer_outbound = should_prefer_outbound_router_link(&local_device, peer);
                    let new_is_canonical = is_inbound != prefer_outbound;
                    if !new_is_canonical {
                        return LinkRegisterOutcome::CoalescedDuplicate;
                    }
                    let _ = existing.tx.try_send(OutboundOp::Shutdown {
                        reason: "coalesced_by_canonical_link".to_string(),
                    });
                } else {
                    let _ = existing.tx.try_send(OutboundOp::Shutdown {
                        reason: "replaced_by_new_connection".to_string(),
                    });
                }
            }
            links.insert(
                peer.to_string(),
                ActiveLink {
                    generation: gen,
                    zone: zone.clone(),
                    remote_role,
                    is_inbound,
                    tx,
                    peer_state,
                },
            );
        }

        self.known_peer_state
            .lock()
            .unwrap()
            .insert(peer.to_string(), peer_state);
        self.update_peer_status_with_telemetry(
            peer,
            zone,
            if peer_state == NodeReadiness::Sleeping {
                PeerLinkState::WsSleeping
            } else {
                PeerLinkState::WsConnected
            },
            peer_state,
            None,
            None,
            peer_telemetry,
        );
        if is_router {
            self.broadcast_route_adverts();
        }
        LinkRegisterOutcome::Registered(gen)
    }

    fn unregister_link(
        &self,
        peer: &str,
        gen: u64,
        next_state: PeerLinkState,
        err: Option<String>,
    ) {
        let mut links = self.active_links.lock().unwrap();
        let removed_zone = if links.get(peer).is_some_and(|l| l.generation == gen) {
            links.remove(peer).and_then(|l| l.zone)
        } else {
            return;
        };
        drop(links);

        // Immediately withdraw any gossip routes whose next hop was this dropped link.
        {
            let mut routes = self.learned_routes.lock().unwrap();
            routes.retain(|_, r| r.via_hub != peer);
        }

        let peer_state = self
            .known_peer_state
            .lock()
            .unwrap()
            .get(peer)
            .copied()
            .unwrap_or(NodeReadiness::Ready);
        let final_link_state = if peer_state == NodeReadiness::Sleeping {
            PeerLinkState::WsSleeping
        } else {
            next_state
        };
        self.update_peer_status(peer, removed_zone, final_link_state, peer_state, None, err);

        if self.load_cfg().mesh.role == MeshRole::Router {
            self.broadcast_route_adverts();
        }
    }

    fn mark_peer_standby(&self, peer: &str, zone: Option<String>) {
        if self.has_active_link(peer) {
            return;
        }
        let peer_state = self
            .known_peer_state
            .lock()
            .unwrap()
            .get(peer)
            .copied()
            .unwrap_or(NodeReadiness::Ready);
        self.update_peer_status(peer, zone, PeerLinkState::Standby, peer_state, None, None);
    }

    fn update_peer_node_state(&self, peer: &str, peer_state: NodeReadiness) {
        self.known_peer_state
            .lock()
            .unwrap()
            .insert(peer.to_string(), peer_state);
        let zone = {
            let mut links = self.active_links.lock().unwrap();
            if let Some(link) = links.get_mut(peer) {
                link.peer_state = peer_state;
                link.zone.clone()
            } else {
                None
            }
        };
        let link_state = if peer_state == NodeReadiness::Sleeping {
            PeerLinkState::WsSleeping
        } else {
            PeerLinkState::WsConnected
        };
        self.update_peer_status(peer, zone, link_state, peer_state, None, None);
        if self.load_cfg().mesh.role == MeshRole::Router {
            self.broadcast_route_adverts();
        }
    }

    fn update_peer_rtt(&self, peer: &str, rtt_ms: u64) {
        self.update_peer_rtt_and_telemetry(peer, rtt_ms, None);
    }

    fn update_peer_rtt_and_telemetry(
        &self,
        peer: &str,
        rtt_ms: u64,
        telemetry: Option<PeerTelemetry>,
    ) {
        let mut telemetry_changed = false;
        let mut statuses = self.peer_statuses.lock().unwrap();
        if let Some(st) = statuses.get_mut(peer) {
            st.push_rtt_sample(rtt_ms);
            st.last_seen_ms = Some(now_ms());
            st.last_error = None;
            if let Some(t) = telemetry {
                let clean = sanitize_peer_telemetry(t);
                if st.telemetry.as_ref() != Some(&clean) {
                    st.telemetry = Some(clean);
                    telemetry_changed = true;
                }
            }
        }
        drop(statuses);
        self.persist_status();
        if telemetry_changed && self.load_cfg().mesh.role == MeshRole::Router {
            self.broadcast_route_adverts();
        }
    }

    fn update_peer_telemetry(&self, peer: &str, telemetry: PeerTelemetry) {
        let clean = sanitize_peer_telemetry(telemetry);
        let changed = {
            let mut statuses = self.peer_statuses.lock().unwrap();
            if let Some(st) = statuses.get_mut(peer) {
                st.last_seen_ms = Some(now_ms());
                if st.telemetry.as_ref() != Some(&clean) {
                    st.telemetry = Some(clean);
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        if changed {
            self.persist_status();
            if self.load_cfg().mesh.role == MeshRole::Router {
                self.broadcast_route_adverts();
            }
        }
    }

    fn update_peer_status(
        &self,
        peer: &str,
        zone: Option<String>,
        state: PeerLinkState,
        peer_node_state: NodeReadiness,
        rtt_ms: Option<u64>,
        last_error: Option<String>,
    ) {
        self.update_peer_status_with_telemetry(
            peer,
            zone,
            state,
            peer_node_state,
            rtt_ms,
            last_error,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn update_peer_status_with_telemetry(
        &self,
        peer: &str,
        zone: Option<String>,
        state: PeerLinkState,
        peer_node_state: NodeReadiness,
        rtt_ms: Option<u64>,
        last_error: Option<String>,
        telemetry: Option<PeerTelemetry>,
    ) {
        let now = now_ms();
        let depth = outbox_list(&self.state_dir, peer, now)
            .map(|v| v.len())
            .unwrap_or(0);
        let mut statuses = self.peer_statuses.lock().unwrap();
        let entry = statuses
            .entry(peer.to_string())
            .or_insert_with(|| PeerRuntimeStatus {
                peer: peer.to_string(),
                zone: zone.clone(),
                state,
                peer_node_state,
                rtt_ms: None,
                rtt_history_ms: Vec::new(),
                via_hub: None,
                hop_count: 0,
                last_seen_ms: None,
                last_error: None,
                outbox_depth: depth,
                telemetry: None,
            });
        if zone.is_some() {
            entry.zone = zone;
        }
        entry.state = state;
        entry.peer_node_state = peer_node_state;
        if let Some(sample) = rtt_ms {
            entry.push_rtt_sample(sample);
        }
        if let Some(t) = telemetry {
            entry.telemetry = Some(sanitize_peer_telemetry(t));
        }
        if matches!(
            state,
            PeerLinkState::WsConnected | PeerLinkState::WsSleeping
        ) {
            entry.last_seen_ms = Some(now);
            entry.via_hub = None;
            entry.hop_count = 1;
        } else if entry.via_hub.is_none() {
            entry.hop_count = 0;
        }
        entry.last_error = last_error;
        entry.outbox_depth = depth;
        drop(statuses);
        self.persist_status();
    }

    fn broadcast_route_adverts(&self) {
        let senders: Vec<mpsc::SyncSender<OutboundOp>> = self
            .active_links
            .lock()
            .unwrap()
            .values()
            .map(|l| l.tx.clone())
            .collect();
        for tx in senders {
            let _ = tx.try_send(OutboundOp::SendRouteAdvert);
        }
    }

    fn build_route_advert_for_peer(
        &self,
        recipient_peer: &str,
        recipient_zone: Option<&str>,
    ) -> MeshWireFrame {
        let cfg = self.load_cfg();
        let ttl = Duration::from_secs(ROUTE_ENTRY_TTL_SECS);

        let statuses = self.peer_statuses.lock().unwrap();
        let links = self.active_links.lock().unwrap();
        let known_states = self.known_peer_state.lock().unwrap();
        let mut learned = self.learned_routes.lock().unwrap();
        learned.retain(|_, r| r.updated_at.elapsed() < ttl && links.contains_key(&r.via_hub));

        let mut by_device: BTreeMap<String, RouteAdvertEntry> = BTreeMap::new();

        // 1. Direct active WS neighbors (hop_count = 1).
        for (peer_name, link) in links.iter() {
            let st = statuses.get(peer_name);
            let rtt_ms = st.and_then(|s| s.rtt_ms);
            let telemetry = st.and_then(|s| s.telemetry.clone());
            by_device.insert(
                peer_name.clone(),
                RouteAdvertEntry {
                    device_id: peer_name.clone(),
                    zone: link
                        .zone
                        .clone()
                        .or_else(|| cfg.peers.get(peer_name).and_then(|p| p.zone.clone())),
                    via_hub: None,
                    hop_count: 1,
                    node_state: link.peer_state,
                    rtt_ms,
                    telemetry,
                },
            );
        }

        // 2. Known sleeping/restoring SEDs parented by this Router (hop_count = 1).
        for (peer_name, &node_state) in known_states.iter() {
            if by_device.contains_key(peer_name) {
                continue;
            }
            if matches!(
                node_state,
                NodeReadiness::Sleeping | NodeReadiness::Restoring
            ) {
                if let Some(pcfg) = cfg.peers.get(peer_name) {
                    let telemetry = statuses.get(peer_name).and_then(|s| s.telemetry.clone());
                    by_device.insert(
                        peer_name.clone(),
                        RouteAdvertEntry {
                            device_id: peer_name.clone(),
                            zone: pcfg.zone.clone(),
                            via_hub: None,
                            hop_count: 1,
                            node_state,
                            rtt_ms: None,
                            telemetry,
                        },
                    );
                }
            }
        }

        // 3. Learned multi-hop routes (with split horizon: never advertise back through `via_hub`).
        for (dev, lr) in learned.iter() {
            if by_device.contains_key(dev) || lr.via_hub == recipient_peer {
                continue;
            }
            by_device.insert(
                dev.clone(),
                RouteAdvertEntry {
                    device_id: lr.device_id.clone(),
                    zone: lr.zone.clone(),
                    via_hub: None,
                    hop_count: lr.hop_count,
                    node_state: lr.node_state,
                    rtt_ms: lr.rtt_ms,
                    telemetry: lr.telemetry.clone(),
                },
            );
        }

        drop(learned);
        drop(known_states);
        drop(links);
        drop(statuses);

        let all_candidates: Vec<RouteAdvertEntry> = by_device.into_values().collect();
        let filtered = filter_route_advert_for_zone(
            &all_candidates,
            recipient_peer,
            recipient_zone,
            cfg.mesh.allow_cross_zone_relay,
        );

        MeshWireFrame::RouteAdvert {
            schema: MESH_WIRE_SCHEMA,
            from_device: cfg.mesh.effective_device_id(),
            zone: recipient_zone.map(ToString::to_string),
            routes: filtered,
            ts_ms: now_ms(),
        }
    }

    fn apply_route_advert(
        &self,
        from_peer: &str,
        link_zone: Option<&str>,
        frame_zone: Option<&str>,
        advertised: &[RouteAdvertEntry],
    ) {
        let cfg = self.load_cfg();
        if check_zone_isolation(&cfg, link_zone, frame_zone).is_err() {
            return;
        }
        let local_device = cfg.mesh.effective_device_id();
        let peer_rtt = self
            .peer_statuses
            .lock()
            .unwrap()
            .get(from_peer)
            .and_then(|s| s.rtt_ms);
        let ttl = Duration::from_secs(ROUTE_ENTRY_TTL_SECS);
        let now_inst = Instant::now();

        #[derive(PartialEq, Eq)]
        struct RouteSnapshotKey {
            via_hub: String,
            hop_count: u8,
            node_state: NodeReadiness,
            zone: Option<String>,
            telemetry: Option<PeerTelemetry>,
        }
        let snapshot_routes =
            |routes: &HashMap<String, LearnedRoute>| -> BTreeMap<String, RouteSnapshotKey> {
                routes
                    .iter()
                    .map(|(k, r)| {
                        (
                            k.clone(),
                            RouteSnapshotKey {
                                via_hub: r.via_hub.clone(),
                                hop_count: r.hop_count,
                                node_state: r.node_state,
                                zone: r.zone.clone(),
                                telemetry: r.telemetry.clone(),
                            },
                        )
                    })
                    .collect()
            };

        let mut gossip_telemetry_updates: Vec<(String, Option<String>, PeerTelemetry)> = Vec::new();

        let routes_changed = {
            let mut routes = self.learned_routes.lock().unwrap();
            routes.retain(|_, r| r.updated_at.elapsed() < ttl);

            let before = snapshot_routes(&routes);

            let mut seen_from_peer: HashSet<String> = HashSet::new();
            for entry in advertised {
                if entry.device_id == local_device || entry.device_id == from_peer {
                    continue;
                }
                if check_zone_isolation(&cfg, link_zone, entry.zone.as_deref()).is_err() {
                    continue;
                }
                if let Some(pcfg) = cfg.peers.get(&entry.device_id) {
                    if check_zone_isolation(&cfg, link_zone, pcfg.zone.as_deref()).is_err() {
                        continue;
                    }
                }
                if entry.hop_count == 0 {
                    continue;
                }
                let eff_hops = entry.hop_count.saturating_add(1);
                if eff_hops > MAX_MESH_HOPS {
                    continue;
                }
                seen_from_peer.insert(entry.device_id.clone());

                let clean_telemetry = entry.telemetry.clone().map(sanitize_peer_telemetry);
                if let Some(ref t) = clean_telemetry {
                    gossip_telemetry_updates.push((
                        entry.device_id.clone(),
                        entry.zone.clone(),
                        t.clone(),
                    ));
                }

                let combined_rtt = match (peer_rtt, entry.rtt_ms) {
                    (Some(a), Some(b)) => Some(a.saturating_add(b)),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                };

                let should_replace = match routes.get(&entry.device_id) {
                    None => true,
                    Some(cur) if cur.via_hub == from_peer => true,
                    Some(cur) if eff_hops < cur.hop_count => true,
                    Some(cur) if eff_hops == cur.hop_count => match (combined_rtt, cur.rtt_ms) {
                        (Some(new_r), Some(old_r)) => new_r < old_r,
                        (Some(_), None) => true,
                        _ => false,
                    },
                    Some(_) => false,
                };
                if should_replace {
                    let preserved_telemetry = clean_telemetry.or_else(|| {
                        routes
                            .get(&entry.device_id)
                            .and_then(|cur| cur.telemetry.clone())
                    });
                    routes.insert(
                        entry.device_id.clone(),
                        LearnedRoute {
                            device_id: entry.device_id.clone(),
                            via_hub: from_peer.to_string(),
                            zone: entry.zone.clone(),
                            hop_count: eff_hops,
                            node_state: entry.node_state,
                            rtt_ms: combined_rtt,
                            telemetry: preserved_telemetry,
                            updated_at: now_inst,
                        },
                    );
                } else if let (Some(t), Some(cur)) =
                    (clean_telemetry, routes.get_mut(&entry.device_id))
                {
                    if cur.telemetry.is_none() {
                        cur.telemetry = Some(t);
                    }
                }
            }

            // Withdraw any routes previously learned via `from_peer` that are no longer advertised.
            routes.retain(|dev, r| r.via_hub != from_peer || seen_from_peer.contains(dev));

            let after = snapshot_routes(&routes);
            before != after
        };

        // Merge same-zone gossiped telemetry into PeerRuntimeStatus ONLY for non-direct
        // (e.g. standby / indirect) peers — NEVER overwrite fresher direct telemetry from
        // an active `WsConnected` peer!
        let mut status_telemetry_changed = false;
        if !gossip_telemetry_updates.is_empty() {
            let mut statuses = self.peer_statuses.lock().unwrap();
            let links = self.active_links.lock().unwrap();
            for (dev, entry_zone, telem) in gossip_telemetry_updates {
                if links.contains_key(&dev) {
                    continue;
                }
                if check_zone_isolation(&cfg, link_zone, entry_zone.as_deref()).is_err() {
                    continue;
                }
                if let Some(st) = statuses.get_mut(&dev) {
                    if st.state == PeerLinkState::WsConnected {
                        continue;
                    }
                    if check_zone_isolation(&cfg, link_zone, st.zone.as_deref()).is_err() {
                        continue;
                    }
                    if st.telemetry.as_ref() != Some(&telem) {
                        st.telemetry = Some(telem);
                        status_telemetry_changed = true;
                    }
                }
            }
        }

        if routes_changed || status_telemetry_changed {
            self.persist_status();
            if cfg.mesh.role == MeshRole::Router {
                self.broadcast_route_adverts();
            }
        }
    }

    fn compute_origin_mac_for_target(
        &self,
        cfg: &Config,
        target_device: &str,
        envelope: &MeshEnvelope,
    ) -> Option<String> {
        let pcfg = cfg.peers.get(target_device)?;
        let store = default_psk_store(&self.state_dir, cfg.mesh.effective_psk_service());
        let psk = load_peer_psk(store.as_ref(), target_device, pcfg).ok()?;
        Some(compute_origin_mac(&psk, envelope))
    }

    fn snapshot(&self) -> MeshRuntimeStatus {
        let cfg = self.load_cfg();
        let now = now_ms();
        let ttl = Duration::from_secs(ROUTE_ENTRY_TTL_SECS);

        let statuses = self.peer_statuses.lock().unwrap();
        let links = self.active_links.lock().unwrap();
        let known_states = self.known_peer_state.lock().unwrap();
        let mut learned = self.learned_routes.lock().unwrap();
        learned.retain(|_, r| r.updated_at.elapsed() < ttl && links.contains_key(&r.via_hub));

        // Identify zones where an SED currently has an active connected hub so idle
        // non-primary backup hubs in those zones report `PeerLinkState::Standby`.
        let mut connected_sed_zones: HashSet<String> = HashSet::new();
        if cfg.mesh.role == MeshRole::Sed {
            for (zname, zcfg) in &cfg.zones {
                if zcfg.hubs.iter().any(|h| links.contains_key(h)) {
                    connected_sed_zones.insert(zname.clone());
                }
            }
        }

        // Build complete live intra-zone routing table (direct 1-hop + gossip-learned 2..=3-hop).
        let mut route_map: BTreeMap<String, RouteAdvertEntry> = BTreeMap::new();
        for (peer_name, link) in links.iter() {
            let st = statuses.get(peer_name);
            route_map.insert(
                peer_name.clone(),
                RouteAdvertEntry {
                    device_id: peer_name.clone(),
                    zone: link
                        .zone
                        .clone()
                        .or_else(|| cfg.peers.get(peer_name).and_then(|p| p.zone.clone())),
                    via_hub: None,
                    hop_count: 1,
                    node_state: link.peer_state,
                    rtt_ms: st.and_then(|s| s.rtt_ms),
                    telemetry: st.and_then(|s| s.telemetry.clone()),
                },
            );
        }
        for (dev, lr) in learned.iter() {
            route_map
                .entry(dev.clone())
                .or_insert_with(|| RouteAdvertEntry {
                    device_id: lr.device_id.clone(),
                    zone: lr.zone.clone(),
                    via_hub: Some(lr.via_hub.clone()),
                    hop_count: lr.hop_count,
                    node_state: lr.node_state,
                    rtt_ms: lr.rtt_ms,
                    telemetry: lr.telemetry.clone(),
                });
        }

        let mut peers = Vec::new();
        for (name, pcfg) in &cfg.peers {
            let depth = outbox_list(&self.state_dir, name, now)
                .map(|v| v.len())
                .unwrap_or(0);
            let is_direct = links.contains_key(name);
            let is_standby_hub = cfg.mesh.role == MeshRole::Sed
                && !is_direct
                && cfg
                    .zones
                    .iter()
                    .any(|(z, zc)| connected_sed_zones.contains(z) && zc.hubs.contains(name));
            let indirect_route = if is_direct { None } else { learned.get(name) };

            let mut row = if let Some(st) = statuses.get(name) {
                let mut cloned = st.clone();
                if cloned.zone.is_none() {
                    cloned.zone = pcfg.zone.clone();
                }
                cloned.outbox_depth = depth;
                cloned
            } else {
                PeerRuntimeStatus {
                    peer: name.clone(),
                    zone: pcfg.zone.clone(),
                    state: if is_standby_hub {
                        PeerLinkState::Standby
                    } else if pcfg.ws_url.is_some() {
                        PeerLinkState::WsReconnecting
                    } else {
                        PeerLinkState::SshOnly
                    },
                    peer_node_state: known_states
                        .get(name)
                        .copied()
                        .unwrap_or(NodeReadiness::Ready),
                    rtt_ms: None,
                    rtt_history_ms: Vec::new(),
                    via_hub: None,
                    hop_count: 0,
                    last_seen_ms: None,
                    last_error: None,
                    outbox_depth: depth,
                    telemetry: None,
                }
            };

            if is_standby_hub {
                row.state = PeerLinkState::Standby;
                row.last_error = None;
            }
            if is_direct {
                row.via_hub = None;
                row.hop_count = 1;
            } else if let Some(lr) = indirect_route {
                row.via_hub = Some(lr.via_hub.clone());
                row.hop_count = lr.hop_count;
                row.peer_node_state = lr.node_state;
                if row.rtt_ms.is_none() {
                    row.rtt_ms = lr.rtt_ms;
                }
                if row.state != PeerLinkState::WsConnected {
                    if let Some(ref t) = lr.telemetry {
                        row.telemetry = Some(t.clone());
                    }
                }
            } else {
                row.via_hub = None;
                row.hop_count = 0;
            }

            peers.push(row);
        }

        let routes: Vec<RouteAdvertEntry> = route_map.into_values().collect();
        drop(learned);
        drop(known_states);
        drop(links);
        drop(statuses);

        MeshRuntimeStatus {
            schema: RUNTIME_STATUS_SCHEMA,
            device_id: cfg.mesh.effective_device_id(),
            role: cfg.mesh.role,
            listen_addr: self.active_listen_addr.lock().unwrap().clone(),
            allow_cross_zone_relay: cfg.mesh.allow_cross_zone_relay,
            local_node_state: self.current_local_state(),
            uds_active: self.uds_active.load(Ordering::Relaxed),
            updated_at_ms: now,
            peers,
            routes,
        }
    }

    fn persist_status(&self) {
        let snap = self.snapshot();
        let _ = write_runtime_status(&self.state_dir, &snap);
    }

    fn broadcast_will_sleep(&self, reason: &str) {
        let senders: Vec<mpsc::SyncSender<OutboundOp>> = self
            .active_links
            .lock()
            .unwrap()
            .values()
            .map(|l| l.tx.clone())
            .collect();
        for tx in senders {
            let _ = tx.try_send(OutboundOp::WillSleep {
                est_ttl_secs: 3600,
                reason: reason.to_string(),
            });
        }
    }

    fn broadcast_wake_ready(&self, node_state: NodeReadiness) {
        self.wake_generation.fetch_add(1, Ordering::SeqCst);
        let senders: Vec<mpsc::SyncSender<OutboundOp>> = self
            .active_links
            .lock()
            .unwrap()
            .values()
            .map(|l| l.tx.clone())
            .collect();
        for tx in senders {
            let _ = tx.try_send(OutboundOp::WakeReady { node_state });
            let _ = tx.try_send(OutboundOp::Ping {
                reason: "wake".to_string(),
                reply_tx: None,
            });
            if node_state == NodeReadiness::Ready {
                let _ = tx.try_send(OutboundOp::FlushOutbox { reply_tx: None });
            }
        }
    }

    fn handle_local_request(&self, req: LocalMeshRequest) -> LocalMeshResponse {
        match req {
            LocalMeshRequest::Status => LocalMeshResponse::Status {
                snapshot: self.snapshot(),
            },
            LocalMeshRequest::Ping { peer } => {
                let tx = self
                    .active_links
                    .lock()
                    .unwrap()
                    .get(&peer)
                    .map(|l| l.tx.clone());
                let Some(tx) = tx else {
                    return LocalMeshResponse::NotConnected {
                        reason: format!("no active P2P WebSocket tunnel to `{peer}`"),
                    };
                };
                let (reply_tx, reply_rx) = mpsc::sync_channel(1);
                if tx
                    .try_send(OutboundOp::Ping {
                        reason: "cli_ping".to_string(),
                        reply_tx: Some(reply_tx),
                    })
                    .is_err()
                {
                    return LocalMeshResponse::NotConnected {
                        reason: format!("outbound queue full for `{peer}`"),
                    };
                }
                reply_rx
                    .recv_timeout(WS_RPC_ACK_TIMEOUT)
                    .unwrap_or_else(|_| LocalMeshResponse::NotConnected {
                        reason: format!("P2P WebSocket ping timed out for `{peer}`"),
                    })
            }
            LocalMeshRequest::Send { peer, envelope } => {
                let cfg = self.load_cfg();
                let origin_mac =
                    self.compute_origin_mac_for_target(&cfg, &envelope.to_device, &envelope);

                // 1. Direct 1-hop active WS tunnel.
                let link_opt = self
                    .active_links
                    .lock()
                    .unwrap()
                    .get(&peer)
                    .map(|l| (l.tx.clone(), l.peer_state));
                if let Some((tx, peer_state)) = link_opt {
                    if matches!(
                        peer_state,
                        NodeReadiness::Sleeping | NodeReadiness::Restoring
                    ) {
                        return self.buffer_for_sleeping_peer(&peer, &envelope, peer_state);
                    }
                    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
                    if tx
                        .try_send(OutboundOp::SendEnvelope {
                            envelope: envelope.clone(),
                            hop_count: 0,
                            via: Vec::new(),
                            origin_mac,
                            target: PendingAckTarget::Local {
                                reply_tx: Some(reply_tx),
                                from_outbox: false,
                            },
                        })
                        .is_err()
                    {
                        return LocalMeshResponse::NotConnected {
                            reason: format!("outbound queue full for `{peer}`"),
                        };
                    }
                    return reply_rx
                        .recv_timeout(WS_RPC_ACK_TIMEOUT)
                        .unwrap_or_else(|_| LocalMeshResponse::NotConnected {
                            reason: format!("P2P WebSocket ack timed out for `{peer}`"),
                        });
                }

                // 2. Parent Hub sleep awareness: if a Router knows this SED explicitly sent
                // WILL_SLEEP (even after TCP closed while asleep), buffer immediately into
                // parent Outbox instead of wasting time on an unreachable SSH attempt!
                let known_state = self.known_peer_state.lock().unwrap().get(&peer).copied();
                if cfg.mesh.role == MeshRole::Router
                    && matches!(
                        known_state,
                        Some(NodeReadiness::Sleeping | NodeReadiness::Restoring)
                    )
                {
                    return self.buffer_for_sleeping_peer(
                        &peer,
                        &envelope,
                        known_state.unwrap_or(NodeReadiness::Sleeping),
                    );
                }

                // 3. Intra-zone multi-hop route learned via `ROUTE_ADVERT` gossip.
                let ttl = Duration::from_secs(ROUTE_ENTRY_TTL_SECS);
                let next_hop_tx = {
                    let routes = self.learned_routes.lock().unwrap();
                    let links = self.active_links.lock().unwrap();
                    routes
                        .get(&peer)
                        .filter(|r| r.updated_at.elapsed() < ttl && r.hop_count <= MAX_MESH_HOPS)
                        .and_then(|r| {
                            let next_link = links.get(&r.via_hub)?;
                            let target_zone = cfg
                                .peers
                                .get(&peer)
                                .and_then(|p| p.zone.as_deref())
                                .or(r.zone.as_deref());
                            if check_zone_isolation(&cfg, next_link.zone.as_deref(), target_zone)
                                .is_err()
                            {
                                return None;
                            }
                            Some(next_link.tx.clone())
                        })
                };
                if let Some(tx) = next_hop_tx {
                    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
                    if tx
                        .try_send(OutboundOp::SendEnvelope {
                            envelope: envelope.clone(),
                            hop_count: 0,
                            via: Vec::new(),
                            origin_mac,
                            target: PendingAckTarget::Local {
                                reply_tx: Some(reply_tx),
                                from_outbox: false,
                            },
                        })
                        .is_err()
                    {
                        return LocalMeshResponse::NotConnected {
                            reason: format!("multi-hop outbound queue full for `{peer}`"),
                        };
                    }
                    return reply_rx
                        .recv_timeout(WS_RPC_ACK_TIMEOUT)
                        .unwrap_or_else(|_| LocalMeshResponse::NotConnected {
                            reason: format!("P2P WebSocket multi-hop ack timed out for `{peer}`"),
                        });
                }

                LocalMeshResponse::NotConnected {
                    reason: format!("no active P2P WebSocket tunnel to `{peer}`"),
                }
            }
            LocalMeshRequest::Flush { peer } => {
                let targets: Vec<mpsc::SyncSender<OutboundOp>> = {
                    let links = self.active_links.lock().unwrap();
                    match peer.as_deref() {
                        Some(p) => links.get(p).map(|l| vec![l.tx.clone()]).unwrap_or_default(),
                        None => links.values().map(|l| l.tx.clone()).collect(),
                    }
                };
                if targets.is_empty() {
                    return LocalMeshResponse::NotConnected {
                        reason: "no active P2P WebSocket tunnels".to_string(),
                    };
                }
                let mut total_delivered = 0usize;
                let mut total_buffered = 0usize;
                for tx in targets {
                    let (rtx, rrx) = mpsc::sync_channel(1);
                    if tx
                        .try_send(OutboundOp::FlushOutbox {
                            reply_tx: Some(rtx),
                        })
                        .is_ok()
                    {
                        if let Ok(LocalMeshResponse::Flushed {
                            delivered,
                            buffered,
                        }) = rrx.recv_timeout(WS_RPC_ACK_TIMEOUT)
                        {
                            total_delivered += delivered;
                            total_buffered += buffered;
                        }
                    }
                }
                LocalMeshResponse::Flushed {
                    delivered: total_delivered,
                    buffered: total_buffered,
                }
            }
            LocalMeshRequest::ListSessions { peer, include_all } => {
                let cfg = self.load_cfg();
                let local_device = cfg.mesh.effective_device_id();
                if peer == local_device {
                    let sessions = collect_local_sessions(&self.state_dir, include_all);
                    return LocalMeshResponse::Sessions {
                        peer,
                        zone: None,
                        rtt_ms: 0,
                        hop_count: 0,
                        via_hub: None,
                        sessions,
                    };
                }

                // 1. Direct 1-hop active WS link.
                let direct = self
                    .active_links
                    .lock()
                    .unwrap()
                    .get(&peer)
                    .map(|l| (l.tx.clone(), l.zone.clone(), l.peer_state));
                if let Some((tx, link_zone, peer_state)) = direct {
                    if peer_state == NodeReadiness::Sleeping {
                        return LocalMeshResponse::NotConnected {
                            reason: format!("peer `{peer}` is sleeping"),
                        };
                    }
                    let req_id = moss_core::debug::new_trace_id();
                    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
                    if tx
                        .try_send(OutboundOp::ListSessionsReq {
                            request_id: req_id,
                            target_device: peer.clone(),
                            include_all,
                            hop_count: 0,
                            via: Vec::new(),
                            target: PendingSessionsTarget::Local {
                                reply_tx,
                                target_peer: peer.clone(),
                                zone: link_zone
                                    .or_else(|| cfg.peers.get(&peer).and_then(|p| p.zone.clone())),
                                hop_count: 1,
                                via_hub: None,
                            },
                        })
                        .is_err()
                    {
                        return LocalMeshResponse::NotConnected {
                            reason: format!("outbound queue full for `{peer}`"),
                        };
                    }
                    return reply_rx
                        .recv_timeout(WS_SESSIONS_LOCAL_TIMEOUT)
                        .unwrap_or_else(|_| LocalMeshResponse::NotConnected {
                            reason: format!("P2P WebSocket list_sessions timed out for `{peer}`"),
                        });
                }

                // 2. Intra-zone multi-hop route (e.g. standby hub or 2..=3-hop peer via `via_hub`).
                let ttl = Duration::from_secs(ROUTE_ENTRY_TTL_SECS);
                let next_hop = {
                    let links = self.active_links.lock().unwrap();
                    let routes = self.learned_routes.lock().unwrap();
                    routes
                        .get(&peer)
                        .filter(|r| r.updated_at.elapsed() < ttl && r.hop_count <= MAX_MESH_HOPS)
                        .and_then(|r| {
                            let next_link = links.get(&r.via_hub)?;
                            let target_zone = cfg
                                .peers
                                .get(&peer)
                                .and_then(|p| p.zone.as_deref())
                                .or(r.zone.as_deref());
                            if check_zone_isolation(&cfg, next_link.zone.as_deref(), target_zone)
                                .is_err()
                            {
                                return None;
                            }
                            Some((
                                next_link.tx.clone(),
                                r.via_hub.clone(),
                                r.hop_count,
                                target_zone.map(ToString::to_string),
                                r.node_state,
                            ))
                        })
                };
                if let Some((tx, via_hub, hop_count, target_zone, node_state)) = next_hop {
                    if node_state == NodeReadiness::Sleeping {
                        return LocalMeshResponse::NotConnected {
                            reason: format!("peer `{peer}` is sleeping"),
                        };
                    }
                    let req_id = moss_core::debug::new_trace_id();
                    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
                    if tx
                        .try_send(OutboundOp::ListSessionsReq {
                            request_id: req_id,
                            target_device: peer.clone(),
                            include_all,
                            hop_count: 0,
                            via: Vec::new(),
                            target: PendingSessionsTarget::Local {
                                reply_tx,
                                target_peer: peer.clone(),
                                zone: target_zone,
                                hop_count,
                                via_hub: Some(via_hub),
                            },
                        })
                        .is_err()
                    {
                        return LocalMeshResponse::NotConnected {
                            reason: format!("multi-hop outbound queue full for `{peer}`"),
                        };
                    }
                    return reply_rx
                        .recv_timeout(WS_SESSIONS_LOCAL_TIMEOUT)
                        .unwrap_or_else(|_| LocalMeshResponse::NotConnected {
                            reason: format!(
                                "P2P WebSocket multi-hop list_sessions timed out for `{peer}`"
                            ),
                        });
                }

                LocalMeshResponse::NotConnected {
                    reason: format!("no active P2P WebSocket tunnel to `{peer}`"),
                }
            }
        }
    }

    fn buffer_for_sleeping_peer(
        &self,
        peer: &str,
        envelope: &MeshEnvelope,
        peer_state: NodeReadiness,
    ) -> LocalMeshResponse {
        match outbox_enqueue(&self.state_dir, peer, envelope.clone(), now_ms()) {
            Ok(_) => {
                self.persist_status();
                let reason = match peer_state {
                    NodeReadiness::Sleeping => "buffered_at_hub_peer_sleeping",
                    NodeReadiness::Restoring => "buffered_at_hub_peer_restoring",
                    NodeReadiness::Ready => "buffered_at_hub",
                };
                LocalMeshResponse::Delivered {
                    status: WireAckStatus::BufferedAtHub,
                    code: 202,
                    reason: Some(reason.to_string()),
                    remote_slot_id: None,
                    delivery_status: Some("buffered_at_hub".to_string()),
                    rtt_ms: 0,
                }
            }
            Err(e) => LocalMeshResponse::Error {
                message: format!("failed buffering envelope for `{peer}`: {e:#}"),
            },
        }
    }
}

/// Top-level supervisor ticked inside `cmd::daemon::run()`.
pub struct MeshSupervisor {
    rt: Arc<MeshRuntime>,
    started: bool,
    started_at: Instant,
    was_sleeping: bool,
    was_restoring: bool,
    last_cfg_fingerprint: String,
    last_cfg_check: Instant,
    threads: Vec<std::thread::JoinHandle<()>>,
    generation_stop: Arc<AtomicBool>,
}

impl MeshSupervisor {
    pub fn new(state_dir: PathBuf, cfg_path: PathBuf, stop: Arc<AtomicBool>) -> Self {
        let rt = Arc::new(MeshRuntime {
            state_dir,
            cfg_path,
            stop: Arc::clone(&stop),
            next_gen: AtomicU64::new(0),
            local_node_state: Mutex::new(NodeReadiness::Ready),
            uds_active: AtomicBool::new(false),
            active_links: Mutex::new(HashMap::new()),
            known_peer_state: Mutex::new(HashMap::new()),
            peer_statuses: Mutex::new(BTreeMap::new()),
            learned_routes: Mutex::new(HashMap::new()),
            active_listen_addr: Mutex::new(None),
            wake_generation: AtomicU64::new(0),
            local_telemetry_cache: Mutex::new(None),
        });
        Self {
            rt,
            started: false,
            started_at: Instant::now(),
            was_sleeping: false,
            was_restoring: false,
            last_cfg_fingerprint: String::new(),
            last_cfg_check: Instant::now() - Duration::from_secs(60),
            threads: Vec::new(),
            generation_stop: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Tick from the daemon main loop: starts/reloads P2P listeners & outbound zone workers,
    /// tracks `BootRecovery` restoring gate, and propagates macOS `willSleep`/`didWake` hints.
    pub fn tick(&mut self, now: Instant, boot_restoring: bool, log: &impl Fn(&str)) {
        if self.rt.stop.load(Ordering::Relaxed) {
            return;
        }

        // 1. Track BootRecovery restoring state (capped at 45s so a stalled restore never blocks forever).
        let effective_restoring =
            boot_restoring && self.started_at.elapsed().as_secs() < BOOT_RESTORING_MAX_SECS;
        if effective_restoring && !self.was_restoring {
            self.was_restoring = true;
            if !self.was_sleeping {
                self.rt.set_local_state(NodeReadiness::Restoring);
                self.rt.persist_status();
            }
        } else if !effective_restoring && self.was_restoring {
            self.was_restoring = false;
            if !self.was_sleeping {
                self.rt.set_local_state(NodeReadiness::Ready);
                self.rt.broadcast_wake_ready(NodeReadiness::Ready);
                self.rt.persist_status();
                log("mesh-p2p: boot recovery finished -> announced READY to hubs");
            }
        }

        // 2. Check config fingerprint on startup and every 10s for hot config changes.
        if !self.started || now.duration_since(self.last_cfg_check) >= Duration::from_secs(10) {
            self.last_cfg_check = now;
            let cfg = self.rt.load_cfg();
            let fp = config_mesh_fingerprint(&cfg);
            if !self.started || fp != self.last_cfg_fingerprint {
                if self.started {
                    log("mesh-p2p: mesh config changed; restarting P2P supervisor workers");
                    self.stop_generation();
                }
                self.last_cfg_fingerprint = fp;
                self.started = true;
                self.start_generation(&cfg, log);
            }
        }

        // 3. Observe macOS willSleepNotification / wake hints via network-hint.json.
        if let Some(hint) = read_fresh_hint(&self.rt.state_dir, now_ms()) {
            let sleeping_now = hint.is_sleeping();
            if sleeping_now && !self.was_sleeping {
                self.was_sleeping = true;
                self.rt.set_local_state(NodeReadiness::Sleeping);
                self.rt.broadcast_will_sleep("macos_will_sleep");
                self.rt.persist_status();
                log("mesh-p2p: macOS willSleep detected -> sent WILL_SLEEP to active hubs");
            } else if !sleeping_now && self.was_sleeping {
                self.was_sleeping = false;
                let target = if effective_restoring {
                    NodeReadiness::Restoring
                } else {
                    NodeReadiness::Ready
                };
                self.rt.set_local_state(target);
                self.rt.broadcast_wake_ready(target);
                self.rt.persist_status();
                log("mesh-p2p: system woke -> sent WakeReady & 5s wake PING to hubs");
            }
        }
    }

    /// Trigger immediate post-outage reconnect + WakeReady probe on network recovery.
    pub fn on_network_recovered(&mut self, log: &impl Fn(&str)) {
        if self.was_sleeping {
            self.was_sleeping = false;
        }
        let state = if self.was_restoring {
            NodeReadiness::Restoring
        } else {
            NodeReadiness::Ready
        };
        self.rt.set_local_state(state);
        self.rt.broadcast_wake_ready(state);
        self.rt.persist_status();
        log("mesh-p2p: network recovered -> triggered wake probe & outbox flush");
    }

    /// Cleanly stop all MeshSupervisor worker threads and remove local `mesh.sock`.
    pub fn join(&mut self) {
        self.stop_generation();
        let sock = mesh_uds_socket_path(&self.rt.state_dir);
        let _ = std::fs::remove_file(sock);
    }

    fn stop_generation(&mut self) {
        self.generation_stop.store(true, Ordering::SeqCst);
        for handle in self.threads.drain(..) {
            let _ = handle.join();
        }
        self.rt.active_links.lock().unwrap().clear();
        self.rt.learned_routes.lock().unwrap().clear();
        self.rt.uds_active.store(false, Ordering::Relaxed);
        *self.rt.active_listen_addr.lock().unwrap() = None;
        self.generation_stop = Arc::new(AtomicBool::new(false));
    }

    fn start_generation(&mut self, cfg: &Config, log: &impl Fn(&str)) {
        let is_router = cfg.mesh.role == MeshRole::Router;
        let wants_router_listener = is_router && cfg.mesh.listen_addr.is_some();
        let router_backbone_targets = if is_router {
            resolve_router_backbone_targets(cfg)
        } else {
            Vec::new()
        };
        let outbound_zones = if is_router {
            BTreeMap::new()
        } else {
            resolve_outbound_zone_targets(cfg)
        };

        if !wants_router_listener && router_backbone_targets.is_empty() && outbound_zones.is_empty()
        {
            self.rt.persist_status();
            return;
        }

        // Start local UDS server (`mesh.sock`, 0o600 + UID check) for <15ms CLI delegation.
        let rt_uds = Arc::clone(&self.rt);
        let gen_stop_uds = Arc::clone(&self.generation_stop);
        match start_uds_listener(rt_uds, gen_stop_uds) {
            Ok(handle) => {
                self.threads.push(handle);
                log(&format!(
                    "mesh-p2p: local UDS active at {}",
                    mesh_uds_socket_path(&self.rt.state_dir).display()
                ));
            }
            Err(e) => {
                log(&format!("mesh-p2p: failed starting local UDS: {e:#}"));
            }
        }

        // Start Router inbound WebSocket listener ONLY when `role = "router"` + validated private/Tailscale IP.
        if wants_router_listener {
            let raw_addr = cfg.mesh.listen_addr.as_deref().unwrap_or("");
            match validate_mesh_bind_addr(raw_addr) {
                Ok(bind_addr) => match start_router_listener(
                    Arc::clone(&self.rt),
                    Arc::clone(&self.generation_stop),
                    bind_addr,
                ) {
                    Ok((bound_addr, handle)) => {
                        *self.rt.active_listen_addr.lock().unwrap() = Some(bound_addr.to_string());
                        self.threads.push(handle);
                        log(&format!(
                            "mesh-p2p: router WS listening on {bound_addr} (allow_cross_zone_relay={})",
                            cfg.mesh.allow_cross_zone_relay
                        ));
                    }
                    Err(e) => {
                        log(&format!(
                            "mesh-p2p: router listener bind failed on {bind_addr}: {e:#}"
                        ));
                    }
                },
                Err(e) => {
                    log(&format!("mesh-p2p: refused unsafe listen_addr: {e:#}"));
                }
            }
        }

        // Phase 2: When `role = "router"`, spawn one intra-zone backbone WS worker per same-zone
        // peer with `ws_url.is_some()` (strict `check_zone_isolation`; never crosses zones when
        // `allow_cross_zone_relay == false`).
        for (peer_name, peer_zone) in router_backbone_targets {
            let rt_peer = Arc::clone(&self.rt);
            let gen_stop_peer = Arc::clone(&self.generation_stop);
            log(&format!(
                "mesh-p2p: router backbone worker starting for `{peer_name}` (zone={})",
                peer_zone.as_deref().unwrap_or("<none>")
            ));
            let label = peer_name.clone();
            if let Ok(handle) = std::thread::Builder::new()
                .name(format!("mesh-backbone-{label}"))
                .spawn(move || {
                    run_router_backbone_worker(rt_peer, gen_stop_peer, peer_name, peer_zone);
                })
            {
                self.threads.push(handle);
            }
        }

        // For `role = "sed"`, spawn one strictly isolated outbound supervisor thread per configured zone.
        for (zone_name, hubs) in outbound_zones {
            let allow_failover = cfg
                .zones
                .get(&zone_name)
                .map(|z| z.allow_intra_zone_failover)
                .unwrap_or(true);
            let rt_zone = Arc::clone(&self.rt);
            let gen_stop_zone = Arc::clone(&self.generation_stop);
            log(&format!(
                "mesh-p2p: zone `{zone_name}` outbound worker starting ({} hub(s), failover={allow_failover})",
                hubs.len()
            ));
            let zone_label = zone_name.clone();
            if let Ok(handle) = std::thread::Builder::new()
                .name(format!("mesh-zone-{zone_label}"))
                .spawn(move || {
                    run_zone_outbound_supervisor(
                        rt_zone,
                        gen_stop_zone,
                        zone_name,
                        hubs,
                        allow_failover,
                    );
                })
            {
                self.threads.push(handle);
            }
        }

        self.rt.persist_status();
    }
}

fn config_mesh_fingerprint(cfg: &Config) -> String {
    let mut parts = vec![
        format!("dev={}", cfg.mesh.effective_device_id()),
        format!("role={}", cfg.mesh.role.as_str()),
        format!("listen={:?}", cfg.mesh.listen_addr),
        format!("relay={}", cfg.mesh.allow_cross_zone_relay),
        format!("hb={}", cfg.mesh.effective_ws_heartbeat_secs()),
        format!("psk_svc={}", cfg.mesh.effective_psk_service()),
    ];
    for (z, zc) in &cfg.zones {
        parts.push(format!(
            "zone:{z}={:?}:{}",
            zc.hubs, zc.allow_intra_zone_failover
        ));
    }
    for (p, pc) in &cfg.peers {
        parts.push(format!(
            "peer:{p}={:?}:{:?}:{:?}:{}:{}",
            pc.zone, pc.ws_url, pc.keychain_ref, pc.allow_inbound, pc.allow_outbound
        ));
    }
    parts.join("|")
}

// ============================================================================
// Local UDS Server & Client (`mesh.sock`, `0o600` + Peer UID Check)
// ============================================================================

fn start_uds_listener(
    rt: Arc<MeshRuntime>,
    gen_stop: Arc<AtomicBool>,
) -> Result<std::thread::JoinHandle<()>> {
    let sock_path = mesh_uds_socket_path(&rt.state_dir);
    if let Some(parent) = sock_path.parent() {
        ensure_private_dir(parent)?;
    }
    let _ = std::fs::remove_file(&sock_path);
    let listener = UnixListener::bind(&sock_path)
        .with_context(|| format!("bind mesh UDS {}", sock_path.display()))?;
    std::fs::set_permissions(&sock_path, std::fs::Permissions::from_mode(0o600))
        .with_context(|| format!("chmod 0600 {}", sock_path.display()))?;
    listener.set_nonblocking(true)?;
    rt.uds_active.store(true, Ordering::Relaxed);

    let handle = std::thread::Builder::new()
        .name("mesh-uds".to_string())
        .spawn(move || {
            let my_uid = unsafe { libc::geteuid() };
            while !rt.stop.load(Ordering::Relaxed) && !gen_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let rt_conn = Arc::clone(&rt);
                        let _ = std::thread::Builder::new()
                            .name("mesh-uds-req".to_string())
                            .spawn(move || handle_uds_client(rt_conn, stream, my_uid));
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            }
            rt.uds_active.store(false, Ordering::Relaxed);
            let _ = std::fs::remove_file(&sock_path);
        })
        .context("spawn mesh-uds thread")?;
    Ok(handle)
}

fn handle_uds_client(rt: Arc<MeshRuntime>, mut stream: UnixStream, expected_uid: u32) {
    // On macOS/BSD, accepted sockets inherit `O_NONBLOCK` from the non-blocking
    // listener. Reset to blocking mode so responses exceeding the 8 KiB Unix
    // socket send buffer (e.g. 40 remote sessions) never truncate on `EAGAIN`.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(UDS_CLIENT_TIMEOUT));
    let _ = stream.set_write_timeout(Some(UDS_CLIENT_TIMEOUT));
    if !verify_uds_peer_uid(&stream, expected_uid) {
        let resp = LocalMeshResponse::Error {
            message: "peer UID mismatch on mesh.sock".to_string(),
        };
        if let Ok(line) = serde_json::to_string(&resp) {
            let _ = writeln!(stream, "{line}");
        }
        return;
    }

    let mut reader = BufReader::new(&stream);
    let mut line = String::new();
    let Ok(n) = reader.read_line(&mut line) else {
        return;
    };
    if n == 0 || line.len() > MAX_WIRE_FRAME_BYTES {
        return;
    }
    let resp = match serde_json::from_str::<LocalMeshRequest>(line.trim()) {
        Ok(req) => rt.handle_local_request(req),
        Err(e) => LocalMeshResponse::Error {
            message: format!("invalid local mesh request: {e}"),
        },
    };
    if let Ok(encoded) = serde_json::to_string(&resp) {
        let _ = writeln!(stream, "{encoded}");
        let _ = stream.flush();
    }
}

#[cfg(target_os = "macos")]
fn verify_uds_peer_uid(stream: &UnixStream, expected_uid: u32) -> bool {
    use std::os::unix::io::AsRawFd;
    let mut euid: libc::uid_t = u32::MAX;
    let mut egid: libc::gid_t = u32::MAX;
    let rc = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut euid, &mut egid) };
    rc == 0 && euid == expected_uid
}

#[cfg(target_os = "linux")]
fn verify_uds_peer_uid(stream: &UnixStream, expected_uid: u32) -> bool {
    use std::os::unix::io::AsRawFd;
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cred as *mut _ as *mut libc::c_void,
            &mut len,
        )
    };
    rc == 0 && cred.uid == expected_uid
}

/// Send one request over local `<state_dir>/mesh/mesh.sock` to the running daemon.
/// Returns `None` if no daemon UDS socket is listening (caller falls back to SSH).
pub fn call_local_mesh_uds(
    state_dir: &Path,
    req: &LocalMeshRequest,
    timeout: Duration,
) -> Option<LocalMeshResponse> {
    let sock_path = mesh_uds_socket_path(state_dir);
    if !sock_path.exists() {
        return None;
    }
    let mut stream = UnixStream::connect(&sock_path).ok()?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let encoded = serde_json::to_string(req).ok()?;
    writeln!(stream, "{encoded}").ok()?;
    stream.flush().ok()?;
    let mut reader = BufReader::new(&stream);
    let mut line = String::new();
    let n = reader.read_line(&mut line).ok()?;
    if n == 0 {
        return None;
    }
    serde_json::from_str::<LocalMeshResponse>(line.trim()).ok()
}

/// Fast-path delivery helper called by `cmd::peer::deliver_envelope_direct`.
/// Returns `Some(RemoteDeliveryOutcome)` when the live WS tunnel handled or buffered the envelope,
/// or `None` when WS is unavailable so the caller seamlessly falls back to `dev.75` SSH.
pub fn try_deliver_via_uds(
    state_dir: &Path,
    peer: &str,
    envelope: &MeshEnvelope,
) -> Option<RemoteDeliveryOutcome> {
    let resp = call_local_mesh_uds(
        state_dir,
        &LocalMeshRequest::Send {
            peer: peer.to_string(),
            envelope: envelope.clone(),
        },
        UDS_CLIENT_TIMEOUT,
    )?;
    match resp {
        LocalMeshResponse::Delivered {
            status,
            code,
            reason,
            remote_slot_id,
            delivery_status,
            ..
        } => match status {
            WireAckStatus::Accepted => Some(RemoteDeliveryOutcome::Accepted {
                status: "accepted".to_string(),
                remote_slot_id,
                delivery_status: delivery_status.or_else(|| Some("ws_delivered".to_string())),
                transport: DeliveryTransport::Ws,
            }),
            WireAckStatus::Duplicate => Some(RemoteDeliveryOutcome::Accepted {
                status: "duplicate".to_string(),
                remote_slot_id,
                delivery_status,
                transport: DeliveryTransport::Ws,
            }),
            WireAckStatus::BufferedAtHub => Some(RemoteDeliveryOutcome::Accepted {
                status: "buffered_at_hub".to_string(),
                remote_slot_id: None,
                delivery_status: delivery_status.or_else(|| Some("buffered_at_hub".to_string())),
                transport: DeliveryTransport::Ws,
            }),
            WireAckStatus::DeferredRestoring => Some(RemoteDeliveryOutcome::TransportError(
                reason.unwrap_or_else(|| "peer_restoring_deferred".to_string()),
            )),
            WireAckStatus::Rejected => {
                if matches!(code, 502..=504) {
                    Some(RemoteDeliveryOutcome::TransportError(
                        reason.unwrap_or_else(|| format!("relay_error_{code}")),
                    ))
                } else {
                    Some(RemoteDeliveryOutcome::ExplicitReject {
                        code,
                        reason: reason.unwrap_or_else(|| "rejected".to_string()),
                    })
                }
            }
        },
        LocalMeshResponse::NotConnected { .. } | LocalMeshResponse::Error { .. } => None,
        _ => None,
    }
}

// ============================================================================
// Router Inbound WebSocket Listener (`role = "router"`, Private/Tailscale IP Only)
// ============================================================================

fn start_router_listener(
    rt: Arc<MeshRuntime>,
    gen_stop: Arc<AtomicBool>,
    bind_addr: std::net::SocketAddr,
) -> Result<(std::net::SocketAddr, std::thread::JoinHandle<()>)> {
    let listener = TcpListener::bind(bind_addr)
        .with_context(|| format!("bind mesh router WS on {bind_addr}"))?;
    let local_addr = listener.local_addr()?;
    listener.set_nonblocking(true)?;

    let handle = std::thread::Builder::new()
        .name("mesh-router-ws".to_string())
        .spawn(move || {
            while !rt.stop.load(Ordering::Relaxed) && !gen_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _peer_addr)) => {
                        let rt_conn = Arc::clone(&rt);
                        let stop_conn = Arc::clone(&gen_stop);
                        let _ = std::thread::Builder::new()
                            .name("mesh-inbound-peer".to_string())
                            .spawn(move || handle_inbound_router_conn(rt_conn, stop_conn, stream));
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(40));
                    }
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(150));
                    }
                }
            }
        })
        .context("spawn mesh-router-ws thread")?;

    Ok((local_addr, handle))
}

#[allow(clippy::field_reassign_with_default)]
fn ws_config() -> WebSocketConfig {
    let mut cfg = WebSocketConfig::default();
    cfg.max_message_size = Some(MAX_WIRE_FRAME_BYTES);
    cfg.max_frame_size = Some(MAX_WIRE_FRAME_BYTES);
    cfg
}

fn handle_inbound_router_conn(rt: Arc<MeshRuntime>, gen_stop: Arc<AtomicBool>, stream: TcpStream) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(WS_HANDSHAKE_TIMEOUT));
    let _ = stream.set_write_timeout(Some(WS_HANDSHAKE_TIMEOUT));

    let Ok(mut ws) = accept_with_config(stream, Some(ws_config())) else {
        return;
    };

    let cfg = rt.load_cfg();
    let auth_res = server_handshake(&rt, &cfg, &mut ws);
    let Ok((peer_name, peer_zone, peer_node_state, remote_role, peer_telemetry)) = auth_res else {
        let _ = ws.close(None);
        return;
    };

    let _ = run_authenticated_ws_loop(
        rt,
        gen_stop,
        ws,
        peer_name,
        peer_zone,
        remote_role,
        peer_node_state,
        peer_telemetry,
        true,
    );
}

#[allow(clippy::type_complexity)]
fn server_handshake(
    rt: &MeshRuntime,
    cfg: &Config,
    ws: &mut WebSocket<TcpStream>,
) -> Result<(
    String,
    Option<String>,
    NodeReadiness,
    MeshRole,
    Option<PeerTelemetry>,
)> {
    let hello = read_wire_frame(ws)?;
    let MeshWireFrame::Hello {
        schema,
        device_id,
        role: remote_role,
        zone: hello_zone,
        node_state,
        client_nonce,
        ts_ms: client_ts_ms,
        telemetry: peer_telemetry,
        ..
    } = hello
    else {
        let _ = send_wire_frame(
            ws,
            &MeshWireFrame::Error {
                code: 400,
                reason: "expected_hello".to_string(),
            },
        );
        bail!("expected hello frame");
    };

    if schema != MESH_WIRE_SCHEMA {
        let _ = send_wire_frame(
            ws,
            &MeshWireFrame::Error {
                code: 400,
                reason: "unsupported_schema".to_string(),
            },
        );
        bail!("unsupported mesh wire schema {schema}");
    }

    let now = now_ms();
    if let Err(e) = validate_handshake_timestamp(client_ts_ms, now) {
        let _ = send_wire_frame(
            ws,
            &MeshWireFrame::Error {
                code: 403,
                reason: "handshake_timestamp_skew".to_string(),
            },
        );
        return Err(e);
    }

    let Some(peer_cfg) = cfg.peers.get(&device_id) else {
        let _ = send_wire_frame(
            ws,
            &MeshWireFrame::Error {
                code: 403,
                reason: "unknown_peer".to_string(),
            },
        );
        bail!("unknown inbound mesh peer `{device_id}`");
    };
    if !peer_cfg.allow_inbound {
        let _ = send_wire_frame(
            ws,
            &MeshWireFrame::Error {
                code: 403,
                reason: "inbound_denied".to_string(),
            },
        );
        bail!("inbound denied for peer `{device_id}`");
    }
    if let Err(e) = verify_inbound_peer_zone(&device_id, peer_cfg, hello_zone.as_deref()) {
        let _ = send_wire_frame(
            ws,
            &MeshWireFrame::Error {
                code: 403,
                reason: "zone_mismatch".to_string(),
            },
        );
        return Err(e);
    }

    let store = default_psk_store(&rt.state_dir, cfg.mesh.effective_psk_service());
    let psk = match load_peer_psk(store.as_ref(), &device_id, peer_cfg) {
        Ok(p) => p,
        Err(_) => {
            let _ = send_wire_frame(
                ws,
                &MeshWireFrame::Error {
                    code: 403,
                    reason: "psk_not_configured".to_string(),
                },
            );
            bail!("no PSK configured for peer `{device_id}`");
        }
    };

    let server_device_id = cfg.mesh.effective_device_id();
    let server_nonce = generate_random_hex(HANDSHAKE_NONCE_BYTES)?;
    let server_ts_ms = now_ms();
    let effective_zone = peer_cfg.zone.clone().or(hello_zone);

    send_wire_frame(
        ws,
        &MeshWireFrame::Challenge {
            device_id: server_device_id.clone(),
            instance_id: cfg.mesh.effective_instance_id().to_string(),
            role: cfg.mesh.role,
            zone: effective_zone.clone(),
            server_nonce: server_nonce.clone(),
            ts_ms: server_ts_ms,
        },
    )?;

    let auth = read_wire_frame(ws)?;
    let MeshWireFrame::Auth { client_mac } = auth else {
        let _ = send_wire_frame(
            ws,
            &MeshWireFrame::Error {
                code: 403,
                reason: "expected_auth".to_string(),
            },
        );
        bail!("expected auth frame");
    };

    if !verify_handshake_mac(
        &psk,
        "c2s",
        &device_id,
        &server_device_id,
        effective_zone.as_deref(),
        &client_nonce,
        &server_nonce,
        client_ts_ms,
        server_ts_ms,
        &client_mac,
    ) {
        let _ = send_wire_frame(
            ws,
            &MeshWireFrame::Error {
                code: 403,
                reason: "invalid_mac".to_string(),
            },
        );
        bail!("client MAC verification failed for `{device_id}`");
    }

    let server_mac = compute_handshake_mac(
        &psk,
        "s2c",
        &server_device_id,
        &device_id,
        effective_zone.as_deref(),
        &server_nonce,
        &client_nonce,
        server_ts_ms,
        client_ts_ms,
    );

    let local_telemetry = rt.cached_local_telemetry(cfg);
    send_wire_frame(
        ws,
        &MeshWireFrame::AuthOk {
            server_mac,
            server_device_id,
            server_zone: effective_zone.clone(),
            telemetry: Some(local_telemetry),
        },
    )?;

    Ok((
        device_id,
        effective_zone,
        node_state,
        remote_role,
        peer_telemetry,
    ))
}

// ============================================================================
// Intra-Zone Router-to-Router Backbone Worker (`role = "router"`)
// ============================================================================

fn run_router_backbone_worker(
    rt: Arc<MeshRuntime>,
    gen_stop: Arc<AtomicBool>,
    peer_name: String,
    peer_zone: Option<String>,
) {
    let mut backoff_secs = 1u64;

    // Deterministic startup stagger for the lexicographically larger device_id so the
    // canonical initiator establishes the single backbone link cleanly without collision.
    let initial_local_id = rt.load_cfg().mesh.effective_device_id();
    if !should_prefer_outbound_router_link(&initial_local_id, &peer_name) {
        sleep_interruptible(&rt.stop, &gen_stop, ROUTER_COALESCE_STAGGER);
    }

    while !rt.stop.load(Ordering::Relaxed) && !gen_stop.load(Ordering::Relaxed) {
        // If an active link (inbound or outbound) is already healthy, stay quiet without dual-dialing.
        if rt.has_active_link(&peer_name) {
            backoff_secs = 1;
            sleep_interruptible(&rt.stop, &gen_stop, Duration::from_millis(150));
            continue;
        }

        let cfg = rt.load_cfg();
        let Some(peer_cfg) = cfg.peers.get(&peer_name).cloned() else {
            sleep_interruptible(&rt.stop, &gen_stop, Duration::from_secs(5));
            continue;
        };
        if !peer_cfg.allow_outbound || peer_cfg.ws_url.is_none() {
            sleep_interruptible(&rt.stop, &gen_stop, Duration::from_secs(5));
            continue;
        }
        let target_zone = peer_cfg.zone.clone().or_else(|| peer_zone.clone());

        match dial_and_auth_peer(&rt, &cfg, &peer_name, &peer_cfg, target_zone.clone()) {
            Ok((ws, remote_role, peer_telemetry)) => {
                backoff_secs = 1;
                let exit = run_authenticated_ws_loop(
                    Arc::clone(&rt),
                    Arc::clone(&gen_stop),
                    ws,
                    peer_name.clone(),
                    target_zone,
                    remote_role,
                    NodeReadiness::Ready,
                    peer_telemetry,
                    false,
                );
                if exit == WsLoopExit::Coalesced || rt.has_active_link(&peer_name) {
                    sleep_interruptible(&rt.stop, &gen_stop, Duration::from_millis(250));
                } else {
                    sleep_interruptible(&rt.stop, &gen_stop, Duration::from_secs(1));
                }
            }
            Err(e) => {
                if !rt.has_active_link(&peer_name) {
                    rt.update_peer_status(
                        &peer_name,
                        target_zone,
                        PeerLinkState::WsReconnecting,
                        NodeReadiness::Ready,
                        None,
                        Some(e.to_string()),
                    );
                }
                let wait = Duration::from_secs(backoff_secs);
                backoff_secs = (backoff_secs * 2).min(15);
                sleep_interruptible(&rt.stop, &gen_stop, wait);
            }
        }
    }
}

// ============================================================================
// Multi-Zone Outbound Supervisor (SED / Multi-Homed Controller — 0 Inbound Ports)
// ============================================================================

fn run_zone_outbound_supervisor(
    rt: Arc<MeshRuntime>,
    gen_stop: Arc<AtomicBool>,
    zone_name: String,
    hubs: Vec<String>,
    allow_failover: bool,
) {
    let mut hub_idx = 0usize;
    let mut backoff_secs = 1u64;

    while !rt.stop.load(Ordering::Relaxed) && !gen_stop.load(Ordering::Relaxed) {
        let peer_name = hubs[hub_idx].clone();
        let cfg = rt.load_cfg();
        let Some(peer_cfg) = cfg.peers.get(&peer_name).cloned() else {
            sleep_interruptible(&rt.stop, &gen_stop, Duration::from_secs(5));
            continue;
        };

        let explicit_zone = peer_cfg.zone.clone().or_else(|| {
            if zone_name.starts_with("peer:") {
                None
            } else {
                Some(zone_name.clone())
            }
        });

        match dial_and_auth_peer(&rt, &cfg, &peer_name, &peer_cfg, explicit_zone.clone()) {
            Ok((ws, remote_role, peer_telemetry)) => {
                backoff_secs = 1;
                // Mark idle non-primary backup hubs in this same zone as `Standby` instead of `WsReconnecting`.
                for other_hub in &hubs {
                    if other_hub != &peer_name {
                        let other_zone = cfg
                            .peers
                            .get(other_hub)
                            .and_then(|p| p.zone.clone())
                            .or_else(|| explicit_zone.clone());
                        rt.mark_peer_standby(other_hub, other_zone);
                    }
                }
                let _ = run_authenticated_ws_loop(
                    Arc::clone(&rt),
                    Arc::clone(&gen_stop),
                    ws,
                    peer_name.clone(),
                    explicit_zone,
                    remote_role,
                    NodeReadiness::Ready,
                    peer_telemetry,
                    false,
                );
                // Fast intra-zone failover (<2s) to standby hub when active hub drops.
                if allow_failover && hubs.len() > 1 {
                    hub_idx = (hub_idx + 1) % hubs.len();
                    sleep_interruptible(&rt.stop, &gen_stop, INTRA_ZONE_FAILOVER_FAST_DELAY);
                } else {
                    sleep_interruptible(&rt.stop, &gen_stop, Duration::from_secs(1));
                }
            }
            Err(e) => {
                rt.update_peer_status(
                    &peer_name,
                    explicit_zone,
                    PeerLinkState::WsReconnecting,
                    NodeReadiness::Ready,
                    None,
                    Some(e.to_string()),
                );
                if allow_failover && hubs.len() > 1 {
                    hub_idx = (hub_idx + 1) % hubs.len();
                    let delay = if hub_idx == 0 {
                        INTRA_ZONE_FAILOVER_DELAY
                    } else {
                        INTRA_ZONE_FAILOVER_FAST_DELAY
                    };
                    sleep_interruptible(&rt.stop, &gen_stop, delay);
                } else {
                    let wait = Duration::from_secs(backoff_secs);
                    backoff_secs = (backoff_secs * 2).min(15);
                    sleep_interruptible(&rt.stop, &gen_stop, wait);
                }
            }
        }
    }
}

fn dial_and_auth_peer(
    rt: &MeshRuntime,
    cfg: &Config,
    peer_name: &str,
    peer_cfg: &PeerConfig,
    zone: Option<String>,
) -> Result<(WebSocket<TcpStream>, MeshRole, Option<PeerTelemetry>)> {
    let raw_url = peer_cfg
        .ws_url
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("peer `{peer_name}` has no ws_url"))?;
    let ws_url = validate_ws_url(raw_url)?;
    let store = default_psk_store(&rt.state_dir, cfg.mesh.effective_psk_service());
    let psk = load_peer_psk(store.as_ref(), peer_name, peer_cfg)
        .map_err(|e| anyhow::anyhow!("load PSK for `{peer_name}`: {e}"))?;

    let (host, port) = parse_ws_host_port(&ws_url)?;
    let addr = resolve_socket_addr(&host, port)?;
    let stream = TcpStream::connect_timeout(&addr, WS_CONNECT_TIMEOUT)
        .with_context(|| format!("connect WS TCP {ws_url}"))?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(WS_HANDSHAKE_TIMEOUT))?;
    stream.set_write_timeout(Some(WS_HANDSHAKE_TIMEOUT))?;

    let (mut ws, _resp) = client_with_config(ws_url.as_str(), stream, Some(ws_config()))
        .with_context(|| format!("WebSocket upgrade failed for {ws_url}"))?;

    let local_device_id = cfg.mesh.effective_device_id();
    let client_nonce = generate_random_hex(HANDSHAKE_NONCE_BYTES)?;
    let client_ts_ms = now_ms();
    let local_telemetry = rt.cached_local_telemetry(cfg);

    // Zero cross-zone leakage: `Hello` ONLY includes this zone's identifier!
    send_wire_frame(
        &mut ws,
        &MeshWireFrame::Hello {
            schema: MESH_WIRE_SCHEMA,
            device_id: local_device_id.clone(),
            instance_id: cfg.mesh.effective_instance_id().to_string(),
            role: cfg.mesh.role,
            zone: zone.clone(),
            node_state: rt.current_local_state(),
            client_nonce: client_nonce.clone(),
            ts_ms: client_ts_ms,
            telemetry: Some(local_telemetry),
        },
    )?;

    let challenge = read_wire_frame(&mut ws)?;
    let MeshWireFrame::Challenge {
        device_id: server_device_id,
        role: server_role,
        zone: server_zone,
        server_nonce,
        ts_ms: server_ts_ms,
        ..
    } = challenge
    else {
        bail!("expected challenge from `{peer_name}`, got {challenge:?}");
    };

    if server_device_id != peer_name {
        bail!(
            "peer identity mismatch: expected `{peer_name}`, server claimed `{server_device_id}`"
        );
    }
    validate_handshake_timestamp(server_ts_ms, now_ms())?;
    let effective_zone = zone.or(server_zone);

    let client_mac = compute_handshake_mac(
        &psk,
        "c2s",
        &local_device_id,
        &server_device_id,
        effective_zone.as_deref(),
        &client_nonce,
        &server_nonce,
        client_ts_ms,
        server_ts_ms,
    );
    send_wire_frame(&mut ws, &MeshWireFrame::Auth { client_mac })?;

    let auth_ok = read_wire_frame(&mut ws)?;
    let MeshWireFrame::AuthOk {
        server_mac,
        telemetry: server_telemetry,
        ..
    } = auth_ok
    else {
        bail!("mutual auth rejected by `{peer_name}`: {auth_ok:?}");
    };

    if !verify_handshake_mac(
        &psk,
        "s2c",
        &server_device_id,
        &local_device_id,
        effective_zone.as_deref(),
        &server_nonce,
        &client_nonce,
        server_ts_ms,
        client_ts_ms,
        &server_mac,
    ) {
        bail!("server mutual HMAC verification failed for `{peer_name}`");
    }

    Ok((ws, server_role, server_telemetry))
}

// ============================================================================
// Symmetric Full-Duplex WS Loop (Dual-Clock Wake Probe + Outbox Flush + Gossip)
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn run_authenticated_ws_loop(
    rt: Arc<MeshRuntime>,
    gen_stop: Arc<AtomicBool>,
    mut ws: WebSocket<TcpStream>,
    peer_name: String,
    peer_zone: Option<String>,
    remote_role: MeshRole,
    initial_peer_state: NodeReadiness,
    initial_peer_telemetry: Option<PeerTelemetry>,
    is_inbound: bool,
) -> WsLoopExit {
    let _ = ws
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(WS_IO_POLL_MS)));
    let _ = ws.get_ref().set_write_timeout(Some(Duration::from_secs(5)));

    let (op_tx, op_rx) = mpsc::sync_channel::<OutboundOp>(128);
    let gen = match rt.register_link(
        &peer_name,
        peer_zone.clone(),
        remote_role,
        is_inbound,
        initial_peer_state,
        initial_peer_telemetry,
        op_tx.clone(),
    ) {
        LinkRegisterOutcome::Registered(gen) => gen,
        LinkRegisterOutcome::CoalescedDuplicate => {
            let _ = send_wire_frame(
                &mut ws,
                &MeshWireFrame::Error {
                    code: 409,
                    reason: "duplicate_router_link_coalesced".to_string(),
                },
            );
            let _ = ws.close(None);
            return WsLoopExit::Coalesced;
        }
    };

    let mut peer_state = initial_peer_state;
    let mut next_ping_seq: u64 = 1;
    let mut pending_acks: HashMap<String, (Instant, PendingAckTarget)> = HashMap::new();
    let mut pending_pings: HashMap<u64, (Instant, Option<mpsc::SyncSender<LocalMeshResponse>>)> =
        HashMap::new();
    let mut pending_sessions: HashMap<String, (Instant, PendingSessionsTarget)> = HashMap::new();

    let cfg0 = rt.load_cfg();
    let is_local_router = cfg0.mesh.role == MeshRole::Router;
    let heartbeat_every = Duration::from_secs(cfg0.mesh.effective_ws_heartbeat_secs());
    let wake_ping_timeout = Duration::from_secs(cfg0.mesh.effective_ws_wake_ping_timeout_secs());
    let route_advert_every = Duration::from_secs(ROUTE_ADVERT_INTERVAL_SECS);
    let mut last_ping_sent = Instant::now();
    let mut last_route_advert_sent = Instant::now();
    let mut missed_keepalives: u32 = 0;
    let mut wake_probe_deadline: Option<Instant> = None;

    // Dual-clock baseline for macOS lid-sleep wake jump detection.
    let mut last_mono = Instant::now();
    let mut last_wall = wall_ms();

    // Seed initial RTT sample immediately so runtime status & sparklines are populated right away.
    let _ = op_tx.try_send(OutboundOp::Ping {
        reason: "init".to_string(),
        reply_tx: None,
    });

    // Immediately flush any buffered outbox items if peer is Ready.
    if peer_state == NodeReadiness::Ready {
        let _ = op_tx.try_send(OutboundOp::FlushOutbox { reply_tx: None });
    }

    let mut disconnect_reason: Option<String> = None;
    let mut coalesced_exit = false;

    while !rt.stop.load(Ordering::Relaxed) && !gen_stop.load(Ordering::Relaxed) {
        let mono_now = Instant::now();
        let wall_now = wall_ms();
        let mono_delta_ms = mono_now.duration_since(last_mono).as_millis() as i64;
        let wall_delta_ms = wall_now.saturating_sub(last_wall);
        last_mono = mono_now;
        last_wall = wall_now;

        // Dual-clock sleep jump (>15s): fire immediate 5s PING(wake) to nuke half-open TCP zombies!
        if wall_delta_ms - mono_delta_ms > SLEEP_JUMP_THRESHOLD_MS && wake_probe_deadline.is_none()
        {
            let seq = next_ping_seq;
            next_ping_seq += 1;
            let local_telemetry = rt.cached_local_telemetry(&rt.load_cfg());
            let frame = MeshWireFrame::Ping {
                seq,
                ts_ms: now_ms(),
                reason: "sleep_jump_wake".to_string(),
                telemetry: Some(local_telemetry),
            };
            if send_wire_frame(&mut ws, &frame).is_err() {
                disconnect_reason = Some("wake_probe_write_failed".to_string());
                break;
            }
            pending_pings.insert(seq, (mono_now, None));
            wake_probe_deadline = Some(mono_now + wake_ping_timeout);
            last_ping_sent = mono_now;
        }

        if let Some(deadline) = wake_probe_deadline {
            if mono_now >= deadline {
                disconnect_reason = Some("wake_ping_timeout_half_open".to_string());
                break;
            }
        }

        // Expire any timed-out pending ACKs/Pings.
        pending_acks.retain(|msg_id, (sent_at, target)| {
            if mono_now.duration_since(*sent_at) >= WS_RPC_ACK_TIMEOUT {
                match target {
                    PendingAckTarget::Local { reply_tx, .. } => {
                        if let Some(tx) = reply_tx.take() {
                            let _ = tx.try_send(LocalMeshResponse::NotConnected {
                                reason: "ws_ack_timeout".to_string(),
                            });
                        }
                    }
                    PendingAckTarget::Relay { ack_tx } => {
                        let _ = ack_tx.try_send(OutboundOp::SendAck(MeshWireFrame::EnvelopeAck {
                            msg_id: msg_id.clone(),
                            status: WireAckStatus::Rejected,
                            code: 504,
                            reason: Some("relay_ack_timeout".to_string()),
                            remote_slot_id: None,
                            delivery_status: None,
                        }));
                    }
                }
                false
            } else {
                true
            }
        });
        pending_pings.retain(|_, (sent_at, reply_tx)| {
            if mono_now.duration_since(*sent_at) >= WS_RPC_ACK_TIMEOUT {
                if let Some(tx) = reply_tx.take() {
                    let _ = tx.try_send(LocalMeshResponse::NotConnected {
                        reason: "ws_ping_timeout".to_string(),
                    });
                }
                false
            } else {
                true
            }
        });
        pending_sessions.retain(|req_id, (sent_at, target)| {
            let limit = match target {
                PendingSessionsTarget::Relay { .. } => WS_SESSIONS_RELAY_TIMEOUT,
                PendingSessionsTarget::Local { .. } => WS_SESSIONS_LOCAL_TIMEOUT,
            };
            if mono_now.duration_since(*sent_at) >= limit {
                match target {
                    PendingSessionsTarget::Local {
                        reply_tx,
                        target_peer,
                        ..
                    } => {
                        let _ = reply_tx.try_send(LocalMeshResponse::NotConnected {
                            reason: format!("ws_list_sessions_timeout for `{target_peer}`"),
                        });
                    }
                    PendingSessionsTarget::Relay { resp_tx } => {
                        let local_device = rt.load_cfg().mesh.effective_device_id();
                        let _ = resp_tx.try_send(OutboundOp::SendListSessionsResp(
                            MeshWireFrame::ListSessionsResp {
                                request_id: req_id.clone(),
                                from_device: local_device,
                                ok: false,
                                sessions: Vec::new(),
                                error: Some("relay_list_sessions_timeout".to_string()),
                            },
                        ));
                    }
                }
                false
            } else {
                true
            }
        });

        // Drain outbound commands queued by local UDS callers, relay forwarders, or supervisor hooks.
        let mut write_failed = false;
        let mut requested_shutdown = false;
        while let Ok(op) = op_rx.try_recv() {
            match op {
                OutboundOp::SendEnvelope {
                    envelope,
                    hop_count,
                    via,
                    origin_mac,
                    target,
                } => {
                    if matches!(
                        peer_state,
                        NodeReadiness::Sleeping | NodeReadiness::Restoring
                    ) && envelope.to_device == peer_name
                    {
                        let resp = rt.buffer_for_sleeping_peer(&peer_name, &envelope, peer_state);
                        match target {
                            PendingAckTarget::Local { reply_tx, .. } => {
                                if let Some(tx) = reply_tx {
                                    let _ = tx.try_send(resp);
                                }
                            }
                            PendingAckTarget::Relay { ack_tx } => {
                                let ack = local_resp_to_wire_ack(&envelope.msg_id, resp);
                                let _ = ack_tx.try_send(OutboundOp::SendAck(ack));
                            }
                        }
                        continue;
                    }
                    let msg_id = envelope.msg_id.clone();
                    if send_wire_frame(
                        &mut ws,
                        &MeshWireFrame::SendEnvelope {
                            envelope,
                            hop_count,
                            via,
                            origin_mac,
                        },
                    )
                    .is_err()
                    {
                        match target {
                            PendingAckTarget::Local { reply_tx, .. } => {
                                if let Some(tx) = reply_tx {
                                    let _ = tx.try_send(LocalMeshResponse::NotConnected {
                                        reason: "ws_write_failed".to_string(),
                                    });
                                }
                            }
                            PendingAckTarget::Relay { ack_tx } => {
                                let _ = ack_tx.try_send(OutboundOp::SendAck(
                                    MeshWireFrame::EnvelopeAck {
                                        msg_id,
                                        status: WireAckStatus::Rejected,
                                        code: 502,
                                        reason: Some("relay_ws_write_failed".to_string()),
                                        remote_slot_id: None,
                                        delivery_status: None,
                                    },
                                ));
                            }
                        }
                        write_failed = true;
                        break;
                    }
                    pending_acks.insert(msg_id, (Instant::now(), target));
                }
                OutboundOp::SendAck(ack_frame) => {
                    if send_wire_frame(&mut ws, &ack_frame).is_err() {
                        write_failed = true;
                        break;
                    }
                }
                OutboundOp::ListSessionsReq {
                    request_id,
                    target_device,
                    include_all,
                    hop_count,
                    via,
                    target,
                } => {
                    if send_wire_frame(
                        &mut ws,
                        &MeshWireFrame::ListSessionsReq {
                            request_id: request_id.clone(),
                            target_device,
                            include_all,
                            hop_count,
                            via,
                        },
                    )
                    .is_err()
                    {
                        match target {
                            PendingSessionsTarget::Local { reply_tx, .. } => {
                                let _ = reply_tx.try_send(LocalMeshResponse::NotConnected {
                                    reason: "ws_write_failed".to_string(),
                                });
                            }
                            PendingSessionsTarget::Relay { resp_tx } => {
                                let local_device = rt.load_cfg().mesh.effective_device_id();
                                let _ = resp_tx.try_send(OutboundOp::SendListSessionsResp(
                                    MeshWireFrame::ListSessionsResp {
                                        request_id,
                                        from_device: local_device,
                                        ok: false,
                                        sessions: Vec::new(),
                                        error: Some("relay_ws_write_failed".to_string()),
                                    },
                                ));
                            }
                        }
                        write_failed = true;
                        break;
                    }
                    pending_sessions.insert(request_id, (Instant::now(), target));
                }
                OutboundOp::SendListSessionsResp(resp_frame) => {
                    if send_wire_frame(&mut ws, &resp_frame).is_err() {
                        write_failed = true;
                        break;
                    }
                }
                OutboundOp::SendRouteAdvert => {
                    if is_local_router {
                        let advert =
                            rt.build_route_advert_for_peer(&peer_name, peer_zone.as_deref());
                        if send_wire_frame(&mut ws, &advert).is_err() {
                            write_failed = true;
                            break;
                        }
                        last_route_advert_sent = Instant::now();
                    }
                }
                OutboundOp::Ping { reason, reply_tx } => {
                    let seq = next_ping_seq;
                    next_ping_seq += 1;
                    let is_wake = reason == "wake";
                    let local_telemetry = rt.cached_local_telemetry(&rt.load_cfg());
                    if send_wire_frame(
                        &mut ws,
                        &MeshWireFrame::Ping {
                            seq,
                            ts_ms: now_ms(),
                            reason,
                            telemetry: Some(local_telemetry),
                        },
                    )
                    .is_err()
                    {
                        if let Some(tx) = reply_tx {
                            let _ = tx.try_send(LocalMeshResponse::NotConnected {
                                reason: "ws_ping_write_failed".to_string(),
                            });
                        }
                        write_failed = true;
                        break;
                    }
                    pending_pings.insert(seq, (Instant::now(), reply_tx));
                    if is_wake {
                        wake_probe_deadline = Some(Instant::now() + wake_ping_timeout);
                    }
                    last_ping_sent = Instant::now();
                }
                OutboundOp::WillSleep {
                    est_ttl_secs,
                    reason,
                } => {
                    let _ = send_wire_frame(
                        &mut ws,
                        &MeshWireFrame::WillSleep {
                            est_ttl_secs,
                            reason,
                        },
                    );
                }
                OutboundOp::WakeReady { node_state } => {
                    if send_wire_frame(&mut ws, &MeshWireFrame::WakeReady { node_state }).is_err() {
                        write_failed = true;
                        break;
                    }
                }
                OutboundOp::FlushOutbox { reply_tx } => {
                    if peer_state != NodeReadiness::Ready {
                        let depth = outbox_list(&rt.state_dir, &peer_name, now_ms())
                            .map(|v| v.len())
                            .unwrap_or(0);
                        if let Some(tx) = reply_tx {
                            let _ = tx.try_send(LocalMeshResponse::Flushed {
                                delivered: 0,
                                buffered: depth,
                            });
                        }
                        continue;
                    }
                    let cfg_flush = rt.load_cfg();
                    let local_device = cfg_flush.mesh.effective_device_id();
                    let envelopes = outbox_export_for_device(&rt.state_dir, &peer_name, now_ms())
                        .unwrap_or_default();
                    let mut pushed = 0usize;
                    for env in envelopes {
                        let msg_id = env.msg_id.clone();
                        if pending_acks.contains_key(&msg_id) {
                            continue;
                        }
                        let (hop_count, via, origin_mac) = if env.from_device == local_device {
                            let mac =
                                rt.compute_origin_mac_for_target(&cfg_flush, &env.to_device, &env);
                            (0u8, Vec::new(), mac)
                        } else {
                            // Buffered relayed envelope (parent-hub sleep outbox for an intra-zone SED).
                            (1u8, vec![local_device.clone()], None)
                        };
                        if send_wire_frame(
                            &mut ws,
                            &MeshWireFrame::SendEnvelope {
                                envelope: env,
                                hop_count,
                                via,
                                origin_mac,
                            },
                        )
                        .is_err()
                        {
                            write_failed = true;
                            break;
                        }
                        pending_acks.insert(
                            msg_id,
                            (
                                Instant::now(),
                                PendingAckTarget::Local {
                                    reply_tx: None,
                                    from_outbox: true,
                                },
                            ),
                        );
                        pushed += 1;
                    }
                    if let Some(tx) = reply_tx {
                        let _ = tx.try_send(LocalMeshResponse::Flushed {
                            delivered: pushed,
                            buffered: 0,
                        });
                    }
                    if write_failed {
                        break;
                    }
                }
                OutboundOp::Shutdown { reason } => {
                    if reason.contains("coalesced") {
                        coalesced_exit = true;
                    }
                    disconnect_reason = Some(reason);
                    requested_shutdown = true;
                    break;
                }
            }
        }
        if requested_shutdown {
            break;
        }
        if write_failed {
            disconnect_reason = Some("ws_write_error".to_string());
            break;
        }

        // Periodic intra-zone `ROUTE_ADVERT` gossip every 30s on Routers.
        if is_local_router && mono_now.duration_since(last_route_advert_sent) >= route_advert_every
        {
            let advert = rt.build_route_advert_for_peer(&peer_name, peer_zone.as_deref());
            if send_wire_frame(&mut ws, &advert).is_err() {
                disconnect_reason = Some("route_advert_write_failed".to_string());
                break;
            }
            last_route_advert_sent = mono_now;
        }

        // Periodic keepalive PING.
        if mono_now.duration_since(last_ping_sent) >= heartbeat_every {
            if missed_keepalives >= MAX_MISSED_KEEPALIVES {
                disconnect_reason = Some("keepalive_timeout".to_string());
                break;
            }
            let seq = next_ping_seq;
            next_ping_seq += 1;
            let local_telemetry = rt.cached_local_telemetry(&rt.load_cfg());
            if send_wire_frame(
                &mut ws,
                &MeshWireFrame::Ping {
                    seq,
                    ts_ms: now_ms(),
                    reason: "keepalive".to_string(),
                    telemetry: Some(local_telemetry),
                },
            )
            .is_err()
            {
                disconnect_reason = Some("keepalive_write_failed".to_string());
                break;
            }
            pending_pings.insert(seq, (mono_now, None));
            missed_keepalives += 1;
            last_ping_sent = mono_now;
        }

        // Non-blocking / 20ms-timed read of inbound WS frames.
        match ws.read() {
            Ok(Message::Text(txt)) => {
                if txt.len() > MAX_WIRE_FRAME_BYTES {
                    disconnect_reason = Some("frame_too_large".to_string());
                    break;
                }
                let Ok(frame) = serde_json::from_str::<MeshWireFrame>(&txt) else {
                    continue;
                };
                missed_keepalives = 0;
                match frame {
                    MeshWireFrame::Ping {
                        seq,
                        ts_ms,
                        telemetry,
                        ..
                    } => {
                        if let Some(t) = telemetry {
                            rt.update_peer_telemetry(&peer_name, t);
                        }
                        let local_telemetry = rt.cached_local_telemetry(&rt.load_cfg());
                        if send_wire_frame(
                            &mut ws,
                            &MeshWireFrame::Pong {
                                seq,
                                ts_ms,
                                telemetry: Some(local_telemetry),
                            },
                        )
                        .is_err()
                        {
                            disconnect_reason = Some("pong_write_failed".to_string());
                            break;
                        }
                    }
                    MeshWireFrame::Pong { seq, telemetry, .. } => {
                        wake_probe_deadline = None;
                        if let Some((sent_at, reply_tx)) = pending_pings.remove(&seq) {
                            let rtt = Instant::now().duration_since(sent_at).as_millis() as u64;
                            rt.update_peer_rtt_and_telemetry(&peer_name, rtt, telemetry);
                            if let Some(tx) = reply_tx {
                                let _ = tx.try_send(LocalMeshResponse::Pong {
                                    peer: peer_name.clone(),
                                    rtt_ms: rtt,
                                    zone: peer_zone.clone(),
                                    peer_state,
                                });
                            }
                        } else if let Some(t) = telemetry {
                            rt.update_peer_telemetry(&peer_name, t);
                        }
                    }
                    MeshWireFrame::WillSleep { .. } => {
                        peer_state = NodeReadiness::Sleeping;
                        rt.update_peer_node_state(&peer_name, NodeReadiness::Sleeping);
                    }
                    MeshWireFrame::WakeReady { node_state } => {
                        peer_state = node_state;
                        rt.update_peer_node_state(&peer_name, node_state);
                        if node_state == NodeReadiness::Ready {
                            let _ = op_tx.try_send(OutboundOp::FlushOutbox { reply_tx: None });
                        }
                    }
                    MeshWireFrame::RouteAdvert {
                        schema,
                        from_device,
                        zone,
                        routes,
                        ..
                    } => {
                        if schema == MESH_WIRE_SCHEMA && from_device == peer_name {
                            rt.apply_route_advert(
                                &peer_name,
                                peer_zone.as_deref(),
                                zone.as_deref(),
                                &routes,
                            );
                        }
                    }
                    MeshWireFrame::SendEnvelope {
                        envelope,
                        hop_count,
                        via,
                        origin_mac,
                    } => {
                        if let Some(ack) = handle_inbound_send_envelope(
                            &rt,
                            &peer_name,
                            peer_zone.as_deref(),
                            &envelope,
                            hop_count,
                            &via,
                            origin_mac.as_deref(),
                            &op_tx,
                        ) {
                            if send_wire_frame(&mut ws, &ack).is_err() {
                                disconnect_reason = Some("ack_write_failed".to_string());
                                break;
                            }
                        }
                    }
                    MeshWireFrame::EnvelopeAck {
                        msg_id,
                        status,
                        code,
                        reason,
                        remote_slot_id,
                        delivery_status,
                    } => {
                        if let Some((sent_at, target)) = pending_acks.remove(&msg_id) {
                            let rtt = Instant::now().duration_since(sent_at).as_millis() as u64;
                            rt.update_peer_rtt(&peer_name, rtt);
                            match target {
                                PendingAckTarget::Local {
                                    reply_tx,
                                    from_outbox,
                                } => {
                                    if from_outbox {
                                        // Only ACK-delete on Accepted / Duplicate / permanent poison-pill rejects (NEVER on 404 DeferredRestoring!).
                                        let should_delete = matches!(
                                            status,
                                            WireAckStatus::Accepted | WireAckStatus::Duplicate
                                        ) || (status
                                            == WireAckStatus::Rejected
                                            && matches!(code, 400 | 403 | 409 | 410));
                                        if should_delete {
                                            let _ = outbox_ack(
                                                &rt.state_dir,
                                                &peer_name,
                                                &[msg_id],
                                                now_ms(),
                                            );
                                            rt.persist_status();
                                        }
                                    }
                                    if let Some(tx) = reply_tx {
                                        let _ = tx.try_send(LocalMeshResponse::Delivered {
                                            status,
                                            code,
                                            reason,
                                            remote_slot_id,
                                            delivery_status,
                                            rtt_ms: rtt,
                                        });
                                    }
                                }
                                PendingAckTarget::Relay { ack_tx } => {
                                    let _ = ack_tx.try_send(OutboundOp::SendAck(
                                        MeshWireFrame::EnvelopeAck {
                                            msg_id,
                                            status,
                                            code,
                                            reason,
                                            remote_slot_id,
                                            delivery_status,
                                        },
                                    ));
                                }
                            }
                        }
                    }
                    MeshWireFrame::ListSessionsReq {
                        request_id,
                        target_device,
                        include_all,
                        hop_count,
                        via,
                    } => {
                        if let Some(resp_frame) = handle_inbound_list_sessions_req(
                            &rt,
                            &peer_name,
                            peer_zone.as_deref(),
                            &request_id,
                            &target_device,
                            include_all,
                            hop_count,
                            &via,
                            &op_tx,
                        ) {
                            if send_wire_frame(&mut ws, &resp_frame).is_err() {
                                disconnect_reason = Some("list_sessions_write_failed".to_string());
                                break;
                            }
                        }
                    }
                    MeshWireFrame::ListSessionsResp {
                        request_id,
                        from_device,
                        ok,
                        sessions,
                        error,
                    } => {
                        if let Some((sent_at, target)) = pending_sessions.remove(&request_id) {
                            let rtt = Instant::now().duration_since(sent_at).as_millis() as u64;
                            rt.update_peer_rtt(&peer_name, rtt);
                            let clean_sessions = sanitize_remote_sessions(sessions);
                            match target {
                                PendingSessionsTarget::Local {
                                    reply_tx,
                                    target_peer,
                                    zone,
                                    hop_count,
                                    via_hub,
                                } => {
                                    if ok {
                                        let _ = reply_tx.try_send(LocalMeshResponse::Sessions {
                                            peer: target_peer,
                                            zone,
                                            rtt_ms: rtt,
                                            hop_count,
                                            via_hub,
                                            sessions: clean_sessions,
                                        });
                                    } else {
                                        let _ =
                                            reply_tx.try_send(LocalMeshResponse::NotConnected {
                                                reason: error.unwrap_or_else(|| {
                                                    format!(
                                                    "remote list_sessions failed on `{from_device}`"
                                                )
                                                }),
                                            });
                                    }
                                }
                                PendingSessionsTarget::Relay { resp_tx } => {
                                    let _ = resp_tx.try_send(OutboundOp::SendListSessionsResp(
                                        MeshWireFrame::ListSessionsResp {
                                            request_id,
                                            from_device,
                                            ok,
                                            sessions: clean_sessions,
                                            error,
                                        },
                                    ));
                                }
                            }
                        }
                    }
                    MeshWireFrame::Error { code: 409, reason } if reason.contains("coalesced") => {
                        coalesced_exit = true;
                        disconnect_reason = Some(reason);
                        break;
                    }
                    MeshWireFrame::Error { .. }
                    | MeshWireFrame::Hello { .. }
                    | MeshWireFrame::Challenge { .. }
                    | MeshWireFrame::Auth { .. }
                    | MeshWireFrame::AuthOk { .. } => {}
                }
            }
            Ok(Message::Ping(payload)) => {
                let _ = ws.send(Message::Pong(payload));
            }
            Ok(Message::Pong(_)) => {
                missed_keepalives = 0;
                wake_probe_deadline = None;
            }
            Ok(Message::Close(_)) => {
                disconnect_reason = Some("peer_closed".to_string());
                break;
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(ref e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                // Normal poll wakeup.
            }
            Err(e) => {
                disconnect_reason = Some(format!("ws_read_error: {e}"));
                break;
            }
        }
    }

    // Fail any in-flight RPC/relay callers immediately so they can recover or fall back.
    for (msg_id, (_, target)) in pending_acks.drain() {
        let reason = disconnect_reason
            .clone()
            .unwrap_or_else(|| "ws_disconnected".to_string());
        match target {
            PendingAckTarget::Local { reply_tx, .. } => {
                if let Some(tx) = reply_tx {
                    let _ = tx.try_send(LocalMeshResponse::NotConnected { reason });
                }
            }
            PendingAckTarget::Relay { ack_tx } => {
                let _ = ack_tx.try_send(OutboundOp::SendAck(MeshWireFrame::EnvelopeAck {
                    msg_id,
                    status: WireAckStatus::Rejected,
                    code: 503,
                    reason: Some(format!("relay_link_disconnected:{reason}")),
                    remote_slot_id: None,
                    delivery_status: None,
                }));
            }
        }
    }
    for (_, (_, reply_tx)) in pending_pings.drain() {
        if let Some(tx) = reply_tx {
            let _ = tx.try_send(LocalMeshResponse::NotConnected {
                reason: disconnect_reason
                    .clone()
                    .unwrap_or_else(|| "ws_disconnected".to_string()),
            });
        }
    }
    for (req_id, (_, target)) in pending_sessions.drain() {
        let reason = disconnect_reason
            .clone()
            .unwrap_or_else(|| "ws_disconnected".to_string());
        match target {
            PendingSessionsTarget::Local { reply_tx, .. } => {
                let _ = reply_tx.try_send(LocalMeshResponse::NotConnected { reason });
            }
            PendingSessionsTarget::Relay { resp_tx } => {
                let local_device = rt.load_cfg().mesh.effective_device_id();
                let _ = resp_tx.try_send(OutboundOp::SendListSessionsResp(
                    MeshWireFrame::ListSessionsResp {
                        request_id: req_id,
                        from_device: local_device,
                        ok: false,
                        sessions: Vec::new(),
                        error: Some(format!("relay_link_disconnected:{reason}")),
                    },
                ));
            }
        }
    }

    let _ = ws.close(None);
    let next_state = if is_inbound {
        PeerLinkState::SshOnly
    } else {
        PeerLinkState::WsReconnecting
    };
    rt.unregister_link(&peer_name, gen, next_state, disconnect_reason);
    if coalesced_exit {
        WsLoopExit::Coalesced
    } else {
        WsLoopExit::Disconnected
    }
}

fn local_resp_to_wire_ack(msg_id: &str, resp: LocalMeshResponse) -> MeshWireFrame {
    match resp {
        LocalMeshResponse::Delivered {
            status,
            code,
            reason,
            remote_slot_id,
            delivery_status,
            ..
        } => MeshWireFrame::EnvelopeAck {
            msg_id: msg_id.to_string(),
            status,
            code,
            reason,
            remote_slot_id,
            delivery_status,
        },
        LocalMeshResponse::Error { message } => MeshWireFrame::EnvelopeAck {
            msg_id: msg_id.to_string(),
            status: WireAckStatus::Rejected,
            code: 500,
            reason: Some(message),
            remote_slot_id: None,
            delivery_status: None,
        },
        _ => MeshWireFrame::EnvelopeAck {
            msg_id: msg_id.to_string(),
            status: WireAckStatus::Rejected,
            code: 503,
            reason: Some("relay_unavailable".to_string()),
            remote_slot_id: None,
            delivery_status: None,
        },
    }
}

fn list_sessions_err(
    request_id: &str,
    from_device: &str,
    error: impl Into<String>,
) -> MeshWireFrame {
    MeshWireFrame::ListSessionsResp {
        request_id: request_id.to_string(),
        from_device: from_device.to_string(),
        ok: false,
        sessions: Vec::new(),
        error: Some(error.into()),
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_inbound_list_sessions_req(
    rt: &MeshRuntime,
    authenticated_peer: &str,
    peer_zone: Option<&str>,
    request_id: &str,
    target_device: &str,
    include_all: bool,
    hop_count: u8,
    via: &[String],
    reply_op_tx: &mpsc::SyncSender<OutboundOp>,
) -> Option<MeshWireFrame> {
    let cfg = rt.load_cfg();
    let local_device = cfg.mesh.effective_device_id();

    if request_id.trim().is_empty()
        || request_id.len() > 128
        || request_id.chars().any(char::is_control)
        || validate_slug(target_device).is_err()
    {
        return Some(list_sessions_err(
            request_id,
            &local_device,
            "invalid_list_sessions_request",
        ));
    }

    // Validate hop chain integrity for both direct and multi-hop queries.
    if hop_count == 0 {
        if !via.is_empty() {
            return Some(list_sessions_err(
                request_id,
                &local_device,
                "invalid_via_chain",
            ));
        }
    } else {
        if hop_count > MAX_MESH_HOPS {
            return Some(list_sessions_err(
                request_id,
                &local_device,
                "hop_limit_exceeded",
            ));
        }
        if via.len() != hop_count as usize
            || via.last().map(String::as_str) != Some(authenticated_peer)
        {
            return Some(list_sessions_err(
                request_id,
                &local_device,
                "invalid_via_chain",
            ));
        }
        if via.iter().any(|h| h == &local_device) {
            return Some(list_sessions_err(
                request_id,
                &local_device,
                "loop_detected",
            ));
        }
    }

    // Case 1: Addressed to this local device -> collect strictly from registry.db + proc::is_alive.
    if target_device == local_device {
        let sessions = collect_local_sessions(&rt.state_dir, include_all);
        return Some(MeshWireFrame::ListSessionsResp {
            request_id: request_id.to_string(),
            from_device: local_device,
            ok: true,
            sessions,
            error: None,
        });
    }

    // Case 2: Multi-hop forwarding (Routers only, hop_count < MAX_MESH_HOPS, loop-free, strict same-zone).
    if cfg.mesh.role != MeshRole::Router {
        return Some(list_sessions_err(
            request_id,
            &local_device,
            "relay_not_supported_on_sed",
        ));
    }
    if hop_count >= MAX_MESH_HOPS {
        return Some(list_sessions_err(
            request_id,
            &local_device,
            "hop_limit_exceeded",
        ));
    }
    if via.iter().any(|h| h == &local_device) || authenticated_peer == local_device {
        return Some(list_sessions_err(
            request_id,
            &local_device,
            "loop_detected",
        ));
    }

    let ttl = Duration::from_secs(ROUTE_ENTRY_TTL_SECS);
    let (direct_link, learned_next_hop, target_zone) = {
        let links = rt.active_links.lock().unwrap();
        let routes = rt.learned_routes.lock().unwrap();

        let direct = links
            .get(target_device)
            .filter(|_| {
                target_device != authenticated_peer && !via.iter().any(|h| h == target_device)
            })
            .map(|l| (l.tx.clone(), l.zone.clone(), l.peer_state));

        let learned = routes
            .get(target_device)
            .filter(|r| r.updated_at.elapsed() < ttl && r.hop_count <= MAX_MESH_HOPS)
            .and_then(|r| {
                if r.via_hub == authenticated_peer || via.iter().any(|h| h == &r.via_hub) {
                    return None;
                }
                let next = links.get(&r.via_hub)?;
                Some((
                    r.via_hub.clone(),
                    next.tx.clone(),
                    next.zone.clone().or_else(|| r.zone.clone()),
                    r.node_state,
                ))
            });

        let t_zone = direct
            .as_ref()
            .and_then(|(_, z, _)| z.clone())
            .or_else(|| cfg.peers.get(target_device).and_then(|p| p.zone.clone()))
            .or_else(|| {
                routes
                    .get(target_device)
                    .filter(|r| r.updated_at.elapsed() < ttl)
                    .and_then(|r| r.zone.clone())
            });

        (direct, learned, t_zone)
    };

    // Strict same-zone isolation: NEVER forward cross-zone RPCs when allow_cross_zone_relay == false.
    if check_zone_isolation(&cfg, peer_zone, target_zone.as_deref()).is_err() {
        return Some(list_sessions_err(
            request_id,
            &local_device,
            "cross_zone_relay_denied",
        ));
    }

    let mut next_via = via.to_vec();
    next_via.push(local_device.clone());
    let next_hop_count = hop_count.saturating_add(1);

    // 2a. Target directly connected on this Router (same zone).
    if let Some((tx, link_zone, target_state)) = direct_link {
        if check_zone_isolation(&cfg, peer_zone, link_zone.as_deref()).is_err() {
            return Some(list_sessions_err(
                request_id,
                &local_device,
                "cross_zone_relay_denied",
            ));
        }
        if target_state == NodeReadiness::Sleeping {
            return Some(list_sessions_err(
                request_id,
                &local_device,
                "peer_sleeping",
            ));
        }
        if tx
            .try_send(OutboundOp::ListSessionsReq {
                request_id: request_id.to_string(),
                target_device: target_device.to_string(),
                include_all,
                hop_count: next_hop_count,
                via: next_via,
                target: PendingSessionsTarget::Relay {
                    resp_tx: reply_op_tx.clone(),
                },
            })
            .is_err()
        {
            return Some(list_sessions_err(
                request_id,
                &local_device,
                "relay_queue_full",
            ));
        }
        return None;
    }

    // 2b. Forward to next-hop intra-zone Router learned via `ROUTE_ADVERT`.
    if let Some((_next_hub, tx, next_zone, node_state)) = learned_next_hop {
        if check_zone_isolation(&cfg, peer_zone, next_zone.as_deref()).is_err() {
            return Some(list_sessions_err(
                request_id,
                &local_device,
                "cross_zone_relay_denied",
            ));
        }
        if node_state == NodeReadiness::Sleeping {
            return Some(list_sessions_err(
                request_id,
                &local_device,
                "peer_sleeping",
            ));
        }
        if tx
            .try_send(OutboundOp::ListSessionsReq {
                request_id: request_id.to_string(),
                target_device: target_device.to_string(),
                include_all,
                hop_count: next_hop_count,
                via: next_via,
                target: PendingSessionsTarget::Relay {
                    resp_tx: reply_op_tx.clone(),
                },
            })
            .is_err()
        {
            return Some(list_sessions_err(
                request_id,
                &local_device,
                "relay_queue_full",
            ));
        }
        return None;
    }

    Some(list_sessions_err(
        request_id,
        &local_device,
        "no_route_to_peer",
    ))
}

fn reject_ack(msg_id: &str, code: u16, reason: impl Into<String>) -> MeshWireFrame {
    MeshWireFrame::EnvelopeAck {
        msg_id: msg_id.to_string(),
        status: WireAckStatus::Rejected,
        code,
        reason: Some(reason.into()),
        remote_slot_id: None,
        delivery_status: None,
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_inbound_send_envelope(
    rt: &MeshRuntime,
    authenticated_peer: &str,
    peer_zone: Option<&str>,
    envelope: &MeshEnvelope,
    hop_count: u8,
    via: &[String],
    origin_mac: Option<&str>,
    reply_op_tx: &mpsc::SyncSender<OutboundOp>,
) -> Option<MeshWireFrame> {
    let cfg = rt.load_cfg();
    let now = now_ms();
    let local_device = cfg.mesh.effective_device_id();

    // Validate hop chain integrity for both local delivery and relay hops.
    if hop_count == 0 {
        if !via.is_empty() {
            return Some(reject_ack(&envelope.msg_id, 400, "invalid_via_chain"));
        }
        if envelope.from_device != authenticated_peer {
            return Some(reject_ack(&envelope.msg_id, 403, "peer_mismatch"));
        }
    } else {
        if hop_count > MAX_MESH_HOPS {
            return Some(reject_ack(&envelope.msg_id, 400, "hop_limit_exceeded"));
        }
        if via.len() != hop_count as usize
            || via.last().map(String::as_str) != Some(authenticated_peer)
        {
            return Some(reject_ack(&envelope.msg_id, 400, "invalid_via_chain"));
        }
        if via.iter().any(|h| h == &local_device) || envelope.from_device == local_device {
            return Some(reject_ack(&envelope.msg_id, 400, "loop_detected"));
        }
    }

    // ------------------------------------------------------------------
    // Case 1: Addressed to another device -> Loop-free intra-zone relay
    // ------------------------------------------------------------------
    if envelope.to_device != local_device {
        if cfg.mesh.role != MeshRole::Router {
            return Some(reject_ack(
                &envelope.msg_id,
                403,
                "relay_not_supported_on_sed",
            ));
        }

        if let Err((code, reason)) =
            validate_forward_hop(&local_device, &envelope.from_device, hop_count, via)
        {
            return Some(reject_ack(&envelope.msg_id, code, reason));
        }

        let ttl = Duration::from_secs(ROUTE_ENTRY_TTL_SECS);
        let target_device = envelope.to_device.as_str();

        // Resolve target's zone from active direct link, config, or learned intra-zone route.
        let (direct_link, learned_next_hop, target_zone) = {
            let links = rt.active_links.lock().unwrap();
            let routes = rt.learned_routes.lock().unwrap();

            let direct = links
                .get(target_device)
                .map(|l| (l.tx.clone(), l.zone.clone(), l.peer_state));

            let learned = routes
                .get(target_device)
                .filter(|r| r.updated_at.elapsed() < ttl && r.hop_count <= MAX_MESH_HOPS)
                .and_then(|r| {
                    if r.via_hub == authenticated_peer || via.iter().any(|h| h == &r.via_hub) {
                        return None;
                    }
                    let next = links.get(&r.via_hub)?;
                    Some((
                        r.via_hub.clone(),
                        next.tx.clone(),
                        next.zone.clone().or_else(|| r.zone.clone()),
                    ))
                });

            let t_zone = direct
                .as_ref()
                .and_then(|(_, z, _)| z.clone())
                .or_else(|| cfg.peers.get(target_device).and_then(|p| p.zone.clone()))
                .or_else(|| {
                    routes
                        .get(target_device)
                        .filter(|r| r.updated_at.elapsed() < ttl)
                        .and_then(|r| r.zone.clone())
                });

            (direct, learned, t_zone)
        };

        // 1. Strict zone isolation: reject cross-zone relay whenever allow_cross_zone_relay == false.
        if check_zone_isolation(&cfg, peer_zone, target_zone.as_deref()).is_err() {
            return Some(reject_ack(&envelope.msg_id, 403, "cross_zone_relay_denied"));
        }

        let mut next_via = via.to_vec();
        next_via.push(local_device.clone());
        let next_hop_count = hop_count.saturating_add(1);

        // 2a. Target is directly connected on this Router (same zone).
        if let Some((tx, link_zone, target_state)) = direct_link {
            if check_zone_isolation(&cfg, peer_zone, link_zone.as_deref()).is_err() {
                return Some(reject_ack(&envelope.msg_id, 403, "cross_zone_relay_denied"));
            }
            if matches!(
                target_state,
                NodeReadiness::Sleeping | NodeReadiness::Restoring
            ) {
                let resp = rt.buffer_for_sleeping_peer(target_device, envelope, target_state);
                return Some(local_resp_to_wire_ack(&envelope.msg_id, resp));
            }
            if tx
                .try_send(OutboundOp::SendEnvelope {
                    envelope: envelope.clone(),
                    hop_count: next_hop_count,
                    via: next_via,
                    origin_mac: origin_mac.map(ToString::to_string),
                    target: PendingAckTarget::Relay {
                        ack_tx: reply_op_tx.clone(),
                    },
                })
                .is_err()
            {
                return Some(reject_ack(&envelope.msg_id, 503, "relay_queue_full"));
            }
            return None;
        }

        // 2b. Target is a known Sleeping/Restoring SED in the same zone -> buffer in parent Outbox!
        let known_state = rt
            .known_peer_state
            .lock()
            .unwrap()
            .get(target_device)
            .copied();
        if cfg.peers.contains_key(target_device)
            && matches!(
                known_state,
                Some(NodeReadiness::Sleeping | NodeReadiness::Restoring)
            )
        {
            let resp = rt.buffer_for_sleeping_peer(
                target_device,
                envelope,
                known_state.unwrap_or(NodeReadiness::Sleeping),
            );
            return Some(local_resp_to_wire_ack(&envelope.msg_id, resp));
        }

        // 2c. Forward to next-hop intra-zone Router learned via `ROUTE_ADVERT` gossip.
        if let Some((_next_hub, tx, next_zone)) = learned_next_hop {
            if check_zone_isolation(&cfg, peer_zone, next_zone.as_deref()).is_err() {
                return Some(reject_ack(&envelope.msg_id, 403, "cross_zone_relay_denied"));
            }
            if tx
                .try_send(OutboundOp::SendEnvelope {
                    envelope: envelope.clone(),
                    hop_count: next_hop_count,
                    via: next_via,
                    origin_mac: origin_mac.map(ToString::to_string),
                    target: PendingAckTarget::Relay {
                        ack_tx: reply_op_tx.clone(),
                    },
                })
                .is_err()
            {
                return Some(reject_ack(&envelope.msg_id, 503, "relay_queue_full"));
            }
            return None;
        }

        return Some(reject_ack(&envelope.msg_id, 404, "no_route_to_peer"));
    }

    // ------------------------------------------------------------------
    // Case 2: Final destination (`envelope.to_device == local_device`)
    // ------------------------------------------------------------------
    if hop_count > 0 {
        if let Some(from_cfg) = cfg.peers.get(&envelope.from_device) {
            if check_zone_isolation(&cfg, peer_zone, from_cfg.zone.as_deref()).is_err() {
                return Some(reject_ack(&envelope.msg_id, 403, "cross_zone_relay_denied"));
            }
        }
    }

    // If `origin_mac` was attached and we hold a shared PSK with `from_device`, verify in constant time!
    if let Some(mac) = origin_mac {
        if let Some(from_cfg) = cfg.peers.get(&envelope.from_device) {
            let store = default_psk_store(&rt.state_dir, cfg.mesh.effective_psk_service());
            if let Ok(psk) = load_peer_psk(store.as_ref(), &envelope.from_device, from_cfg) {
                if !verify_origin_mac(&psk, envelope, mac) {
                    return Some(reject_ack(&envelope.msg_id, 403, "invalid_origin_mac"));
                }
            }
        }
    }

    // For direct 1-hop frames, enforce strict `claimed_peer == from_device`.
    // For multi-hop intra-zone frames (authenticated hop-by-hop + zone-checked + origin_mac-checked),
    // `ingest_into_state_dir` still enforces `cfg.peers[from_device].allow_inbound`, TTL, fencing, and dedup.
    let claimed_peer = if hop_count == 0 {
        Some(authenticated_peer)
    } else {
        None
    };

    let ack = match ingest_into_state_dir(&rt.state_dir, &cfg, envelope, claimed_peer, false, now) {
        Ok(IngestOutcome::Accepted {
            msg_id,
            target_slot_id,
            delivery_status,
            ..
        }) => MeshWireFrame::EnvelopeAck {
            msg_id,
            status: WireAckStatus::Accepted,
            code: 200,
            reason: None,
            remote_slot_id: target_slot_id,
            delivery_status: Some(delivery_status),
        },
        Ok(IngestOutcome::Duplicate { msg_id }) => MeshWireFrame::EnvelopeAck {
            msg_id,
            status: WireAckStatus::Duplicate,
            code: 200,
            reason: None,
            remote_slot_id: None,
            delivery_status: Some("duplicate".to_string()),
        },
        Ok(IngestOutcome::Rejected {
            code: 404,
            reason,
            msg_id,
        }) if rt.current_local_state() == NodeReadiness::Restoring => MeshWireFrame::EnvelopeAck {
            msg_id: msg_id.unwrap_or_else(|| envelope.msg_id.clone()),
            status: WireAckStatus::DeferredRestoring,
            code: 404,
            reason: Some(format!("restoring:{reason}")),
            remote_slot_id: None,
            delivery_status: None,
        },
        Ok(IngestOutcome::Rejected {
            code,
            reason,
            msg_id,
        }) => MeshWireFrame::EnvelopeAck {
            msg_id: msg_id.unwrap_or_else(|| envelope.msg_id.clone()),
            status: WireAckStatus::Rejected,
            code,
            reason: Some(reason),
            remote_slot_id: None,
            delivery_status: None,
        },
        Err(e) => MeshWireFrame::EnvelopeAck {
            msg_id: envelope.msg_id.clone(),
            status: WireAckStatus::Rejected,
            code: 500,
            reason: Some(e.to_string()),
            remote_slot_id: None,
            delivery_status: None,
        },
    };
    Some(ack)
}

fn send_wire_frame(ws: &mut WebSocket<TcpStream>, frame: &MeshWireFrame) -> Result<()> {
    let txt = serde_json::to_string(frame).context("serialize mesh wire frame")?;
    ws.send(Message::Text(txt))
        .context("send mesh wire frame")?;
    Ok(())
}

fn read_wire_frame(ws: &mut WebSocket<TcpStream>) -> Result<MeshWireFrame> {
    loop {
        match ws.read().context("read mesh wire frame")? {
            Message::Text(txt) => {
                if txt.len() > MAX_WIRE_FRAME_BYTES {
                    bail!("mesh wire frame exceeds {} bytes", MAX_WIRE_FRAME_BYTES);
                }
                let frame: MeshWireFrame =
                    serde_json::from_str(&txt).context("parse mesh wire frame")?;
                return Ok(frame);
            }
            Message::Ping(p) => {
                ws.send(Message::Pong(p)).context("reply ws ping")?;
            }
            Message::Pong(_) => {}
            Message::Close(_) => bail!("websocket closed during handshake"),
            other => bail!("unexpected websocket frame during handshake: {other:?}"),
        }
    }
}

fn parse_ws_host_port(ws_url: &str) -> Result<(String, u16)> {
    let is_tls = ws_url.starts_with("wss://");
    let rest = ws_url
        .strip_prefix("ws://")
        .or_else(|| ws_url.strip_prefix("wss://"))
        .ok_or_else(|| anyhow::anyhow!("unsupported ws url scheme: {ws_url}"))?;
    let authority = rest.split('/').next().unwrap_or("");
    let default_port = if is_tls { 443 } else { 17421 };
    if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, tail) = bracketed
            .split_once(']')
            .ok_or_else(|| anyhow::anyhow!("malformed IPv6 host in {ws_url}"))?;
        let port = if let Some(p) = tail.strip_prefix(':') {
            p.parse::<u16>().context("parse ws port")?
        } else {
            default_port
        };
        return Ok((host.to_string(), port));
    }
    if let Some((host, p)) = authority.rsplit_once(':') {
        let port = p.parse::<u16>().context("parse ws port")?;
        return Ok((host.to_string(), port));
    }
    Ok((authority.to_string(), default_port))
}

fn resolve_socket_addr(host: &str, port: u16) -> Result<std::net::SocketAddr> {
    use std::net::ToSocketAddrs;
    (host, port)
        .to_socket_addrs()
        .with_context(|| format!("resolve {host}:{port}"))?
        .next()
        .ok_or_else(|| anyhow::anyhow!("no socket address resolved for {host}:{port}"))
}

fn wall_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn sleep_interruptible(stop: &AtomicBool, gen_stop: &AtomicBool, dur: Duration) {
    let deadline = Instant::now() + dur;
    while Instant::now() < deadline {
        if stop.load(Ordering::Relaxed) || gen_stop.load(Ordering::Relaxed) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
pub(crate) static MESH_PSKS_ENV_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use moss_core::mesh::{outbox_list, MeshEnvelope, DEFAULT_MESH_TTL_SECS, MESH_ENVELOPE_SCHEMA};
    use moss_core::mesh_p2p::{read_runtime_status, MESH_PSKS_FILE_ENV};
    use moss_core::moss::inbox as moss_inbox;
    use moss_core::network::{write_hint, NetworkHint};
    use moss_core::slot_inbox::{SlotMessageKind, SlotMessagePriority};

    struct PskEnvGuard {
        _lock: std::sync::MutexGuard<'static, ()>,
    }

    impl PskEnvGuard {
        fn acquire() -> Self {
            Self {
                _lock: MESH_PSKS_ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner()),
            }
        }
    }

    impl Drop for PskEnvGuard {
        fn drop(&mut self) {
            std::env::remove_var(MESH_PSKS_FILE_ENV);
        }
    }

    fn make_envelope(
        from_device: &str,
        to_device: &str,
        to_slot: &str,
        text: &str,
    ) -> MeshEnvelope {
        let now = now_ms();
        MeshEnvelope {
            schema: MESH_ENVELOPE_SCHEMA,
            msg_id: moss_core::debug::new_trace_id(),
            from_device: from_device.to_string(),
            from_instance: "default".to_string(),
            from_slot: "chief".to_string(),
            to_device: to_device.to_string(),
            to_instance: "default".to_string(),
            to_slot: to_slot.to_string(),
            priority: SlotMessagePriority::Normal,
            kind: SlotMessageKind::Chat,
            text: text.to_string(),
            dedup_key: None,
            epoch: None,
            watchdog_id: None,
            created_at_ms: now,
            expires_at_ms: now + (DEFAULT_MESH_TTL_SECS as i64) * 1000,
            folded_count: 0,
        }
    }

    fn wait_until<F: Fn() -> bool>(timeout: Duration, pred: F) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if pred() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        pred()
    }

    #[test]
    fn multi_zone_dual_connect_bidirectional_sleep_buffer_wake_flush_and_restoring_defer() {
        let _guard = PskEnvGuard::acquire();
        let tmp = tempfile::tempdir().unwrap();
        let home_state = tmp.path().join("home-state");
        let office_state = tmp.path().join("office-state");
        let sed_state = tmp.path().join("sed-state");
        std::fs::create_dir_all(&home_state).unwrap();
        std::fs::create_dir_all(&office_state).unwrap();
        std::fs::create_dir_all(&sed_state).unwrap();

        let psks_file = tmp.path().join("mesh-psks.json");
        let psk_home = generate_random_hex(32).unwrap();
        let psk_office = generate_random_hex(32).unwrap();
        let psk_store = moss_core::slack::keychain::FileSecretStore::new(psks_file.clone());
        use moss_core::slack::keychain::SecretStore;
        psk_store.set("peer:hub-home", &psk_home).unwrap();
        psk_store.set("peer:laptop-home", &psk_home).unwrap();
        psk_store.set("peer:hub-office", &psk_office).unwrap();
        psk_store.set("peer:laptop-office", &psk_office).unwrap();

        std::env::set_var(MESH_PSKS_FILE_ENV, &psks_file);

        let home_cfg_path = tmp.path().join("home.toml");
        std::fs::write(
            &home_cfg_path,
            r#"
[mesh]
device_id = "hub-home"
role = "router"
listen_addr = "127.0.0.1:0"
allow_cross_zone_relay = false

[peers.laptop-main]
ssh_host = "127.0.0.1"
zone = "home"
keychain_ref = "peer:laptop-home"
allow_inbound = true
allow_outbound = true
"#,
        )
        .unwrap();

        let office_cfg_path = tmp.path().join("office.toml");
        std::fs::write(
            &office_cfg_path,
            r#"
[mesh]
device_id = "hub-office"
role = "router"
listen_addr = "127.0.0.1:0"
allow_cross_zone_relay = false

[peers.laptop-main]
ssh_host = "127.0.0.1"
zone = "office"
keychain_ref = "peer:laptop-office"
allow_inbound = true
allow_outbound = true
"#,
        )
        .unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let noop = |_: &str| {};
        let mut hub_home =
            MeshSupervisor::new(home_state.clone(), home_cfg_path.clone(), Arc::clone(&stop));
        let mut hub_office = MeshSupervisor::new(
            office_state.clone(),
            office_cfg_path.clone(),
            Arc::clone(&stop),
        );
        hub_home.tick(Instant::now(), false, &noop);
        hub_office.tick(Instant::now(), false, &noop);

        let home_addr = read_runtime_status(&home_state)
            .and_then(|s| s.listen_addr)
            .expect("hub-home bound addr");
        let office_addr = read_runtime_status(&office_state)
            .and_then(|s| s.listen_addr)
            .expect("hub-office bound addr");

        let sed_cfg_path = tmp.path().join("sed.toml");
        std::fs::write(
            &sed_cfg_path,
            format!(
                r#"
[mesh]
device_id = "laptop-main"
role = "sed"
allow_cross_zone_relay = false

[zones.home]
hubs = ["hub-home"]

[zones.office]
hubs = ["hub-office"]

[peers.hub-home]
ssh_host = "127.0.0.1"
zone = "home"
ws_url = "ws://{home_addr}/mesh"
keychain_ref = "peer:hub-home"
allow_inbound = true
allow_outbound = true

[peers.hub-office]
ssh_host = "127.0.0.1"
zone = "office"
ws_url = "ws://{office_addr}/mesh"
keychain_ref = "peer:hub-office"
allow_inbound = true
allow_outbound = true
"#
            ),
        )
        .unwrap();

        let mut sed =
            MeshSupervisor::new(sed_state.clone(), sed_cfg_path.clone(), Arc::clone(&stop));
        sed.tick(Instant::now(), false, &noop);

        // Wait for SED to connect concurrently to BOTH isolated zones (home + office) with 0 inbound ports!
        assert!(
            wait_until(Duration::from_secs(5), || {
                let Some(st) = read_runtime_status(&sed_state) else {
                    return false;
                };
                st.listen_addr.is_none()
                    && st
                        .peers
                        .iter()
                        .any(|p| p.peer == "hub-home" && p.state == PeerLinkState::WsConnected)
                    && st
                        .peers
                        .iter()
                        .any(|p| p.peer == "hub-office" && p.state == PeerLinkState::WsConnected)
            }),
            "SED failed to connect to both isolated zones: {:?}",
            read_runtime_status(&sed_state)
        );

        // 1. Live WS ping to both zones.
        let ping_home = call_local_mesh_uds(
            &sed_state,
            &LocalMeshRequest::Ping {
                peer: "hub-home".to_string(),
            },
            Duration::from_secs(3),
        )
        .expect("ping home");
        assert!(matches!(
            ping_home,
            LocalMeshResponse::Pong { ref zone, .. } if zone.as_deref() == Some("home")
        ));

        let ping_office = call_local_mesh_uds(
            &sed_state,
            &LocalMeshRequest::Ping {
                peer: "hub-office".to_string(),
            },
            Duration::from_secs(3),
        )
        .expect("ping office");
        assert!(matches!(
            ping_office,
            LocalMeshResponse::Pong { ref zone, .. } if zone.as_deref() == Some("office")
        ));

        // 2. Bidirectional live delivery: SED -> hub-home AND reverse hub-home -> SED (0 inbound ports on SED!).
        let env_down = make_envelope("laptop-main", "hub-home", "moss", "downlink to home");
        let down_out = try_deliver_via_uds(&sed_state, "hub-home", &env_down).expect("ws downlink");
        assert!(matches!(down_out, RemoteDeliveryOutcome::Accepted { .. }));
        assert_eq!(
            moss_inbox::count(&moss_core::moss::home_dir(&home_state)),
            1
        );

        let env_up = make_envelope(
            "hub-home",
            "laptop-main",
            "moss",
            "reverse uplink from home",
        );
        let up_out = try_deliver_via_uds(&home_state, "laptop-main", &env_up).expect("ws uplink");
        assert!(matches!(up_out, RemoteDeliveryOutcome::Accepted { .. }));
        let env_office_up = make_envelope(
            "hub-office",
            "laptop-main",
            "moss",
            "reverse uplink from office",
        );
        let office_up_out =
            try_deliver_via_uds(&office_state, "laptop-main", &env_office_up).expect("office ws");
        assert!(matches!(
            office_up_out,
            RemoteDeliveryOutcome::Accepted { .. }
        ));
        assert_eq!(moss_inbox::count(&moss_core::moss::home_dir(&sed_state)), 2);

        // 3. Cross-zone isolation: hub-home rejects envelopes addressed to hub-office.
        let cross_env = make_envelope("laptop-main", "hub-office", "moss", "cross-zone leak");
        let cross_out = try_deliver_via_uds(&sed_state, "hub-home", &cross_env).expect("ws reject");
        assert!(matches!(
            cross_out,
            RemoteDeliveryOutcome::ExplicitReject { code: 403, .. }
        ));

        // 4. Lid-close WILL_SLEEP -> Hub buffers (202 BufferedAtHub) -> WakeReady instant flush!
        write_hint(
            &sed_state,
            &NetworkHint {
                schema: 1,
                online: true,
                interface: Some("wifi".to_string()),
                power_state: Some("sleeping".to_string()),
                updated_at_ms: now_ms(),
            },
        )
        .unwrap();
        sed.tick(Instant::now(), false, &noop);

        assert!(
            wait_until(Duration::from_secs(3), || {
                read_runtime_status(&home_state).is_some_and(|st| {
                    st.peers.iter().any(|p| {
                        p.peer == "laptop-main" && p.peer_node_state == NodeReadiness::Sleeping
                    })
                })
            }),
            "hub-home did not observe WILL_SLEEP"
        );

        let sleep_env = make_envelope(
            "hub-home",
            "laptop-main",
            "moss",
            "buffered while laptop lid closed",
        );
        let sleep_out =
            try_deliver_via_uds(&home_state, "laptop-main", &sleep_env).expect("hub buffer");
        assert!(matches!(
            sleep_out,
            RemoteDeliveryOutcome::Accepted { ref status, .. } if status == "buffered_at_hub"
        ));
        assert_eq!(
            outbox_list(&home_state, "laptop-main", now_ms())
                .unwrap()
                .len(),
            1
        );

        // Laptop wakes up -> WakeReady(Ready) -> Hub immediately streams buffered envelope!
        write_hint(
            &sed_state,
            &NetworkHint {
                schema: 1,
                online: true,
                interface: Some("wifi".to_string()),
                power_state: Some("awake".to_string()),
                updated_at_ms: now_ms(),
            },
        )
        .unwrap();
        sed.tick(Instant::now(), false, &noop);

        assert!(
            wait_until(Duration::from_secs(4), || {
                let sed_msgs = moss_inbox::count(&moss_core::moss::home_dir(&sed_state));
                let hub_pending = outbox_list(&home_state, "laptop-main", now_ms())
                    .unwrap_or_default()
                    .len();
                sed_msgs == 3 && hub_pending == 0
            }),
            "hub-home failed to flush parent outbox after WakeReady"
        );

        // 5. BootRecovery restoring gate: 404 slot returns DeferredRestoring (not permanent reject).
        sed.tick(Instant::now(), true, &noop);
        let restoring_env = make_envelope(
            "hub-home",
            "laptop-main",
            "not-yet-restored-slot",
            "wait for boot recovery",
        );
        let restoring_out =
            try_deliver_via_uds(&home_state, "laptop-main", &restoring_env).expect("ws defer");
        assert!(
            matches!(restoring_out, RemoteDeliveryOutcome::TransportError(ref r) if r.contains("restoring")),
            "expected DeferredRestoring transport defer, got {restoring_out:?}"
        );

        stop.store(true, Ordering::SeqCst);
        sed.join();
        hub_home.join();
        hub_office.join();
        std::env::remove_var(MESH_PSKS_FILE_ENV);
    }

    #[test]
    fn handshake_rejects_bad_psk_and_zone_mismatch() {
        let _guard = PskEnvGuard::acquire();
        let tmp = tempfile::tempdir().unwrap();
        let hub_state = tmp.path().join("hub-state");
        std::fs::create_dir_all(&hub_state).unwrap();

        let psks_file = tmp.path().join("auth-psks.json");
        let good_psk = generate_random_hex(32).unwrap();
        let bad_psk = generate_random_hex(32).unwrap();
        let store = moss_core::slack::keychain::FileSecretStore::new(psks_file.clone());
        use moss_core::slack::keychain::SecretStore;
        store.set("peer:laptop-good", &good_psk).unwrap();
        store.set("peer:laptop-bad", &bad_psk).unwrap();
        std::env::set_var(MESH_PSKS_FILE_ENV, &psks_file);

        let hub_cfg_path = tmp.path().join("hub.toml");
        std::fs::write(
            &hub_cfg_path,
            r#"
[mesh]
device_id = "hub-home"
role = "router"
listen_addr = "127.0.0.1:0"

[peers.laptop-main]
ssh_host = "127.0.0.1"
zone = "home"
keychain_ref = "peer:laptop-good"
allow_inbound = true
"#,
        )
        .unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let noop = |_: &str| {};
        let mut hub =
            MeshSupervisor::new(hub_state.clone(), hub_cfg_path.clone(), Arc::clone(&stop));
        hub.tick(Instant::now(), false, &noop);
        let addr = read_runtime_status(&hub_state)
            .and_then(|s| s.listen_addr)
            .expect("hub bound");

        // Attempt 1: wrong PSK fails mutual auth.
        let bad_cfg_path = tmp.path().join("bad.toml");
        std::fs::write(
            &bad_cfg_path,
            format!(
                r#"
[mesh]
device_id = "laptop-main"
role = "sed"

[peers.hub-home]
ssh_host = "127.0.0.1"
zone = "home"
ws_url = "ws://{addr}/mesh"
keychain_ref = "peer:laptop-bad"
"#
            ),
        )
        .unwrap();
        let bad_cfg = Config::load_from(&bad_cfg_path).unwrap();
        assert!(dial_and_auth_peer(
            &hub.rt,
            &bad_cfg,
            "hub-home",
            &bad_cfg.peers["hub-home"],
            Some("home".to_string())
        )
        .is_err());

        // Attempt 2: matching PSK but wrong zone (`office` vs `home`) fails closed!
        let wrong_zone_path = tmp.path().join("wrong-zone.toml");
        std::fs::write(
            &wrong_zone_path,
            format!(
                r#"
[mesh]
device_id = "laptop-main"
role = "sed"

[peers.hub-home]
ssh_host = "127.0.0.1"
zone = "office"
ws_url = "ws://{addr}/mesh"
keychain_ref = "peer:laptop-good"
"#
            ),
        )
        .unwrap();
        let wrong_zone_cfg = Config::load_from(&wrong_zone_path).unwrap();
        assert!(dial_and_auth_peer(
            &hub.rt,
            &wrong_zone_cfg,
            "hub-home",
            &wrong_zone_cfg.peers["hub-home"],
            Some("office".to_string())
        )
        .is_err());

        stop.store(true, Ordering::SeqCst);
        hub.join();
        std::env::remove_var(MESH_PSKS_FILE_ENV);
    }

    #[test]
    fn phase2_router_backbone_gossip_multihop_cross_zone_deny_and_2s_failover() {
        let _guard = PskEnvGuard::acquire();
        let tmp = tempfile::tempdir().unwrap();

        let hub1_state = tmp.path().join("office-hub-1-state");
        let hub2_state = tmp.path().join("office-hub-2-state");
        let hub3_state = tmp.path().join("office-hub-3-state");
        let home_state = tmp.path().join("home-hub-state");
        let sed_state = tmp.path().join("laptop-a-state");
        for d in [
            &hub1_state,
            &hub2_state,
            &hub3_state,
            &home_state,
            &sed_state,
        ] {
            std::fs::create_dir_all(d).unwrap();
        }

        let psks_file = tmp.path().join("phase2-psks.json");
        let psk_h1_h2 = generate_random_hex(32).unwrap();
        let psk_h2_h3 = generate_random_hex(32).unwrap();
        let psk_sed_h1 = generate_random_hex(32).unwrap();
        let psk_sed_h2 = generate_random_hex(32).unwrap();
        let psk_sed_h3 = generate_random_hex(32).unwrap();
        let psk_sed_home = generate_random_hex(32).unwrap();
        let psk_h1_home = generate_random_hex(32).unwrap();

        let store = moss_core::slack::keychain::FileSecretStore::new(psks_file.clone());
        use moss_core::slack::keychain::SecretStore;
        store.set("link:h1-h2", &psk_h1_h2).unwrap();
        store.set("link:h2-h3", &psk_h2_h3).unwrap();
        store.set("link:sed-h1", &psk_sed_h1).unwrap();
        store.set("link:sed-h2", &psk_sed_h2).unwrap();
        store.set("link:sed-h3", &psk_sed_h3).unwrap();
        store.set("link:sed-home", &psk_sed_home).unwrap();
        store.set("link:h1-home", &psk_h1_home).unwrap();
        std::env::set_var(MESH_PSKS_FILE_ENV, &psks_file);

        let noop = |_: &str| {};
        let stop_all = Arc::new(AtomicBool::new(false));
        let stop_hub1 = Arc::new(AtomicBool::new(false));

        // 1. Start home-hub (isolated `home` zone) & office-hub-3 (`office` zone).
        let home_cfg_path = tmp.path().join("home-hub.toml");
        std::fs::write(
            &home_cfg_path,
            r#"
[mesh]
device_id = "home-hub"
role = "router"
listen_addr = "127.0.0.1:0"
allow_cross_zone_relay = false

[zones.home]
hubs = ["home-hub"]

[peers.laptop-a]
ssh_host = "127.0.0.1"
zone = "home"
keychain_ref = "link:sed-home"
allow_inbound = true
allow_outbound = true

[peers.office-hub-1]
ssh_host = "127.0.0.1"
zone = "office"
keychain_ref = "link:h1-home"
allow_inbound = true
allow_outbound = true
"#,
        )
        .unwrap();
        let mut home_hub = MeshSupervisor::new(
            home_state.clone(),
            home_cfg_path.clone(),
            Arc::clone(&stop_all),
        );
        home_hub.tick(Instant::now(), false, &noop);
        let home_addr = read_runtime_status(&home_state)
            .and_then(|s| s.listen_addr)
            .expect("home-hub bound");

        let hub3_cfg_path = tmp.path().join("office-hub-3.toml");
        std::fs::write(
            &hub3_cfg_path,
            r#"
[mesh]
device_id = "office-hub-3"
role = "router"
listen_addr = "127.0.0.1:0"
allow_cross_zone_relay = false

[zones.office]
hubs = ["office-hub-1", "office-hub-2", "office-hub-3"]

[peers.office-hub-2]
ssh_host = "127.0.0.1"
zone = "office"
keychain_ref = "link:h2-h3"
allow_inbound = true
allow_outbound = true

[peers.laptop-a]
ssh_host = "127.0.0.1"
zone = "office"
keychain_ref = "link:sed-h3"
allow_inbound = true
allow_outbound = true
"#,
        )
        .unwrap();
        let mut hub3 = MeshSupervisor::new(
            hub3_state.clone(),
            hub3_cfg_path.clone(),
            Arc::clone(&stop_all),
        );
        hub3.tick(Instant::now(), false, &noop);
        let hub3_addr = read_runtime_status(&hub3_state)
            .and_then(|s| s.listen_addr)
            .expect("office-hub-3 bound");

        // 2. Start office-hub-2 (dials office-hub-3, AND will also mutually dial office-hub-1 to test deduplication!).
        let hub2_cfg_path = tmp.path().join("office-hub-2.toml");
        std::fs::write(
            &hub2_cfg_path,
            format!(
                r#"
[mesh]
device_id = "office-hub-2"
role = "router"
listen_addr = "127.0.0.1:0"
allow_cross_zone_relay = false

[zones.office]
hubs = ["office-hub-1", "office-hub-2", "office-hub-3"]

[peers.office-hub-1]
ssh_host = "127.0.0.1"
zone = "office"
keychain_ref = "link:h1-h2"
allow_inbound = true
allow_outbound = true

[peers.office-hub-3]
ssh_host = "127.0.0.1"
zone = "office"
ws_url = "ws://{hub3_addr}/mesh"
keychain_ref = "link:h2-h3"
allow_inbound = true
allow_outbound = true

[peers.laptop-a]
ssh_host = "127.0.0.1"
zone = "office"
keychain_ref = "link:sed-h2"
allow_inbound = true
allow_outbound = true
"#
            ),
        )
        .unwrap();
        let mut hub2 = MeshSupervisor::new(
            hub2_state.clone(),
            hub2_cfg_path.clone(),
            Arc::clone(&stop_all),
        );
        hub2.tick(Instant::now(), false, &noop);
        let hub2_addr = read_runtime_status(&hub2_state)
            .and_then(|s| s.listen_addr)
            .expect("office-hub-2 bound");

        // 3. Start office-hub-1 (dials office-hub-2 in SAME zone, ALSO configured with home-hub's ws_url
        //    in a DIFFERENT zone to verify strict check_zone_isolation NEVER dials cross-zone!).
        let hub1_cfg_path = tmp.path().join("office-hub-1.toml");
        std::fs::write(
            &hub1_cfg_path,
            format!(
                r#"
[mesh]
device_id = "office-hub-1"
role = "router"
listen_addr = "127.0.0.1:0"
allow_cross_zone_relay = false

[zones.office]
hubs = ["office-hub-1", "office-hub-2", "office-hub-3"]

[peers.office-hub-2]
ssh_host = "127.0.0.1"
zone = "office"
ws_url = "ws://{hub2_addr}/mesh"
keychain_ref = "link:h1-h2"
allow_inbound = true
allow_outbound = true

[peers.home-hub]
ssh_host = "127.0.0.1"
zone = "home"
ws_url = "ws://{home_addr}/mesh"
keychain_ref = "link:h1-home"
allow_inbound = true
allow_outbound = true

[peers.laptop-a]
ssh_host = "127.0.0.1"
zone = "office"
keychain_ref = "link:sed-h1"
allow_inbound = true
allow_outbound = true
"#
            ),
        )
        .unwrap();
        let mut hub1 = MeshSupervisor::new(
            hub1_state.clone(),
            hub1_cfg_path.clone(),
            Arc::clone(&stop_hub1),
        );
        hub1.tick(Instant::now(), false, &noop);
        let hub1_addr = read_runtime_status(&hub1_state)
            .and_then(|s| s.listen_addr)
            .expect("office-hub-1 bound");

        // Update hub2 config to ALSO include hub1's ws_url so BOTH routers have mutual ws_url
        // (exercises deterministic Router<->Router deduplication / coalescing).
        std::fs::write(
            &hub2_cfg_path,
            format!(
                r#"
[mesh]
device_id = "office-hub-2"
role = "router"
listen_addr = "{hub2_addr}"
allow_cross_zone_relay = false

[zones.office]
hubs = ["office-hub-1", "office-hub-2", "office-hub-3"]

[peers.office-hub-1]
ssh_host = "127.0.0.1"
zone = "office"
ws_url = "ws://{hub1_addr}/mesh"
keychain_ref = "link:h1-h2"
allow_inbound = true
allow_outbound = true

[peers.office-hub-3]
ssh_host = "127.0.0.1"
zone = "office"
ws_url = "ws://{hub3_addr}/mesh"
keychain_ref = "link:h2-h3"
allow_inbound = true
allow_outbound = true

[peers.laptop-a]
ssh_host = "127.0.0.1"
zone = "office"
keychain_ref = "link:sed-h2"
allow_inbound = true
allow_outbound = true
"#
            ),
        )
        .unwrap();

        // Reload hub2 config (past 10s fingerprint check window) so BOTH office-hub-1 and office-hub-2
        // run outbound backbone workers dialing each other -> exercises Router<->Router coalescing!
        hub2.tick(Instant::now() + Duration::from_secs(15), false, &noop);

        // 4. Start SED `laptop-a` with 2 hubs in `office` (primary=office-hub-1, standby=office-hub-2)
        //    plus 1 isolated hub in `home`.
        let sed_cfg_path = tmp.path().join("laptop-a.toml");
        std::fs::write(
            &sed_cfg_path,
            format!(
                r#"
[mesh]
device_id = "laptop-a"
role = "sed"
allow_cross_zone_relay = false

[zones.office]
hubs = ["office-hub-1", "office-hub-2"]
allow_intra_zone_failover = true

[zones.home]
hubs = ["home-hub"]

[peers.office-hub-1]
ssh_host = "127.0.0.1"
zone = "office"
ws_url = "ws://{hub1_addr}/mesh"
keychain_ref = "link:sed-h1"
allow_inbound = true
allow_outbound = true

[peers.office-hub-2]
ssh_host = "127.0.0.1"
zone = "office"
ws_url = "ws://{hub2_addr}/mesh"
keychain_ref = "link:sed-h2"
allow_inbound = true
allow_outbound = true

[peers.office-hub-3]
ssh_host = "127.0.0.1"
zone = "office"
keychain_ref = "link:sed-h3"
allow_inbound = true
allow_outbound = true

[peers.home-hub]
ssh_host = "127.0.0.1"
zone = "home"
ws_url = "ws://{home_addr}/mesh"
keychain_ref = "link:sed-home"
allow_inbound = true
allow_outbound = true
"#
            ),
        )
        .unwrap();
        let mut sed = MeshSupervisor::new(
            sed_state.clone(),
            sed_cfg_path.clone(),
            Arc::clone(&stop_all),
        );
        sed.tick(Instant::now(), false, &noop);

        // Wait until backbone links + SED links + ROUTE_ADVERT gossip converge!
        assert!(
            wait_until(Duration::from_secs(5), || {
                let Some(st_sed) = read_runtime_status(&sed_state) else {
                    return false;
                };
                let Some(st_h1) = read_runtime_status(&hub1_state) else {
                    return false;
                };
                let Some(st_h2) = read_runtime_status(&hub2_state) else {
                    return false;
                };
                let sed_ok = st_sed
                    .peers
                    .iter()
                    .any(|p| p.peer == "office-hub-1" && p.state == PeerLinkState::WsConnected)
                    && st_sed
                        .peers
                        .iter()
                        .any(|p| p.peer == "office-hub-2" && p.state == PeerLinkState::Standby)
                    && st_sed
                        .peers
                        .iter()
                        .any(|p| p.peer == "home-hub" && p.state == PeerLinkState::WsConnected)
                    && st_sed
                        .routes
                        .iter()
                        .any(|r| r.device_id == "office-hub-2" && r.hop_count == 2)
                    && st_sed
                        .routes
                        .iter()
                        .any(|r| r.device_id == "office-hub-3" && r.hop_count == 3);
                let h1_h2_ok = st_h1
                    .peers
                    .iter()
                    .any(|p| p.peer == "office-hub-2" && p.state == PeerLinkState::WsConnected)
                    && st_h2
                        .peers
                        .iter()
                        .any(|p| p.peer == "office-hub-3" && p.state == PeerLinkState::WsConnected)
                    && st_h2
                        .routes
                        .iter()
                        .any(|r| r.device_id == "laptop-a" && r.hop_count == 2);
                sed_ok && h1_h2_ok
            }),
            "Phase 2 mesh failed to converge:\nsed={:?}\nh1={:?}\nh2={:?}",
            read_runtime_status(&sed_state),
            read_runtime_status(&hub1_state),
            read_runtime_status(&hub2_state)
        );

        // Verify strict zero cross-zone backbone dialing and zero cross-zone gossip leakage!
        let st_h1 = read_runtime_status(&hub1_state).unwrap();
        assert!(
            !st_h1
                .peers
                .iter()
                .any(|p| p.peer == "home-hub" && p.state == PeerLinkState::WsConnected),
            "office-hub-1 must NEVER dial cross-zone home-hub: {st_h1:?}"
        );
        assert!(
            !st_h1.routes.iter().any(|r| r.device_id == "home-hub"),
            "office-hub-1 routes must never contain cross-zone home-hub"
        );
        let st_home = read_runtime_status(&home_state).unwrap();
        assert!(
            !st_home
                .routes
                .iter()
                .any(|r| r.device_id.starts_with("office-")),
            "home-hub routes must never leak office peers: {st_home:?}"
        );

        // Verify Standby hub exposes `via_hub` & `hop_count = 2` on `laptop-a`.
        let st_sed = read_runtime_status(&sed_state).unwrap();
        let h2_view = st_sed
            .peers
            .iter()
            .find(|p| p.peer == "office-hub-2")
            .unwrap();
        assert_eq!(h2_view.state, PeerLinkState::Standby);
        assert_eq!(h2_view.via_hub.as_deref(), Some("office-hub-1"));
        assert_eq!(h2_view.hop_count, 2);

        // 5. End-to-end 2-hop delivery: laptop-a -> office-hub-1 -> office-hub-2 (with origin_mac!).
        let env_2hop = make_envelope("laptop-a", "office-hub-2", "moss", "2-hop via hub-1");
        let out_2hop =
            try_deliver_via_uds(&sed_state, "office-hub-2", &env_2hop).expect("2-hop ws");
        assert!(
            matches!(
                out_2hop,
                RemoteDeliveryOutcome::Accepted {
                    transport: DeliveryTransport::Ws,
                    ..
                }
            ),
            "expected Ws Accepted for 2-hop, got {out_2hop:?}"
        );
        assert_eq!(
            moss_inbox::count(&moss_core::moss::home_dir(&hub2_state)),
            1
        );

        // 6. End-to-end 3-hop delivery: laptop-a -> office-hub-1 -> office-hub-2 -> office-hub-3!
        let env_3hop = make_envelope("laptop-a", "office-hub-3", "moss", "3-hop via hub-1->hub-2");
        let out_3hop =
            try_deliver_via_uds(&sed_state, "office-hub-3", &env_3hop).expect("3-hop ws");
        assert!(
            matches!(
                out_3hop,
                RemoteDeliveryOutcome::Accepted {
                    transport: DeliveryTransport::Ws,
                    ..
                }
            ),
            "expected Ws Accepted for 3-hop, got {out_3hop:?}"
        );
        assert_eq!(
            moss_inbox::count(&moss_core::moss::home_dir(&hub3_state)),
            1
        );

        // 7. Reverse multi-hop delivery: office-hub-2 -> office-hub-1 -> laptop-a!
        let env_rev = make_envelope("office-hub-2", "laptop-a", "moss", "reverse 2-hop to sed");
        let out_rev =
            try_deliver_via_uds(&hub2_state, "laptop-a", &env_rev).expect("reverse 2-hop ws");
        assert!(matches!(
            out_rev,
            RemoteDeliveryOutcome::Accepted {
                transport: DeliveryTransport::Ws,
                ..
            }
        ));
        assert_eq!(moss_inbox::count(&moss_core::moss::home_dir(&sed_state)), 1);

        // 8. Cross-zone relay MUST be denied 403 (`cross_zone_relay_denied`)!
        let env_cross = make_envelope("laptop-a", "home-hub", "moss", "forbidden cross-zone");
        let out_cross =
            try_deliver_via_uds(&sed_state, "office-hub-1", &env_cross).expect("cross-zone ack");
        assert!(
            matches!(
                out_cross,
                RemoteDeliveryOutcome::ExplicitReject {
                    code: 403,
                    ref reason,
                } if reason == "cross_zone_relay_denied"
            ),
            "expected 403 cross_zone_relay_denied, got {out_cross:?}"
        );

        // 9. 2-second intra-zone failover: drop primary `office-hub-1`, verify SED fails over to
        //    standby `office-hub-2` within 2s and completes multi-hop delivery to `office-hub-3`!
        let failover_started = Instant::now();
        stop_hub1.store(true, Ordering::SeqCst);
        hub1.join();

        assert!(
            wait_until(Duration::from_secs(2), || {
                read_runtime_status(&sed_state).is_some_and(|st| {
                    st.peers
                        .iter()
                        .any(|p| p.peer == "office-hub-2" && p.state == PeerLinkState::WsConnected)
                })
            }),
            "SED failed to fail over to standby office-hub-2 within 2s: {:?}",
            read_runtime_status(&sed_state)
        );
        let failover_elapsed = failover_started.elapsed();
        assert!(
            failover_elapsed <= Duration::from_secs(2),
            "intra-zone failover took {failover_elapsed:?} (> 2s)"
        );

        // Wait for ROUTE_ADVERT from office-hub-2 to update office-hub-3 to hop_count=2 via office-hub-2.
        assert!(
            wait_until(Duration::from_secs(3), || {
                read_runtime_status(&sed_state).is_some_and(|st| {
                    st.peers.iter().any(|p| {
                        p.peer == "office-hub-3"
                            && p.via_hub.as_deref() == Some("office-hub-2")
                            && p.hop_count == 2
                    })
                })
            }),
            "SED did not learn post-failover route to office-hub-3 via office-hub-2: {:?}",
            read_runtime_status(&sed_state)
        );

        let env_after_failover =
            make_envelope("laptop-a", "office-hub-3", "moss", "post-failover 2-hop");
        let out_after = try_deliver_via_uds(&sed_state, "office-hub-3", &env_after_failover)
            .expect("post-failover multihop");
        assert!(matches!(
            out_after,
            RemoteDeliveryOutcome::Accepted {
                transport: DeliveryTransport::Ws,
                ..
            }
        ));
        assert_eq!(
            moss_inbox::count(&moss_core::moss::home_dir(&hub3_state)),
            2
        );

        // 10. Multi-hop forwarding to a Sleeping SED in the same zone:
        //     laptop-a sends WILL_SLEEP to office-hub-2 -> office-hub-3 sends to laptop-a via
        //     office-hub-2 -> office-hub-2 buffers in parent Outbox (202 BufferedAtHub) ->
        //     laptop-a wakes -> office-hub-2 flushes relayed envelope -> laptop-a receives it!
        write_hint(
            &sed_state,
            &NetworkHint {
                schema: 1,
                online: true,
                interface: Some("wifi".to_string()),
                power_state: Some("sleeping".to_string()),
                updated_at_ms: now_ms(),
            },
        )
        .unwrap();
        sed.tick(Instant::now(), false, &noop);

        assert!(
            wait_until(Duration::from_secs(3), || {
                read_runtime_status(&hub2_state).is_some_and(|st| {
                    st.peers.iter().any(|p| {
                        p.peer == "laptop-a" && p.peer_node_state == NodeReadiness::Sleeping
                    })
                })
            }),
            "office-hub-2 did not observe WILL_SLEEP from laptop-a"
        );

        let env_to_sleeping_sed = make_envelope(
            "office-hub-3",
            "laptop-a",
            "moss",
            "multihop buffered while sed sleeping",
        );
        let sleep_relay_out = try_deliver_via_uds(&hub3_state, "laptop-a", &env_to_sleeping_sed)
            .expect("multihop sleep buffer");
        assert!(
            matches!(
                sleep_relay_out,
                RemoteDeliveryOutcome::Accepted {
                    ref status,
                    transport: DeliveryTransport::Ws,
                    ..
                } if status == "buffered_at_hub"
            ),
            "expected 202 buffered_at_hub for multihop to sleeping SED, got {sleep_relay_out:?}"
        );

        // Laptop wakes up -> WakeReady(Ready) -> office-hub-2 flushes relayed envelope to laptop-a!
        write_hint(
            &sed_state,
            &NetworkHint {
                schema: 1,
                online: true,
                interface: Some("wifi".to_string()),
                power_state: Some("awake".to_string()),
                updated_at_ms: now_ms(),
            },
        )
        .unwrap();
        sed.tick(Instant::now(), false, &noop);

        assert!(
            wait_until(Duration::from_secs(4), || {
                moss_inbox::count(&moss_core::moss::home_dir(&sed_state)) == 2
                    && outbox_list(&hub2_state, "laptop-a", now_ms())
                        .unwrap_or_default()
                        .is_empty()
            }),
            "office-hub-2 failed to flush relayed outbox to laptop-a after WakeReady"
        );

        // 11. Verify `route_mesh_send` audit log accurately records `"delivered directly over ws"`
        //     with `"transport": "ws"` when UDS P2P WS delivers the message.
        std::env::set_var("CC_MOSS_STATE_DIR", &sed_state);
        let sed_cfg_loaded = Config::load_from(&sed_cfg_path).unwrap();
        let send_opts = super::super::send::SendOptions {
            json: true,
            ..Default::default()
        };
        let exit = super::super::peer::route_mesh_send(
            moss_core::mesh::MeshAddress::Remote {
                peer: "office-hub-2".to_string(),
                instance: None,
                slot: "moss".to_string(),
            },
            "audit transport ws check",
            &send_opts,
            &sed_cfg_loaded,
        );
        std::env::remove_var("CC_MOSS_STATE_DIR");
        assert_eq!(exit, std::process::ExitCode::SUCCESS);
        let audit_raw = std::fs::read_to_string(moss_core::moss::act::audit_path(&sed_state))
            .expect("read sed audit log");
        let last_audit: serde_json::Value =
            serde_json::from_str(audit_raw.lines().last().expect("audit line"))
                .expect("parse audit json");
        assert_eq!(last_audit["action"], "mesh_egress_direct");
        assert_eq!(last_audit["message"], "delivered directly over ws");
        assert_eq!(last_audit["transport"], "ws");

        // Verify RTT history ring buffer was populated for active peer.
        let final_sed = read_runtime_status(&sed_state).unwrap();
        let h2_final = final_sed
            .peers
            .iter()
            .find(|p| p.peer == "office-hub-2")
            .unwrap();
        assert!(
            !h2_final.rtt_history_ms.is_empty(),
            "expected non-empty rtt_history_ms on active hub: {h2_final:?}"
        );

        stop_all.store(true, Ordering::SeqCst);
        sed.join();
        hub2.join();
        hub3.join();
        home_hub.join();
        std::env::remove_var(MESH_PSKS_FILE_ENV);
    }

    #[test]
    fn phase2_multihop_rejects_hop_limit_loop_and_tampered_origin_mac() {
        let _guard = PskEnvGuard::acquire();
        let tmp = tempfile::tempdir().unwrap();
        let hub_state = tmp.path().join("hub-state");
        std::fs::create_dir_all(&hub_state).unwrap();

        let psks_file = tmp.path().join("guard-psks.json");
        let psk_r2 = generate_random_hex(32).unwrap();
        let psk_origin = generate_random_hex(32).unwrap();
        let store = moss_core::slack::keychain::FileSecretStore::new(psks_file.clone());
        use moss_core::slack::keychain::SecretStore;
        store.set("link:r2", &psk_r2).unwrap();
        store.set("link:origin", &psk_origin).unwrap();
        std::env::set_var(MESH_PSKS_FILE_ENV, &psks_file);

        let hub_cfg_path = tmp.path().join("hub.toml");
        std::fs::write(
            &hub_cfg_path,
            r#"
[mesh]
device_id = "office-hub-1"
role = "router"
listen_addr = "127.0.0.1:0"
allow_cross_zone_relay = false

[zones.office]
hubs = ["office-hub-1", "office-hub-2"]

[peers.office-hub-2]
ssh_host = "127.0.0.1"
zone = "office"
keychain_ref = "link:r2"
allow_inbound = true

[peers.laptop-a]
ssh_host = "127.0.0.1"
zone = "office"
keychain_ref = "link:origin"
allow_inbound = true
"#,
        )
        .unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let noop = |_: &str| {};
        let mut hub =
            MeshSupervisor::new(hub_state.clone(), hub_cfg_path.clone(), Arc::clone(&stop));
        hub.tick(Instant::now(), false, &noop);
        let addr = read_runtime_status(&hub_state)
            .and_then(|s| s.listen_addr)
            .expect("hub bound");

        let client_cfg_path = tmp.path().join("client.toml");
        std::fs::write(
            &client_cfg_path,
            format!(
                r#"
[mesh]
device_id = "office-hub-2"
role = "router"

[peers.office-hub-1]
ssh_host = "127.0.0.1"
zone = "office"
ws_url = "ws://{addr}/mesh"
keychain_ref = "link:r2"
"#
            ),
        )
        .unwrap();
        let client_cfg = Config::load_from(&client_cfg_path).unwrap();
        let (mut ws, _, _) = dial_and_auth_peer(
            &hub.rt,
            &client_cfg,
            "office-hub-1",
            &client_cfg.peers["office-hub-1"],
            Some("office".to_string()),
        )
        .expect("auth office-hub-2 -> office-hub-1");
        let _ = ws.get_ref().set_read_timeout(Some(Duration::from_secs(3)));

        let read_ack = |ws: &mut WebSocket<TcpStream>,
                        want_id: &str|
         -> (WireAckStatus, u16, Option<String>) {
            loop {
                match read_wire_frame(ws).expect("read wire frame") {
                    MeshWireFrame::EnvelopeAck {
                        msg_id,
                        status,
                        code,
                        reason,
                        ..
                    } if msg_id == want_id => return (status, code, reason),
                    MeshWireFrame::Ping { seq, ts_ms, .. } => {
                        let _ = send_wire_frame(
                            ws,
                            &MeshWireFrame::Pong {
                                seq,
                                ts_ms,
                                telemetry: None,
                            },
                        );
                    }
                    _ => {}
                }
            }
        };

        // 1. Hop limit exceeded (hop_count == 3 while still relaying to another device) -> 400 hop_limit_exceeded.
        let env_hop = make_envelope("laptop-a", "office-hub-3", "moss", "too many hops");
        send_wire_frame(
            &mut ws,
            &MeshWireFrame::SendEnvelope {
                envelope: env_hop.clone(),
                hop_count: 3,
                via: vec!["r-a".into(), "r-b".into(), "office-hub-2".into()],
                origin_mac: None,
            },
        )
        .unwrap();
        let (st1, code1, reason1) = read_ack(&mut ws, &env_hop.msg_id);
        assert_eq!(st1, WireAckStatus::Rejected);
        assert_eq!(code1, 400);
        assert_eq!(reason1.as_deref(), Some("hop_limit_exceeded"));

        // 2. Loop detected (`via` already contains `office-hub-1`) -> 400 loop_detected.
        let env_loop = make_envelope("laptop-a", "office-hub-3", "moss", "loop");
        send_wire_frame(
            &mut ws,
            &MeshWireFrame::SendEnvelope {
                envelope: env_loop.clone(),
                hop_count: 2,
                via: vec!["office-hub-1".into(), "office-hub-2".into()],
                origin_mac: None,
            },
        )
        .unwrap();
        let (st2, code2, reason2) = read_ack(&mut ws, &env_loop.msg_id);
        assert_eq!(st2, WireAckStatus::Rejected);
        assert_eq!(code2, 400);
        assert_eq!(reason2.as_deref(), Some("loop_detected"));

        // 3. Forged/tampered `origin_mac` on final destination -> 403 invalid_origin_mac.
        let env_mac = make_envelope("laptop-a", "office-hub-1", "moss", "tampered payload");
        send_wire_frame(
            &mut ws,
            &MeshWireFrame::SendEnvelope {
                envelope: env_mac.clone(),
                hop_count: 1,
                via: vec!["office-hub-2".into()],
                origin_mac: Some("0".repeat(64)),
            },
        )
        .unwrap();
        let (st3, code3, reason3) = read_ack(&mut ws, &env_mac.msg_id);
        assert_eq!(st3, WireAckStatus::Rejected);
        assert_eq!(code3, 403);
        assert_eq!(reason3.as_deref(), Some("invalid_origin_mac"));

        // 4. Valid `origin_mac` on multi-hop delivery -> 200 Accepted!
        let env_ok = make_envelope("laptop-a", "office-hub-1", "moss", "authentic payload");
        let valid_mac = compute_origin_mac(&psk_origin, &env_ok);
        send_wire_frame(
            &mut ws,
            &MeshWireFrame::SendEnvelope {
                envelope: env_ok.clone(),
                hop_count: 1,
                via: vec!["office-hub-2".into()],
                origin_mac: Some(valid_mac),
            },
        )
        .unwrap();
        let (st4, code4, _) = read_ack(&mut ws, &env_ok.msg_id);
        assert_eq!(st4, WireAckStatus::Accepted);
        assert_eq!(code4, 200);

        let _ = ws.close(None);
        stop.store(true, Ordering::SeqCst);
        hub.join();
        std::env::remove_var(MESH_PSKS_FILE_ENV);
    }

    #[test]
    fn local_telemetry_collector_counts_running_non_moss_non_archived_slots_and_reads_slack_and_mode(
    ) {
        use moss_core::event::{Context as EvContext, Event, StartSource};
        use moss_core::slack::{write_status, SlackStatus, STATUS_SCHEMA};

        let tmp = tempfile::tempdir().unwrap();
        let state_dir = tmp.path().join("state");
        std::fs::create_dir_all(state_dir.join("moss")).unwrap();
        std::fs::write(
            state_dir.join("moss/IDENTITY.md"),
            "# Identity\n- Name: Orion\n",
        )
        .unwrap();

        let db = state_dir.join("registry.db");
        let mut reg = Registry::open(&db).unwrap();
        let t0 = 1_765_000_000_000i64;
        let ctx = EvContext {
            pid: None,
            pid_start: None,
            tmux: None,
            launch_args: None,
            provider: None,
            now_ms: t0,
        };
        for (sid, title) in [
            ("sid-run-1", "worker-1"),
            ("sid-run-2", "worker-2"),
            ("sid-closed", "closed-1"),
            ("sid-archived", "archived-1"),
            ("sid-moss", "moss-main"),
        ] {
            reg.apply(
                &Event::Start {
                    source: StartSource::Startup,
                    session_id: sid.into(),
                    cwd: format!("/tmp/{title}"),
                    title: Some(title.into()),
                    transcript_path: None,
                },
                &ctx,
            )
            .unwrap();
        }
        // Close one slot so it is not Status::Running.
        reg.apply(
            &Event::End {
                session_id: "sid-closed".into(),
                reason: moss_core::event::EndReason::Closed("closed-by-user".into()),
            },
            &EvContext {
                now_ms: t0 + 1000,
                ..ctx.clone()
            },
        )
        .unwrap();
        // Archive one slot and mark one slot as Moss.
        let slots = reg.slots().unwrap();
        let archived_id = slots
            .iter()
            .find(|s| s.session_id == "sid-archived")
            .unwrap()
            .slot_id
            .clone();
        let moss_id = slots
            .iter()
            .find(|s| s.session_id == "sid-moss")
            .unwrap()
            .slot_id
            .clone();
        reg.set_role(&moss_id, moss_core::moss::ROLE).unwrap();
        reg.archive(&[archived_id], "test", &|_| false, t0 + 2000)
            .unwrap();

        // 1. Steward mode + no Slack status -> falls back to IDENTITY.md name "Orion".
        let mut steward_cfg = Config::default();
        steward_cfg.moss.enabled = true;
        steward_cfg.moss.mode = moss_core::config::MossMode::Steward;
        let t_steward = collect_local_telemetry(&state_dir, &steward_cfg);
        assert_eq!(
            t_steward.app_version.as_deref(),
            Some(env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(t_steward.moss_name.as_deref(), Some("Orion"));
        assert!(!t_steward.host_mode);
        assert_eq!(t_steward.running_sessions, 2);
        assert!(!t_steward.slack_connected);

        // 2. Host mode + Slack connected with display name -> reflects live Slack name + host_mode.
        write_status(
            &state_dir,
            &SlackStatus {
                schema: STATUS_SCHEMA,
                connected: true,
                bot_display_name: Some("Nova".into()),
                ..SlackStatus::default()
            },
        )
        .unwrap();
        let mut host_cfg = Config::default();
        host_cfg.moss.enabled = true;
        host_cfg.moss.mode = moss_core::config::MossMode::Host;
        let t_host = collect_local_telemetry(&state_dir, &host_cfg);
        assert_eq!(t_host.moss_name.as_deref(), Some("Nova"));
        assert!(t_host.host_mode);
        assert_eq!(t_host.running_sessions, 2);
        assert!(t_host.slack_connected);
    }

    #[test]
    fn peer_telemetry_exchanged_over_ws_and_preserved_when_omitted() {
        let _guard = PskEnvGuard::acquire();
        let tmp = tempfile::tempdir().unwrap();
        let hub_state = tmp.path().join("hub-state");
        let sed_state = tmp.path().join("sed-state");
        std::fs::create_dir_all(hub_state.join("moss")).unwrap();
        std::fs::create_dir_all(sed_state.join("moss")).unwrap();
        std::fs::write(
            hub_state.join("moss/IDENTITY.md"),
            "# Identity\n- Name: HubMoss\n",
        )
        .unwrap();
        std::fs::write(
            sed_state.join("moss/IDENTITY.md"),
            "# Identity\n- Name: LaptopMoss\n",
        )
        .unwrap();
        moss_core::slack::write_status(
            &hub_state,
            &moss_core::slack::SlackStatus {
                schema: moss_core::slack::STATUS_SCHEMA,
                connected: true,
                bot_display_name: Some("HubMoss".into()),
                ..moss_core::slack::SlackStatus::default()
            },
        )
        .unwrap();

        let psks_file = tmp.path().join("telemetry-psks.json");
        let psk = generate_random_hex(32).unwrap();
        let store = moss_core::slack::keychain::FileSecretStore::new(psks_file.clone());
        use moss_core::slack::keychain::SecretStore;
        store.set("link:telem", &psk).unwrap();
        std::env::set_var(MESH_PSKS_FILE_ENV, &psks_file);

        let hub_cfg_path = tmp.path().join("hub.toml");
        std::fs::write(
            &hub_cfg_path,
            r#"
[moss]
enabled = true
mode = "host"

[mesh]
device_id = "hub-a"
role = "router"
listen_addr = "127.0.0.1:0"

[peers.laptop-a]
ssh_host = "127.0.0.1"
zone = "home"
keychain_ref = "link:telem"
allow_inbound = true
"#,
        )
        .unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let noop = |_: &str| {};
        let mut hub =
            MeshSupervisor::new(hub_state.clone(), hub_cfg_path.clone(), Arc::clone(&stop));
        hub.tick(Instant::now(), false, &noop);
        let addr = read_runtime_status(&hub_state)
            .and_then(|s| s.listen_addr)
            .expect("hub bound");

        let sed_cfg_path = tmp.path().join("sed.toml");
        std::fs::write(
            &sed_cfg_path,
            format!(
                r#"
[moss]
enabled = true
mode = "steward"

[mesh]
device_id = "laptop-a"
role = "sed"

[peers.hub-a]
ssh_host = "127.0.0.1"
zone = "home"
ws_url = "ws://{addr}/mesh"
keychain_ref = "link:telem"
"#
            ),
        )
        .unwrap();

        let mut sed =
            MeshSupervisor::new(sed_state.clone(), sed_cfg_path.clone(), Arc::clone(&stop));
        sed.tick(Instant::now(), false, &noop);

        assert!(
            wait_until(Duration::from_secs(5), || {
                let sed_has = read_runtime_status(&sed_state).is_some_and(|st| {
                    st.peers
                        .iter()
                        .any(|p| p.peer == "hub-a" && p.telemetry.is_some())
                });
                let hub_has = read_runtime_status(&hub_state).is_some_and(|st| {
                    st.peers
                        .iter()
                        .any(|p| p.peer == "laptop-a" && p.telemetry.is_some())
                });
                sed_has && hub_has
            }),
            "both sides must receive and persist PeerTelemetry over WS"
        );

        let sed_snap = read_runtime_status(&sed_state).unwrap();
        let hub_peer = sed_snap.peers.iter().find(|p| p.peer == "hub-a").unwrap();
        let hub_telem = hub_peer.telemetry.as_ref().unwrap();
        assert_eq!(hub_telem.moss_name.as_deref(), Some("HubMoss"));
        assert!(hub_telem.host_mode);
        assert!(hub_telem.slack_connected);
        assert_eq!(
            hub_telem.app_version.as_deref(),
            Some(env!("CARGO_PKG_VERSION"))
        );

        let hub_snap = read_runtime_status(&hub_state).unwrap();
        let sed_peer = hub_snap
            .peers
            .iter()
            .find(|p| p.peer == "laptop-a")
            .unwrap();
        let sed_telem = sed_peer.telemetry.as_ref().unwrap();
        assert_eq!(sed_telem.moss_name.as_deref(), Some("LaptopMoss"));
        assert!(!sed_telem.host_mode);
        assert!(!sed_telem.slack_connected);

        // Omitting telemetry on a subsequent RTT update preserves last-known telemetry.
        hub.rt.update_peer_rtt_and_telemetry("laptop-a", 7, None);
        let after = read_runtime_status(&hub_state).unwrap();
        let preserved = after
            .peers
            .iter()
            .find(|p| p.peer == "laptop-a")
            .unwrap()
            .telemetry
            .as_ref();
        assert_eq!(preserved, Some(sed_telem));

        stop.store(true, Ordering::SeqCst);
        sed.join();
        hub.join();
        std::env::remove_var(MESH_PSKS_FILE_ENV);
    }

    #[allow(clippy::too_many_arguments)]
    fn seed_test_slot(
        reg: &mut Registry,
        session_id: &str,
        title: &str,
        cwd: &str,
        now: i64,
        busy: bool,
        attention: Option<&str>,
        closed: bool,
    ) -> String {
        use moss_core::event::{Context as EvContext, Event, StartSource};
        let ctx = EvContext {
            pid: None,
            pid_start: None,
            tmux: None,
            launch_args: None,
            provider: None,
            now_ms: now,
        };
        reg.apply(
            &Event::Start {
                source: StartSource::Startup,
                session_id: session_id.into(),
                cwd: cwd.into(),
                title: Some(title.into()),
                transcript_path: None,
            },
            &ctx,
        )
        .unwrap();
        if busy {
            reg.apply(
                &Event::Prompt {
                    session_id: session_id.into(),
                    title: None,
                    prompt: Some("working on task".into()),
                },
                &EvContext {
                    now_ms: now + 10,
                    ..ctx.clone()
                },
            )
            .unwrap();
        }
        if let Some(kind) = attention {
            let reason = moss_core::event::AttentionReason::parse(kind)
                .unwrap_or(moss_core::event::AttentionReason::Input);
            reg.apply(
                &Event::Attention {
                    session_id: session_id.into(),
                    reason,
                    message: None,
                },
                &EvContext {
                    now_ms: now + 20,
                    ..ctx.clone()
                },
            )
            .unwrap();
        }
        if closed {
            reg.apply(
                &Event::End {
                    session_id: session_id.into(),
                    reason: moss_core::event::EndReason::Closed("closed-by-user".into()),
                },
                &EvContext {
                    now_ms: now + 30,
                    ..ctx.clone()
                },
            )
            .unwrap();
        }
        reg.slots()
            .unwrap()
            .into_iter()
            .find(|s| s.session_id == session_id)
            .unwrap()
            .slot_id
    }

    #[test]
    fn collect_local_sessions_uses_registry_only_sorts_and_abbreviates_cwd() {
        assert_eq!(
            lexical_cwd_label_with_home("/Users/demo/Documents/org/app", Some("/Users/demo")),
            Some("~/…/org/app".to_string())
        );
        assert_eq!(
            lexical_cwd_label_with_home("/Users/demo/work/repo", Some("/Users/demo")),
            Some("~/work/repo".to_string())
        );
        assert_eq!(
            lexical_cwd_label_with_home("/Users/demo", Some("/Users/demo")),
            Some("~".to_string())
        );
        assert_eq!(
            lexical_cwd_label_with_home("/var/tmp/worker-1/\x07", Some("/Users/demo")),
            Some("worker-1".to_string())
        );

        let tmp = tempfile::tempdir().unwrap();
        let state_dir = tmp.path().join("state");
        std::fs::create_dir_all(&state_dir).unwrap();
        let mut reg = Registry::open(&state_dir.join("registry.db")).unwrap();
        let t0 = 1_770_000_000_000i64;

        // Running idle (older)
        seed_test_slot(
            &mut reg,
            "sid-idle",
            "idle-slot",
            "/nonexistent/Documents/work/alpha",
            t0 + 100,
            false,
            None,
            false,
        );
        // Running busy + attention (waiting)
        seed_test_slot(
            &mut reg,
            "sid-wait",
            "wait-slot",
            "/nonexistent/Documents/work/beta",
            t0 + 200,
            true,
            Some("permission"),
            false,
        );
        // Running busy (newest)
        seed_test_slot(
            &mut reg,
            "sid-busy",
            "busy-slot",
            "/nonexistent/Documents/work/gamma",
            t0 + 300,
            true,
            None,
            false,
        );
        // Closed slot
        seed_test_slot(
            &mut reg,
            "sid-closed",
            "closed-slot",
            "/nonexistent/Documents/work/delta",
            t0 + 400,
            false,
            None,
            true,
        );
        // Moss slot & archived slot (must always be excluded)
        let moss_id = seed_test_slot(
            &mut reg,
            "sid-moss",
            "moss-main",
            "/tmp/moss",
            t0 + 500,
            false,
            None,
            false,
        );
        let arch_id = seed_test_slot(
            &mut reg,
            "sid-arch",
            "archived-slot",
            "/tmp/arch",
            t0 + 600,
            false,
            None,
            false,
        );
        reg.set_role(&moss_id, moss_core::moss::ROLE).unwrap();
        reg.archive(&[arch_id], "test", &|_| false, t0 + 700)
            .unwrap();

        let active = collect_local_sessions(&state_dir, false);
        let active_names: Vec<&str> = active.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(active_names, vec!["busy-slot", "wait-slot", "idle-slot"]);
        assert_eq!(active[0].status, "running");
        assert_eq!(active[0].activity, "working");
        assert!(active[0].busy);
        assert_eq!(active[1].activity, "waiting");
        assert_eq!(active[1].attention.as_deref(), Some("permission"));
        assert_eq!(active[2].activity, "idle");
        assert!(!active[2].busy);
        assert_eq!(active[0].cwd_label.as_deref(), Some("gamma"));

        let all = collect_local_sessions(&state_dir, true);
        let all_names: Vec<&str> = all.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            all_names,
            vec!["busy-slot", "wait-slot", "idle-slot", "closed-slot"]
        );
        assert_eq!(all[3].status, "closed");
        assert_eq!(all[3].activity, "closed");
    }

    #[test]
    fn list_sessions_1hop_2hop_multihop_cross_zone_reject_and_gossip_telemetry() {
        let _guard = PskEnvGuard::acquire();
        let tmp = tempfile::tempdir().unwrap();

        let hub1_state = tmp.path().join("office-hub-1");
        let hub2_state = tmp.path().join("office-hub-2");
        let home_state = tmp.path().join("home-hub");
        let sed_state = tmp.path().join("laptop-a");
        for d in [&hub1_state, &hub2_state, &home_state, &sed_state] {
            std::fs::create_dir_all(d.join("moss")).unwrap();
        }

        // Seed distinct Moss identities, Slack state, and registry sessions on each hub.
        std::fs::write(
            hub1_state.join("moss/IDENTITY.md"),
            "# Identity\n- Name: HubOne\n",
        )
        .unwrap();
        std::fs::write(
            hub2_state.join("moss/IDENTITY.md"),
            "# Identity\n- Name: HubTwo\n",
        )
        .unwrap();
        std::fs::write(
            home_state.join("moss/IDENTITY.md"),
            "# Identity\n- Name: HomeMoss\n",
        )
        .unwrap();
        moss_core::slack::write_status(
            &hub2_state,
            &moss_core::slack::SlackStatus {
                schema: moss_core::slack::STATUS_SCHEMA,
                connected: true,
                bot_display_name: Some("HubTwo".into()),
                ..moss_core::slack::SlackStatus::default()
            },
        )
        .unwrap();

        let t0 = 1_771_000_000_000i64;
        {
            let mut reg1 = Registry::open(&hub1_state.join("registry.db")).unwrap();
            seed_test_slot(
                &mut reg1,
                "h1-run",
                "hub1-worker",
                "/tmp/proj-one",
                t0,
                true,
                None,
                false,
            );
            seed_test_slot(
                &mut reg1,
                "h1-closed",
                "hub1-old",
                "/tmp/proj-old",
                t0 + 50,
                false,
                None,
                true,
            );
        }
        {
            let mut reg2 = Registry::open(&hub2_state.join("registry.db")).unwrap();
            seed_test_slot(
                &mut reg2,
                "h2-run-1",
                "hub2-build",
                "/tmp/proj-two",
                t0 + 100,
                false,
                Some("question"),
                false,
            );
            seed_test_slot(
                &mut reg2,
                "h2-run-2",
                "hub2-idle",
                "/tmp/proj-two-b",
                t0 + 200,
                false,
                None,
                false,
            );
        }
        {
            let mut reg_home = Registry::open(&home_state.join("registry.db")).unwrap();
            seed_test_slot(
                &mut reg_home,
                "home-run",
                "home-secret-slot",
                "/tmp/home-proj",
                t0 + 300,
                true,
                None,
                false,
            );
        }

        let psks_file = tmp.path().join("list-sessions-psks.json");
        let psk_h1_h2 = generate_random_hex(32).unwrap();
        let psk_sed_h1 = generate_random_hex(32).unwrap();
        let psk_sed_h2 = generate_random_hex(32).unwrap();
        let psk_sed_home = generate_random_hex(32).unwrap();
        let store = moss_core::slack::keychain::FileSecretStore::new(psks_file.clone());
        use moss_core::slack::keychain::SecretStore;
        store.set("link:h1-h2", &psk_h1_h2).unwrap();
        store.set("link:sed-h1", &psk_sed_h1).unwrap();
        store.set("link:sed-h2", &psk_sed_h2).unwrap();
        store.set("link:sed-home", &psk_sed_home).unwrap();
        std::env::set_var(MESH_PSKS_FILE_ENV, &psks_file);

        let stop = Arc::new(AtomicBool::new(false));
        let noop = |_: &str| {};

        let home_cfg_path = tmp.path().join("home-hub.toml");
        std::fs::write(
            &home_cfg_path,
            r#"
[mesh]
device_id = "home-hub"
role = "router"
listen_addr = "127.0.0.1:0"
allow_cross_zone_relay = false

[zones.home]
hubs = ["home-hub"]

[peers.laptop-a]
ssh_host = "127.0.0.1"
zone = "home"
keychain_ref = "link:sed-home"
allow_inbound = true
"#,
        )
        .unwrap();
        let mut home_hub =
            MeshSupervisor::new(home_state.clone(), home_cfg_path.clone(), Arc::clone(&stop));
        home_hub.tick(Instant::now(), false, &noop);
        let home_addr = read_runtime_status(&home_state)
            .and_then(|s| s.listen_addr)
            .expect("home-hub bound");

        let hub2_cfg_path = tmp.path().join("office-hub-2.toml");
        std::fs::write(
            &hub2_cfg_path,
            r#"
[moss]
enabled = true
mode = "host"

[mesh]
device_id = "office-hub-2"
role = "router"
listen_addr = "127.0.0.1:0"
allow_cross_zone_relay = false

[zones.office]
hubs = ["office-hub-1", "office-hub-2"]

[peers.office-hub-1]
ssh_host = "127.0.0.1"
zone = "office"
keychain_ref = "link:h1-h2"
allow_inbound = true

[peers.laptop-a]
ssh_host = "127.0.0.1"
zone = "office"
keychain_ref = "link:sed-h2"
allow_inbound = true
"#,
        )
        .unwrap();
        let mut hub2 =
            MeshSupervisor::new(hub2_state.clone(), hub2_cfg_path.clone(), Arc::clone(&stop));
        hub2.tick(Instant::now(), false, &noop);
        let hub2_addr = read_runtime_status(&hub2_state)
            .and_then(|s| s.listen_addr)
            .expect("office-hub-2 bound");

        let hub1_cfg_path = tmp.path().join("office-hub-1.toml");
        std::fs::write(
            &hub1_cfg_path,
            format!(
                r#"
[mesh]
device_id = "office-hub-1"
role = "router"
listen_addr = "127.0.0.1:0"
allow_cross_zone_relay = false

[zones.office]
hubs = ["office-hub-1", "office-hub-2"]

[peers.office-hub-2]
ssh_host = "127.0.0.1"
zone = "office"
ws_url = "ws://{hub2_addr}/mesh"
keychain_ref = "link:h1-h2"
allow_inbound = true
allow_outbound = true

[peers.home-hub]
ssh_host = "127.0.0.1"
zone = "home"
keychain_ref = "link:sed-home"
allow_inbound = true
allow_outbound = true

[peers.laptop-a]
ssh_host = "127.0.0.1"
zone = "office"
keychain_ref = "link:sed-h1"
allow_inbound = true
"#
            ),
        )
        .unwrap();
        let mut hub1 =
            MeshSupervisor::new(hub1_state.clone(), hub1_cfg_path.clone(), Arc::clone(&stop));
        hub1.tick(Instant::now(), false, &noop);
        let hub1_addr = read_runtime_status(&hub1_state)
            .and_then(|s| s.listen_addr)
            .expect("office-hub-1 bound");

        let sed_cfg_path = tmp.path().join("laptop-a.toml");
        std::fs::write(
            &sed_cfg_path,
            format!(
                r#"
[mesh]
device_id = "laptop-a"
role = "sed"
allow_cross_zone_relay = false

[zones.office]
hubs = ["office-hub-1", "office-hub-2"]
allow_intra_zone_failover = true

[zones.home]
hubs = ["home-hub"]

[peers.office-hub-1]
ssh_host = "127.0.0.1"
zone = "office"
ws_url = "ws://{hub1_addr}/mesh"
keychain_ref = "link:sed-h1"

[peers.office-hub-2]
ssh_host = "127.0.0.1"
zone = "office"
ws_url = "ws://{hub2_addr}/mesh"
keychain_ref = "link:sed-h2"

[peers.home-hub]
ssh_host = "127.0.0.1"
zone = "home"
ws_url = "ws://{home_addr}/mesh"
keychain_ref = "link:sed-home"
"#
            ),
        )
        .unwrap();
        let mut sed =
            MeshSupervisor::new(sed_state.clone(), sed_cfg_path.clone(), Arc::clone(&stop));
        sed.tick(Instant::now(), false, &noop);

        // Wait for backbone + SED + RouteAdvert telemetry gossip to converge on laptop-a!
        assert!(
            wait_until(Duration::from_secs(6), || {
                let Some(st) = read_runtime_status(&sed_state) else {
                    return false;
                };
                let h1_ok = st.peers.iter().any(|p| {
                    p.peer == "office-hub-1"
                        && p.state == PeerLinkState::WsConnected
                        && p.telemetry
                            .as_ref()
                            .and_then(|t| t.moss_name.as_deref())
                            == Some("HubOne")
                });
                let h2_gossip_ok = st.peers.iter().any(|p| {
                    p.peer == "office-hub-2"
                        && p.state == PeerLinkState::Standby
                        && p.via_hub.as_deref() == Some("office-hub-1")
                        && p.hop_count == 2
                        && p.telemetry.as_ref().is_some_and(|t| {
                            t.moss_name.as_deref() == Some("HubTwo")
                                && t.host_mode
                                && t.slack_connected
                                && t.running_sessions == 2
                        })
                });
                let home_ok = st
                    .peers
                    .iter()
                    .any(|p| p.peer == "home-hub" && p.state == PeerLinkState::WsConnected);
                h1_ok && h2_gossip_ok && home_ok
            }),
            "RouteAdvert gossip failed to propagate standby hub-2 telemetry to SED:\nsed={:?}\nh1={:?}",
            read_runtime_status(&sed_state),
            read_runtime_status(&hub1_state)
        );

        // Verify direct WsConnected peer telemetry is NEVER overwritten by stale gossip.
        let spoof_entry = RouteAdvertEntry {
            device_id: "office-hub-1".into(),
            zone: Some("office".into()),
            via_hub: None,
            hop_count: 1,
            node_state: NodeReadiness::Ready,
            rtt_ms: Some(99),
            telemetry: Some(PeerTelemetry {
                app_version: Some("0.0.0-spoofed".into()),
                moss_name: Some("SpoofedMoss".into()),
                host_mode: true,
                running_sessions: 99,
                slack_connected: false,
            }),
        };
        sed.rt.apply_route_advert(
            "office-hub-2",
            Some("office"),
            Some("office"),
            &[spoof_entry],
        );
        let sed_after_spoof = read_runtime_status(&sed_state).unwrap();
        let h1_after = sed_after_spoof
            .peers
            .iter()
            .find(|p| p.peer == "office-hub-1")
            .unwrap();
        assert_eq!(
            h1_after
                .telemetry
                .as_ref()
                .and_then(|t| t.moss_name.as_deref()),
            Some("HubOne"),
            "gossip must NEVER overwrite direct fresher telemetry of a WsConnected peer"
        );

        // Verify home-hub never received any office peer routes or telemetry.
        let home_snap = read_runtime_status(&home_state).unwrap();
        assert!(!home_snap
            .routes
            .iter()
            .any(|r| r.device_id.starts_with("office-")));

        // 1. 1-hop ListSessions: laptop-a -> office-hub-1 (active only, then include_all=true).
        let resp_1hop = call_local_mesh_uds(
            &sed_state,
            &LocalMeshRequest::ListSessions {
                peer: "office-hub-1".into(),
                include_all: false,
            },
            Duration::from_secs(5),
        )
        .expect("1-hop list_sessions UDS response");
        match resp_1hop {
            LocalMeshResponse::Sessions {
                peer,
                zone,
                hop_count,
                via_hub,
                sessions,
                ..
            } => {
                assert_eq!(peer, "office-hub-1");
                assert_eq!(zone.as_deref(), Some("office"));
                assert_eq!(hop_count, 1);
                assert!(via_hub.is_none());
                assert_eq!(sessions.len(), 1);
                assert_eq!(sessions[0].name, "hub1-worker");
                assert_eq!(sessions[0].activity, "working");
                assert_eq!(sessions[0].cwd_label.as_deref(), Some("proj-one"));
            }
            other => panic!("expected 1-hop Sessions, got {other:?}"),
        }

        let resp_1hop_all = call_local_mesh_uds(
            &sed_state,
            &LocalMeshRequest::ListSessions {
                peer: "office-hub-1".into(),
                include_all: true,
            },
            Duration::from_secs(5),
        )
        .expect("1-hop include_all response");
        match resp_1hop_all {
            LocalMeshResponse::Sessions { sessions, .. } => {
                assert_eq!(sessions.len(), 2);
                assert_eq!(sessions[1].name, "hub1-old");
                assert_eq!(sessions[1].status, "closed");
            }
            other => panic!("expected 1-hop include_all Sessions, got {other:?}"),
        }

        // 2. 2-hop ListSessions: laptop-a -> office-hub-1 -> standby office-hub-2!
        let resp_2hop = call_local_mesh_uds(
            &sed_state,
            &LocalMeshRequest::ListSessions {
                peer: "office-hub-2".into(),
                include_all: false,
            },
            Duration::from_secs(5),
        )
        .expect("2-hop list_sessions UDS response");
        match resp_2hop {
            LocalMeshResponse::Sessions {
                peer,
                zone,
                hop_count,
                via_hub,
                sessions,
                ..
            } => {
                assert_eq!(peer, "office-hub-2");
                assert_eq!(zone.as_deref(), Some("office"));
                assert_eq!(hop_count, 2);
                assert_eq!(via_hub.as_deref(), Some("office-hub-1"));
                assert_eq!(sessions.len(), 2);
                assert!(sessions
                    .iter()
                    .any(|s| s.name == "hub2-build" && s.activity == "waiting"));
                assert!(sessions
                    .iter()
                    .any(|s| s.name == "hub2-idle" && s.activity == "idle"));
            }
            other => panic!("expected 2-hop Sessions via office-hub-1, got {other:?}"),
        }

        // 3. Cross-zone, hop-limit, and loop rejection on direct authenticated office WS link.
        let probe_cfg_path = tmp.path().join("probe.toml");
        std::fs::write(
            &probe_cfg_path,
            format!(
                r#"
[mesh]
device_id = "laptop-a"
role = "sed"

[peers.office-hub-1]
ssh_host = "127.0.0.1"
zone = "office"
ws_url = "ws://{hub1_addr}/mesh"
keychain_ref = "link:sed-h1"
"#
            ),
        )
        .unwrap();
        let probe_cfg = Config::load_from(&probe_cfg_path).unwrap();
        let (mut ws, _, _) = dial_and_auth_peer(
            &hub1.rt,
            &probe_cfg,
            "office-hub-1",
            &probe_cfg.peers["office-hub-1"],
            Some("office".to_string()),
        )
        .expect("probe auth to office-hub-1");
        let _ = ws.get_ref().set_read_timeout(Some(Duration::from_secs(3)));

        let read_sessions_resp =
            |ws: &mut WebSocket<TcpStream>, want_id: &str| -> (bool, Option<String>) {
                loop {
                    match read_wire_frame(ws).expect("read wire frame") {
                        MeshWireFrame::ListSessionsResp {
                            request_id,
                            ok,
                            error,
                            ..
                        } if request_id == want_id => return (ok, error),
                        MeshWireFrame::Ping { seq, ts_ms, .. } => {
                            let _ = send_wire_frame(
                                ws,
                                &MeshWireFrame::Pong {
                                    seq,
                                    ts_ms,
                                    telemetry: None,
                                },
                            );
                        }
                        _ => {}
                    }
                }
            };

        // 3a. Cross-zone probe (`office` -> `home-hub`) MUST be rejected!
        send_wire_frame(
            &mut ws,
            &MeshWireFrame::ListSessionsReq {
                request_id: "req-xzone".into(),
                target_device: "home-hub".into(),
                include_all: false,
                hop_count: 0,
                via: Vec::new(),
            },
        )
        .unwrap();
        let (ok_xz, err_xz) = read_sessions_resp(&mut ws, "req-xzone");
        assert!(!ok_xz);
        assert_eq!(err_xz.as_deref(), Some("cross_zone_relay_denied"));

        // 3b. Hop limit >= 3 MUST be rejected!
        send_wire_frame(
            &mut ws,
            &MeshWireFrame::ListSessionsReq {
                request_id: "req-hoplimit".into(),
                target_device: "office-hub-2".into(),
                include_all: false,
                hop_count: 3,
                via: vec!["r-a".into(), "r-b".into(), "laptop-a".into()],
            },
        )
        .unwrap();
        let (ok_hl, err_hl) = read_sessions_resp(&mut ws, "req-hoplimit");
        assert!(!ok_hl);
        assert_eq!(err_hl.as_deref(), Some("hop_limit_exceeded"));

        // 3c. Loop (`via` contains `office-hub-1`) MUST be rejected!
        send_wire_frame(
            &mut ws,
            &MeshWireFrame::ListSessionsReq {
                request_id: "req-loop".into(),
                target_device: "office-hub-2".into(),
                include_all: false,
                hop_count: 2,
                via: vec!["office-hub-1".into(), "laptop-a".into()],
            },
        )
        .unwrap();
        let (ok_lp, err_lp) = read_sessions_resp(&mut ws, "req-loop");
        assert!(!ok_lp);
        assert_eq!(err_lp.as_deref(), Some("loop_detected"));

        let _ = ws.close(None);
        stop.store(true, Ordering::SeqCst);
        sed.join();
        hub1.join();
        hub2.join();
        home_hub.join();
        std::env::remove_var(MESH_PSKS_FILE_ENV);
    }

    #[test]
    fn uds_large_response_over_16kib_completes_without_truncation() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let cfg_path = dir.path().join("config.toml");
        let mut raw_toml = String::from("[mesh]\ndevice_id = \"local-sed\"\nrole = \"sed\"\n");
        for i in 0..80 {
            raw_toml.push_str(&format!(
                "\n[peers.peer-node-{i:02}]\nzone = \"office\"\nws_url = \"ws://127.0.0.1:{}/mesh\"\nssh_host = \"host-{i:02}.example.internal\"\n",
                20000 + i
            ));
        }
        std::fs::write(&cfg_path, raw_toml).unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let gen_stop = Arc::new(AtomicBool::new(false));
        let rt = Arc::new(MeshRuntime {
            state_dir: state.clone(),
            cfg_path: cfg_path.clone(),
            stop: Arc::clone(&stop),
            next_gen: AtomicU64::new(1),
            local_node_state: Mutex::new(NodeReadiness::Ready),
            uds_active: AtomicBool::new(false),
            active_links: Mutex::new(HashMap::new()),
            known_peer_state: Mutex::new(HashMap::new()),
            peer_statuses: Mutex::new(BTreeMap::new()),
            learned_routes: Mutex::new(HashMap::new()),
            active_listen_addr: Mutex::new(None),
            wake_generation: AtomicU64::new(0),
            local_telemetry_cache: Mutex::new(None),
        });
        // Seed >16 KiB of status payload (exceeding macOS's 8 KiB UDS SO_SNDBUF).
        {
            let mut map = rt.peer_statuses.lock().unwrap();
            for i in 0..80 {
                let name = format!("peer-node-{i:02}");
                map.insert(
                    name.clone(),
                    PeerRuntimeStatus {
                        peer: name,
                        zone: Some("office".into()),
                        state: PeerLinkState::WsConnected,
                        peer_node_state: NodeReadiness::Ready,
                        rtt_ms: Some(15 + i as u64),
                        rtt_history_ms: vec![12, 14, 15, 16, 18, 20, 22, 24, 26, 28],
                        via_hub: None,
                        hop_count: 1,
                        last_seen_ms: Some(1_700_000_000_000),
                        last_error: None,
                        outbox_depth: 0,
                        telemetry: Some(PeerTelemetry {
                            app_version: Some("0.4.1-dev.83".into()),
                            moss_name: Some(format!("StewardAgentLongDisplayName{i:02}")),
                            host_mode: true,
                            running_sessions: i as u32 + 1,
                            slack_connected: true,
                        }),
                    },
                );
            }
        }
        let encoded_len = serde_json::to_string(&LocalMeshResponse::Status {
            snapshot: rt.snapshot(),
        })
        .unwrap()
        .len();
        assert!(
            encoded_len > 16_384,
            "test fixture must exceed macOS 8 KiB UDS send buffer, got {encoded_len} bytes"
        );

        let handle = start_uds_listener(Arc::clone(&rt), Arc::clone(&gen_stop)).unwrap();
        let resp = call_local_mesh_uds(&state, &LocalMeshRequest::Status, Duration::from_secs(3))
            .expect("UDS response >16 KiB must decode cleanly without truncation");
        match resp {
            LocalMeshResponse::Status { snapshot } => {
                assert_eq!(snapshot.peers.len(), 80);
                assert_eq!(
                    snapshot.peers[79]
                        .telemetry
                        .as_ref()
                        .and_then(|t| t.app_version.as_deref()),
                    Some("0.4.1-dev.83")
                );
            }
            other => panic!("expected Status response, got {other:?}"),
        }

        gen_stop.store(true, Ordering::SeqCst);
        let _ = handle.join();
    }
}
