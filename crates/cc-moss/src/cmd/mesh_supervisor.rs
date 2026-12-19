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

use std::collections::{BTreeMap, HashMap};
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
    outbox_ack, outbox_enqueue, outbox_export_for_device, outbox_list, MeshEnvelope,
};
use moss_core::mesh_p2p::{
    compute_handshake_mac, default_psk_store, generate_random_hex, load_peer_psk,
    mesh_uds_socket_path, resolve_outbound_zone_targets, validate_handshake_timestamp,
    validate_mesh_bind_addr, validate_ws_url, verify_handshake_mac, verify_inbound_peer_zone,
    write_runtime_status, LocalMeshRequest, LocalMeshResponse, MeshRuntimeStatus, MeshWireFrame,
    NodeReadiness, PeerLinkState, PeerRuntimeStatus, WireAckStatus, HANDSHAKE_NONCE_BYTES,
    MAX_WIRE_FRAME_BYTES, MESH_WIRE_SCHEMA, RUNTIME_STATUS_SCHEMA,
};
use moss_core::network::read_fresh_hint;
use moss_core::slot::now_ms;
use tungstenite::client::client_with_config;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{accept_with_config, Message, WebSocket};

use super::peer::{ingest_into_state_dir, IngestOutcome, RemoteDeliveryOutcome};

const WS_IO_POLL_MS: u64 = 20;
const WS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const WS_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const WS_RPC_ACK_TIMEOUT: Duration = Duration::from_secs(5);
const UDS_CLIENT_TIMEOUT: Duration = Duration::from_secs(6);
const SLEEP_JUMP_THRESHOLD_MS: i64 = 15_000;
const INTRA_ZONE_FAILOVER_DELAY: Duration = Duration::from_secs(2);
const MAX_MISSED_KEEPALIVES: u32 = 3;
const BOOT_RESTORING_MAX_SECS: u64 = 45;

#[allow(clippy::large_enum_variant)]
enum OutboundOp {
    SendEnvelope {
        envelope: MeshEnvelope,
        reply_tx: Option<mpsc::SyncSender<LocalMeshResponse>>,
        from_outbox: bool,
    },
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
}

struct ActiveLink {
    generation: u64,
    zone: Option<String>,
    tx: mpsc::SyncSender<OutboundOp>,
    peer_state: NodeReadiness,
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
    active_listen_addr: Mutex<Option<String>>,
    wake_generation: AtomicU64,
}

impl MeshRuntime {
    fn load_cfg(&self) -> Config {
        Config::load_from(&self.cfg_path).unwrap_or_default()
    }

    fn current_local_state(&self) -> NodeReadiness {
        *self.local_node_state.lock().unwrap()
    }

    fn set_local_state(&self, state: NodeReadiness) {
        *self.local_node_state.lock().unwrap() = state;
    }

    fn register_link(
        &self,
        peer: &str,
        zone: Option<String>,
        peer_state: NodeReadiness,
        tx: mpsc::SyncSender<OutboundOp>,
    ) -> u64 {
        let gen = self.next_gen.fetch_add(1, Ordering::SeqCst) + 1;
        self.active_links.lock().unwrap().insert(
            peer.to_string(),
            ActiveLink {
                generation: gen,
                zone: zone.clone(),
                tx,
                peer_state,
            },
        );
        self.known_peer_state
            .lock()
            .unwrap()
            .insert(peer.to_string(), peer_state);
        self.update_peer_status(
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
        );
        gen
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
    }

    fn update_peer_rtt(&self, peer: &str, rtt_ms: u64) {
        let mut statuses = self.peer_statuses.lock().unwrap();
        if let Some(st) = statuses.get_mut(peer) {
            st.rtt_ms = Some(rtt_ms);
            st.last_seen_ms = Some(now_ms());
            st.last_error = None;
        }
        drop(statuses);
        self.persist_status();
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
                rtt_ms,
                last_seen_ms: None,
                last_error: None,
                outbox_depth: depth,
            });
        if zone.is_some() {
            entry.zone = zone;
        }
        entry.state = state;
        entry.peer_node_state = peer_node_state;
        if rtt_ms.is_some() {
            entry.rtt_ms = rtt_ms;
        }
        if matches!(
            state,
            PeerLinkState::WsConnected | PeerLinkState::WsSleeping
        ) {
            entry.last_seen_ms = Some(now);
        }
        entry.last_error = last_error;
        entry.outbox_depth = depth;
        drop(statuses);
        self.persist_status();
    }

    fn snapshot(&self) -> MeshRuntimeStatus {
        let cfg = self.load_cfg();
        let now = now_ms();
        let statuses = self.peer_statuses.lock().unwrap();
        let mut peers = Vec::new();
        for (name, pcfg) in &cfg.peers {
            let depth = outbox_list(&self.state_dir, name, now)
                .map(|v| v.len())
                .unwrap_or(0);
            if let Some(st) = statuses.get(name) {
                let mut cloned = st.clone();
                if cloned.zone.is_none() {
                    cloned.zone = pcfg.zone.clone();
                }
                cloned.outbox_depth = depth;
                peers.push(cloned);
            } else {
                peers.push(PeerRuntimeStatus {
                    peer: name.clone(),
                    zone: pcfg.zone.clone(),
                    state: if pcfg.ws_url.is_some() {
                        PeerLinkState::WsReconnecting
                    } else {
                        PeerLinkState::SshOnly
                    },
                    peer_node_state: self
                        .known_peer_state
                        .lock()
                        .unwrap()
                        .get(name)
                        .copied()
                        .unwrap_or(NodeReadiness::Ready),
                    rtt_ms: None,
                    last_seen_ms: None,
                    last_error: None,
                    outbox_depth: depth,
                });
            }
        }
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
                            reply_tx: Some(reply_tx),
                            from_outbox: false,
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

                // Parent Hub sleep awareness: if a Router knows this SED explicitly sent
                // WILL_SLEEP (even after TCP closed while asleep), buffer immediately into
                // parent Outbox instead of wasting time on an unreachable SSH attempt!
                let cfg = self.load_cfg();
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
            active_listen_addr: Mutex::new(None),
            wake_generation: AtomicU64::new(0),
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
        self.rt.uds_active.store(false, Ordering::Relaxed);
        *self.rt.active_listen_addr.lock().unwrap() = None;
        self.generation_stop = Arc::new(AtomicBool::new(false));
    }

    fn start_generation(&mut self, cfg: &Config, log: &impl Fn(&str)) {
        let wants_router = cfg.mesh.role == MeshRole::Router && cfg.mesh.listen_addr.is_some();
        let outbound_zones = resolve_outbound_zone_targets(cfg);

        if !wants_router && outbound_zones.is_empty() {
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
        if wants_router {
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

        // Spawn one strictly isolated outbound supervisor thread per configured zone.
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
            }),
            WireAckStatus::Duplicate => Some(RemoteDeliveryOutcome::Accepted {
                status: "duplicate".to_string(),
                remote_slot_id,
                delivery_status,
            }),
            WireAckStatus::BufferedAtHub => Some(RemoteDeliveryOutcome::Accepted {
                status: "buffered_at_hub".to_string(),
                remote_slot_id: None,
                delivery_status: delivery_status.or_else(|| Some("buffered_at_hub".to_string())),
            }),
            WireAckStatus::DeferredRestoring => Some(RemoteDeliveryOutcome::TransportError(
                reason.unwrap_or_else(|| "peer_restoring_deferred".to_string()),
            )),
            WireAckStatus::Rejected => Some(RemoteDeliveryOutcome::ExplicitReject {
                code,
                reason: reason.unwrap_or_else(|| "rejected".to_string()),
            }),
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
    let Ok((peer_name, peer_zone, peer_node_state)) = auth_res else {
        let _ = ws.close(None);
        return;
    };

    run_authenticated_ws_loop(
        rt,
        gen_stop,
        ws,
        peer_name,
        peer_zone,
        peer_node_state,
        true,
    );
}

fn server_handshake(
    rt: &MeshRuntime,
    cfg: &Config,
    ws: &mut WebSocket<TcpStream>,
) -> Result<(String, Option<String>, NodeReadiness)> {
    let hello = read_wire_frame(ws)?;
    let MeshWireFrame::Hello {
        schema,
        device_id,
        role: _,
        zone: hello_zone,
        node_state,
        client_nonce,
        ts_ms: client_ts_ms,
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

    send_wire_frame(
        ws,
        &MeshWireFrame::AuthOk {
            server_mac,
            server_device_id,
            server_zone: effective_zone.clone(),
        },
    )?;

    Ok((device_id, effective_zone, node_state))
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
            Ok(ws) => {
                backoff_secs = 1;
                run_authenticated_ws_loop(
                    Arc::clone(&rt),
                    Arc::clone(&gen_stop),
                    ws,
                    peer_name.clone(),
                    explicit_zone,
                    NodeReadiness::Ready,
                    false,
                );
                // If we exited cleanly and intra-zone failover is enabled, switch quickly (2s).
                if allow_failover && hubs.len() > 1 {
                    hub_idx = (hub_idx + 1) % hubs.len();
                    sleep_interruptible(&rt.stop, &gen_stop, INTRA_ZONE_FAILOVER_DELAY);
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
                    sleep_interruptible(&rt.stop, &gen_stop, INTRA_ZONE_FAILOVER_DELAY);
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
) -> Result<WebSocket<TcpStream>> {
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
        },
    )?;

    let challenge = read_wire_frame(&mut ws)?;
    let MeshWireFrame::Challenge {
        device_id: server_device_id,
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
    let MeshWireFrame::AuthOk { server_mac, .. } = auth_ok else {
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

    Ok(ws)
}

// ============================================================================
// Symmetric Full-Duplex WS Loop (Dual-Clock Wake Probe + Outbox Flush)
// ============================================================================

fn run_authenticated_ws_loop(
    rt: Arc<MeshRuntime>,
    gen_stop: Arc<AtomicBool>,
    mut ws: WebSocket<TcpStream>,
    peer_name: String,
    peer_zone: Option<String>,
    initial_peer_state: NodeReadiness,
    is_router_side: bool,
) {
    let _ = ws
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(WS_IO_POLL_MS)));
    let _ = ws.get_ref().set_write_timeout(Some(Duration::from_secs(5)));

    let (op_tx, op_rx) = mpsc::sync_channel::<OutboundOp>(128);
    let gen = rt.register_link(
        &peer_name,
        peer_zone.clone(),
        initial_peer_state,
        op_tx.clone(),
    );

    let mut peer_state = initial_peer_state;
    let mut next_ping_seq: u64 = 1;
    let mut pending_acks: HashMap<
        String,
        (Instant, Option<mpsc::SyncSender<LocalMeshResponse>>, bool),
    > = HashMap::new();
    let mut pending_pings: HashMap<u64, (Instant, Option<mpsc::SyncSender<LocalMeshResponse>>)> =
        HashMap::new();

    let cfg0 = rt.load_cfg();
    let heartbeat_every = Duration::from_secs(cfg0.mesh.effective_ws_heartbeat_secs());
    let wake_ping_timeout = Duration::from_secs(cfg0.mesh.effective_ws_wake_ping_timeout_secs());
    let mut last_ping_sent = Instant::now();
    let mut missed_keepalives: u32 = 0;
    let mut wake_probe_deadline: Option<Instant> = None;

    // Dual-clock baseline for macOS lid-sleep wake jump detection.
    let mut last_mono = Instant::now();
    let mut last_wall = wall_ms();

    // Immediately flush any buffered outbox items if peer is Ready.
    if peer_state == NodeReadiness::Ready {
        let _ = op_tx.try_send(OutboundOp::FlushOutbox { reply_tx: None });
    }

    let mut disconnect_reason: Option<String> = None;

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
            let frame = MeshWireFrame::Ping {
                seq,
                ts_ms: now_ms(),
                reason: "sleep_jump_wake".to_string(),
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
        pending_acks.retain(|_, (sent_at, reply_tx, _)| {
            if mono_now.duration_since(*sent_at) >= WS_RPC_ACK_TIMEOUT {
                if let Some(tx) = reply_tx.take() {
                    let _ = tx.try_send(LocalMeshResponse::NotConnected {
                        reason: "ws_ack_timeout".to_string(),
                    });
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

        // Drain outbound commands queued by local UDS callers or supervisor hooks.
        let mut write_failed = false;
        while let Ok(op) = op_rx.try_recv() {
            match op {
                OutboundOp::SendEnvelope {
                    envelope,
                    reply_tx,
                    from_outbox,
                } => {
                    if matches!(
                        peer_state,
                        NodeReadiness::Sleeping | NodeReadiness::Restoring
                    ) {
                        let resp = rt.buffer_for_sleeping_peer(&peer_name, &envelope, peer_state);
                        if let Some(tx) = reply_tx {
                            let _ = tx.try_send(resp);
                        }
                        continue;
                    }
                    let msg_id = envelope.msg_id.clone();
                    if send_wire_frame(&mut ws, &MeshWireFrame::SendEnvelope { envelope }).is_err()
                    {
                        if let Some(tx) = reply_tx {
                            let _ = tx.try_send(LocalMeshResponse::NotConnected {
                                reason: "ws_write_failed".to_string(),
                            });
                        }
                        write_failed = true;
                        break;
                    }
                    pending_acks.insert(msg_id, (Instant::now(), reply_tx, from_outbox));
                }
                OutboundOp::Ping { reason, reply_tx } => {
                    let seq = next_ping_seq;
                    next_ping_seq += 1;
                    let is_wake = reason == "wake";
                    if send_wire_frame(
                        &mut ws,
                        &MeshWireFrame::Ping {
                            seq,
                            ts_ms: now_ms(),
                            reason,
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
                    let envelopes = outbox_export_for_device(&rt.state_dir, &peer_name, now_ms())
                        .unwrap_or_default();
                    let mut pushed = 0usize;
                    for env in envelopes {
                        let msg_id = env.msg_id.clone();
                        if pending_acks.contains_key(&msg_id) {
                            continue;
                        }
                        if send_wire_frame(&mut ws, &MeshWireFrame::SendEnvelope { envelope: env })
                            .is_err()
                        {
                            write_failed = true;
                            break;
                        }
                        pending_acks.insert(msg_id, (Instant::now(), None, true));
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
            }
        }
        if write_failed {
            disconnect_reason = Some("ws_write_error".to_string());
            break;
        }

        // Periodic keepalive PING.
        if mono_now.duration_since(last_ping_sent) >= heartbeat_every {
            if missed_keepalives >= MAX_MISSED_KEEPALIVES {
                disconnect_reason = Some("keepalive_timeout".to_string());
                break;
            }
            let seq = next_ping_seq;
            next_ping_seq += 1;
            if send_wire_frame(
                &mut ws,
                &MeshWireFrame::Ping {
                    seq,
                    ts_ms: now_ms(),
                    reason: "keepalive".to_string(),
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
                    MeshWireFrame::Ping { seq, ts_ms, .. } => {
                        if send_wire_frame(&mut ws, &MeshWireFrame::Pong { seq, ts_ms }).is_err() {
                            disconnect_reason = Some("pong_write_failed".to_string());
                            break;
                        }
                    }
                    MeshWireFrame::Pong { seq, .. } => {
                        wake_probe_deadline = None;
                        if let Some((sent_at, reply_tx)) = pending_pings.remove(&seq) {
                            let rtt = Instant::now().duration_since(sent_at).as_millis() as u64;
                            rt.update_peer_rtt(&peer_name, rtt);
                            if let Some(tx) = reply_tx {
                                let _ = tx.try_send(LocalMeshResponse::Pong {
                                    peer: peer_name.clone(),
                                    rtt_ms: rtt,
                                    zone: peer_zone.clone(),
                                    peer_state,
                                });
                            }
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
                    MeshWireFrame::SendEnvelope { envelope } => {
                        let ack = handle_inbound_envelope(&rt, &peer_name, &envelope);
                        if send_wire_frame(&mut ws, &ack).is_err() {
                            disconnect_reason = Some("ack_write_failed".to_string());
                            break;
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
                        if let Some((sent_at, reply_tx, from_outbox)) = pending_acks.remove(&msg_id)
                        {
                            let rtt = Instant::now().duration_since(sent_at).as_millis() as u64;
                            rt.update_peer_rtt(&peer_name, rtt);
                            if from_outbox {
                                // Only ACK-delete on Accepted / Duplicate / permanent poison-pill rejects (NEVER on 404 DeferredRestoring!).
                                let should_delete = matches!(
                                    status,
                                    WireAckStatus::Accepted | WireAckStatus::Duplicate
                                ) || (status == WireAckStatus::Rejected
                                    && matches!(code, 400 | 403 | 409 | 410));
                                if should_delete {
                                    let _ =
                                        outbox_ack(&rt.state_dir, &peer_name, &[msg_id], now_ms());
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

    // Fail any in-flight RPC callers immediately so they can fall back to SSH.
    for (_, (_, reply_tx, _)) in pending_acks.drain() {
        if let Some(tx) = reply_tx {
            let _ = tx.try_send(LocalMeshResponse::NotConnected {
                reason: disconnect_reason
                    .clone()
                    .unwrap_or_else(|| "ws_disconnected".to_string()),
            });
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

    let _ = ws.close(None);
    let next_state = if is_router_side {
        PeerLinkState::SshOnly
    } else {
        PeerLinkState::WsReconnecting
    };
    rt.unregister_link(&peer_name, gen, next_state, disconnect_reason);
}

fn handle_inbound_envelope(
    rt: &MeshRuntime,
    authenticated_peer: &str,
    envelope: &MeshEnvelope,
) -> MeshWireFrame {
    let cfg = rt.load_cfg();
    let now = now_ms();

    // Enforce zone isolation if the envelope claims another device than this local node.
    let local_device = cfg.mesh.effective_device_id();
    if envelope.to_device != local_device {
        return MeshWireFrame::EnvelopeAck {
            msg_id: envelope.msg_id.clone(),
            status: WireAckStatus::Rejected,
            code: 403,
            reason: Some("cross_device_relay_disabled_in_phase1".to_string()),
            remote_slot_id: None,
            delivery_status: None,
        };
    }

    match ingest_into_state_dir(
        &rt.state_dir,
        &cfg,
        envelope,
        Some(authenticated_peer),
        false,
        now,
    ) {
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
    }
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
mod tests {
    use super::*;
    use moss_core::mesh::{outbox_list, MeshEnvelope, DEFAULT_MESH_TTL_SECS, MESH_ENVELOPE_SCHEMA};
    use moss_core::mesh_p2p::{read_runtime_status, MESH_PSKS_FILE_ENV};
    use moss_core::moss::inbox as moss_inbox;
    use moss_core::network::{write_hint, NetworkHint};
    use moss_core::slot_inbox::{SlotMessageKind, SlotMessagePriority};

    static ENV_LOCK: Mutex<()> = Mutex::new(());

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
        let _guard = ENV_LOCK.lock().unwrap();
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
        let _guard = ENV_LOCK.lock().unwrap();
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
}
