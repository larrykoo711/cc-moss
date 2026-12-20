//! P2P Mesh Topology, Ping & Outbox Flush Web Console APIs (`/api/v1/mesh/*`).
//!
//! Security & compatibility invariants:
//! - NEVER exposes or serializes any PSK secret material (`psk_configured` is boolean-only).
//! - NEVER leaks cross-zone metadata when `mesh.allow_cross_zone_relay == false`.
//! - All mutation endpoints (`POST /api/v1/mesh/ping`, `POST /api/v1/mesh/flush`) sit behind
//!   `web/mod.rs`'s mandatory `Host` + `Origin`/`Sec-Fetch-Site` + constant-time `X-Moss-CSRF` gate.
//! - Dynamically inspects serialized runtime status JSON so additive schema fields from the P2P
//!   supervisor (e.g. `standby`, `rtt_history_ms`, `routes`, `via_hub`, `hop_count`) work seamlessly.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use moss_core::config::{Config, MeshRole, PeerConfig};
use moss_core::mesh::{outbox_list, validate_slug};
#[cfg(any(debug_assertions, test))]
use moss_core::mesh_p2p::PrivateMeshPskFileStore;
use moss_core::mesh_p2p::{
    default_psk_store, load_peer_psk, read_runtime_status, LocalMeshRequest, LocalMeshResponse,
    MeshRuntimeStatus, PeerTelemetry,
};
use moss_core::moss::act::read_audit_entries;
use moss_core::slack::keychain::SecretStore;
use moss_core::slot::now_ms;
use moss_core::slot_inbox::SlotMessagePriority;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::cmd::peer::{
    build_remote_envelope, send_remote_envelope_ws_or_outbox, WebPeerSendOutcome,
};

use super::auth::scrub_secrets;
use super::{url_query_param, WebContext, WebResponse};

const MESH_UDS_STATUS_TIMEOUT: Duration = Duration::from_secs(2);
const MESH_UDS_RPC_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RECENT_MESH_EVENTS: usize = 20;
const MAX_WEB_SEND_SLOT_CHARS: usize = 128;
const MAX_WEB_SEND_BODY_CHARS: usize = 4000;

fn load_live_snapshot(state_dir: &Path) -> Option<MeshRuntimeStatus> {
    match crate::cmd::mesh_supervisor::call_local_mesh_uds(
        state_dir,
        &LocalMeshRequest::Status,
        MESH_UDS_STATUS_TIMEOUT,
    ) {
        Some(LocalMeshResponse::Status { snapshot }) => Some(snapshot),
        _ => read_runtime_status(state_dir),
    }
}

fn load_psk_store(state_dir: &Path, service: &str) -> Box<dyn SecretStore> {
    #[cfg(debug_assertions)]
    if std::env::var_os(moss_core::mesh_p2p::MESH_PSKS_FILE_ENV)
        .filter(|v| !v.is_empty())
        .is_none()
        && std::env::var_os(moss_core::slack::keychain::FORBID_KEYCHAIN_ENV).is_some()
    {
        return Box::new(PrivateMeshPskFileStore::new(
            state_dir.join("mesh").join("psks.json"),
        ));
    }
    default_psk_store(state_dir, service)
}

#[derive(Debug, Clone)]
struct NormalizedRoute {
    target: String,
    via_hub: Option<String>,
    zone: Option<String>,
    hop_count: u64,
    rtt_ms: Option<u64>,
    node_state: Option<String>,
    role_hint: Option<String>,
    telemetry: Option<PeerTelemetry>,
}

fn scrub_telemetry(mut t: PeerTelemetry, web_token: &str) -> PeerTelemetry {
    t.app_version = t.app_version.map(|s| scrub_secrets(&s, web_token));
    t.moss_name = t.moss_name.map(|s| scrub_secrets(&s, web_token));
    t
}

fn extract_snapshot_routes(snap_val: Option<&Value>) -> Vec<NormalizedRoute> {
    let Some(routes_val) = snap_val.and_then(|v| v.get("routes")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    match routes_val {
        Value::Array(items) => {
            for item in items {
                let target = item
                    .get("target")
                    .or_else(|| item.get("peer"))
                    .or_else(|| item.get("device_id"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let via_hub = item
                    .get("via_hub")
                    .or_else(|| item.get("next_hop"))
                    .or_else(|| item.get("hub"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                if let Some(target) = target {
                    out.push(NormalizedRoute {
                        target: target.to_string(),
                        via_hub,
                        zone: item.get("zone").and_then(Value::as_str).map(str::to_string),
                        hop_count: item
                            .get("hop_count")
                            .or_else(|| item.get("hops"))
                            .and_then(Value::as_u64)
                            .unwrap_or(2)
                            .max(1),
                        rtt_ms: item.get("rtt_ms").and_then(Value::as_u64),
                        node_state: item
                            .get("node_state")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        role_hint: item
                            .get("role_hint")
                            .or_else(|| item.get("role"))
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        telemetry: item
                            .get("telemetry")
                            .and_then(|t| serde_json::from_value::<PeerTelemetry>(t.clone()).ok()),
                    });
                }
            }
        }
        Value::Object(map) => {
            for (target, item) in map {
                let via_hub = item
                    .get("via_hub")
                    .or_else(|| item.get("next_hop"))
                    .or_else(|| item.get("hub"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                out.push(NormalizedRoute {
                    target: target.clone(),
                    via_hub,
                    zone: item.get("zone").and_then(Value::as_str).map(str::to_string),
                    hop_count: item
                        .get("hop_count")
                        .or_else(|| item.get("hops"))
                        .and_then(Value::as_u64)
                        .unwrap_or(2)
                        .max(1),
                    rtt_ms: item.get("rtt_ms").and_then(Value::as_u64),
                    node_state: item
                        .get("node_state")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    role_hint: item
                        .get("role_hint")
                        .or_else(|| item.get("role"))
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    telemetry: item
                        .get("telemetry")
                        .and_then(|t| serde_json::from_value::<PeerTelemetry>(t.clone()).ok()),
                });
            }
        }
        _ => {}
    }
    out
}

fn collect_recent_mesh_events(state_dir: &Path, web_token: &str) -> Vec<Value> {
    let entries = read_audit_entries(state_dir, 500);
    let mut events = Vec::new();
    for (idx, entry) in entries.into_iter().enumerate() {
        if entry.by != "mesh-ingress" && entry.by != "mesh-egress" {
            continue;
        }
        let direction = if entry.by == "mesh-ingress" {
            "in"
        } else {
            "out"
        };
        let peer_from_addr = entry
            .extra
            .get("from")
            .and_then(Value::as_str)
            .and_then(|s| s.strip_prefix("peer:"))
            .and_then(|s| s.split('/').next())
            .filter(|s| !s.is_empty());
        let peer_raw = entry
            .extra
            .get("peer")
            .or_else(|| entry.extra.get("from_device"))
            .and_then(Value::as_str)
            .or(peer_from_addr)
            .or_else(|| entry.args.first().map(String::as_str))
            .unwrap_or("unknown");
        let slot_from_addr = entry
            .extra
            .get("from")
            .and_then(Value::as_str)
            .and_then(|s| s.rsplit(':').next())
            .filter(|s| !s.is_empty());
        let slot_raw = entry
            .extra
            .get("to_slot")
            .or_else(|| entry.extra.get("target_slot_id"))
            .or_else(|| entry.extra.get("remote_slot_id"))
            .and_then(Value::as_str)
            .or(slot_from_addr)
            .unwrap_or("moss");
        let action_lower = entry.action.as_deref().unwrap_or("").to_ascii_lowercase();
        let outcome_lower = entry.outcome.to_ascii_lowercase();
        let msg_lower = entry.message.to_ascii_lowercase();

        let transport = match entry
            .extra
            .get("transport")
            .and_then(Value::as_str)
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("ws" | "websocket") => "ws",
            Some("ssh") => "ssh",
            Some("queued" | "outbox" | "buffered") => "queued",
            _ => {
                if outcome_lower == "queued"
                    || outcome_lower == "buffered_at_hub"
                    || action_lower.contains("queued")
                    || msg_lower.contains("queued")
                    || msg_lower.contains("outbox")
                    || msg_lower.contains("buffered")
                {
                    "queued"
                } else if action_lower.contains("ws")
                    || msg_lower.contains("websocket")
                    || msg_lower.contains(" ws")
                    || msg_lower.starts_with("ws ")
                    || entry
                        .extra
                        .get("delivery_status")
                        .and_then(Value::as_str)
                        .is_some_and(|s| s.to_ascii_lowercase().contains("ws"))
                {
                    "ws"
                } else {
                    "ssh"
                }
            }
        };

        let outcome = match outcome_lower.as_str() {
            "accepted" | "done" | "ok" | "duplicate" | "delivered" => "accepted",
            "queued" | "buffered_at_hub" | "deferred_restoring" => "queued",
            "rejected" | "denied" | "refused" | "blocked" => "rejected",
            _ => "error",
        };

        let clean_msg: String = scrub_secrets(&entry.message, web_token)
            .chars()
            .filter(|c| !c.is_control())
            .take(160)
            .collect();
        let summary = if clean_msg.is_empty() {
            entry
                .action
                .as_deref()
                .map(|a| scrub_secrets(a, web_token))
                .unwrap_or_else(|| "mesh event".to_string())
        } else {
            clean_msg
        };

        events.push(json!({
            "id": entry.id.unwrap_or_else(|| format!("mesh-ev-{}", idx + 1)),
            "at": entry.at,
            "direction": direction,
            "peer": scrub_secrets(peer_raw, web_token),
            "slot": scrub_secrets(slot_raw, web_token),
            "transport": transport,
            "outcome": outcome,
            "message": summary,
        }));
        if events.len() >= MAX_RECENT_MESH_EVENTS {
            break;
        }
    }
    events
}

struct MeshSummaryStats {
    zone_count: usize,
    peer_count: usize,
    ws_peer_count: usize,
    connected_count: usize,
    standby_count: usize,
    sleeping_count: usize,
    reconnecting_count: usize,
    outbox_total: usize,
    router_listening: bool,
}

fn assemble_mesh_topology(
    state_dir: &Path,
    cfg: &Config,
    web_token: &str,
) -> (Value, MeshSummaryStats) {
    let now = now_ms();
    let snapshot = load_live_snapshot(state_dir);
    let snap_val: Option<Value> = snapshot.as_ref().and_then(|s| serde_json::to_value(s).ok());

    let device_id = snapshot
        .as_ref()
        .map(|s| s.device_id.clone())
        .unwrap_or_else(|| cfg.mesh.effective_device_id());
    let listen_addr = snapshot
        .as_ref()
        .and_then(|s| s.listen_addr.clone())
        .or_else(|| cfg.mesh.listen_addr.clone());
    let local_node_state = snapshot
        .as_ref()
        .map(|s| s.local_node_state)
        .unwrap_or_default();
    let uds_active = snapshot.as_ref().is_some_and(|s| s.uds_active);
    let updated_at_ms = snapshot.as_ref().map(|s| s.updated_at_ms).unwrap_or(now);

    // Index live peer statuses from serialized snapshot JSON (immune to enum/field additions).
    let mut live_peer_map: HashMap<String, Value> = HashMap::new();
    if let Some(arr) = snap_val
        .as_ref()
        .and_then(|v| v.get("peers"))
        .and_then(Value::as_array)
    {
        for p in arr {
            if let Some(name) = p.get("peer").and_then(Value::as_str) {
                live_peer_map.insert(name.to_string(), p.clone());
            }
        }
    }

    // Build zone table combining explicit `[zones.*]` + implicit peer zones.
    let mut zone_entries: BTreeMap<String, (Vec<String>, bool)> = BTreeMap::new();
    let mut primary_hub_by_zone: HashMap<String, String> = HashMap::new();
    let mut all_hub_peers: HashSet<String> = HashSet::new();

    for (zname, zcfg) in &cfg.zones {
        zone_entries.insert(
            zname.clone(),
            (zcfg.hubs.clone(), zcfg.allow_intra_zone_failover),
        );
        if let Some(first) = zcfg.hubs.first() {
            primary_hub_by_zone.insert(zname.clone(), first.clone());
        }
        for hub in &zcfg.hubs {
            all_hub_peers.insert(hub.clone());
        }
    }
    for (peer_name, pcfg) in &cfg.peers {
        if let Some(ref zname) = pcfg.zone {
            let entry = zone_entries
                .entry(zname.clone())
                .or_insert_with(|| (Vec::new(), true));
            if pcfg.ws_url.is_some() && !entry.0.iter().any(|h| h == peer_name) {
                entry.0.push(peer_name.clone());
                all_hub_peers.insert(peer_name.clone());
                primary_hub_by_zone
                    .entry(zname.clone())
                    .or_insert_with(|| peer_name.clone());
            }
        }
    }

    // Determine which zones already have a connected hub (so secondary SED failover hubs can
    // show `standby` cleanly even before explicit Standby status is persisted).
    let mut connected_hub_zones: HashSet<String> = HashSet::new();
    for (zname, (hubs, _)) in &zone_entries {
        if hubs.iter().any(|h| {
            live_peer_map
                .get(h)
                .and_then(|v| v.get("state"))
                .and_then(Value::as_str)
                == Some("ws_connected")
        }) {
            connected_hub_zones.insert(zname.clone());
        }
    }

    let zones_json: Vec<Value> = zone_entries
        .iter()
        .map(|(name, (hubs, allow_failover))| {
            json!({
                "name": name,
                "hubs": hubs,
                "allow_intra_zone_failover": allow_failover,
            })
        })
        .collect();

    // Index optional multi-hop routes from live snapshot.
    let routes = extract_snapshot_routes(snap_val.as_ref());
    let mut route_by_target: HashMap<String, NormalizedRoute> = HashMap::new();
    for r in &routes {
        route_by_target
            .entry(r.target.clone())
            .or_insert_with(|| r.clone());
    }

    let psk_store = if cfg.peers.is_empty() {
        None
    } else {
        Some(load_psk_store(state_dir, cfg.mesh.effective_psk_service()))
    };

    let mut peers_json: Vec<Value> = Vec::with_capacity(cfg.peers.len());
    let mut edges_json: Vec<Value> = Vec::with_capacity(cfg.peers.len());
    let mut seen_peers: HashSet<String> = HashSet::new();
    let mut peer_zones: HashMap<String, Option<String>> = HashMap::new();

    let mut ws_peer_count = 0usize;
    let mut connected_count = 0usize;
    let mut standby_count = 0usize;
    let mut sleeping_count = 0usize;
    let mut reconnecting_count = 0usize;
    let mut outbox_total = 0usize;
    let mut rtt_sum: u64 = 0;
    let mut rtt_count: u64 = 0;

    for (peer_name, pcfg) in &cfg.peers {
        seen_peers.insert(peer_name.clone());
        let live = live_peer_map.get(peer_name);
        let ws_configured = pcfg.ws_url.is_some();
        if ws_configured {
            ws_peer_count += 1;
        }
        // SECURITY: Only return boolean `psk_configured`; NEVER serialize or log PSK value.
        let psk_configured = psk_store
            .as_ref()
            .is_some_and(|store| load_peer_psk(store.as_ref(), peer_name, pcfg).is_ok());

        let zone = live
            .and_then(|v| v.get("zone"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| pcfg.zone.clone());
        peer_zones.insert(peer_name.clone(), zone.clone());

        let is_primary_hub = zone
            .as_deref()
            .and_then(|z| primary_hub_by_zone.get(z))
            .is_some_and(|primary| primary == peer_name)
            || (zone.is_none() && cfg.mesh.role == MeshRole::Sed && ws_configured);
        let is_hub = all_hub_peers.contains(peer_name) || ws_configured;
        let role_hint = live
            .and_then(|v| v.get("role_hint").or_else(|| v.get("peer_role")))
            .and_then(Value::as_str)
            .map(|s| if s == "router" { "router" } else { "sed" })
            .unwrap_or(if is_hub { "router" } else { "sed" });

        let raw_state = live
            .and_then(|v| v.get("state"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let state = match raw_state.as_deref() {
            Some("ws_connected") => "ws_connected",
            Some("ws_sleeping") => "ws_sleeping",
            Some("standby") => "standby",
            Some("ws_reconnecting") => {
                if cfg.mesh.role == MeshRole::Sed
                    && !is_primary_hub
                    && zone
                        .as_deref()
                        .is_some_and(|z| connected_hub_zones.contains(z))
                {
                    "standby"
                } else {
                    "ws_reconnecting"
                }
            }
            Some("ssh_only") => "ssh_only",
            _ => {
                if ws_configured {
                    if cfg.mesh.role == MeshRole::Sed
                        && !is_primary_hub
                        && zone
                            .as_deref()
                            .is_some_and(|z| connected_hub_zones.contains(z))
                    {
                        "standby"
                    } else {
                        "ws_reconnecting"
                    }
                } else {
                    "ssh_only"
                }
            }
        };

        let peer_node_state = live
            .and_then(|v| v.get("peer_node_state"))
            .and_then(Value::as_str)
            .unwrap_or("ready");

        let rtt_ms = live.and_then(|v| v.get("rtt_ms")).and_then(Value::as_u64);
        let rtt_history_ms: Vec<u64> = live
            .and_then(|v| v.get("rtt_history_ms"))
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_u64).collect())
            .filter(|v: &Vec<u64>| !v.is_empty())
            .unwrap_or_else(|| rtt_ms.into_iter().collect());

        let last_seen_ms = live
            .and_then(|v| v.get("last_seen_ms"))
            .and_then(Value::as_i64);
        let last_error = live
            .and_then(|v| v.get("last_error"))
            .and_then(Value::as_str)
            .map(|s| scrub_secrets(s, web_token))
            .filter(|s| !s.trim().is_empty());

        let outbox_depth = live
            .and_then(|v| v.get("outbox_depth"))
            .and_then(Value::as_u64)
            .map(|n| n as usize)
            .unwrap_or_else(|| {
                outbox_list(state_dir, peer_name, now)
                    .map(|v| v.len())
                    .unwrap_or(0)
            });

        let via_hub = live
            .and_then(|v| v.get("via_hub"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| {
                if state != "ws_connected" {
                    route_by_target
                        .get(peer_name)
                        .and_then(|r| r.via_hub.clone())
                } else {
                    None
                }
            });
        let hop_count = live
            .and_then(|v| v.get("hop_count"))
            .and_then(Value::as_u64)
            .filter(|&n| n > 0)
            .unwrap_or_else(|| {
                if via_hub.is_some() {
                    route_by_target
                        .get(peer_name)
                        .map(|r| r.hop_count.max(2))
                        .unwrap_or(2)
                } else {
                    1
                }
            });

        match state {
            "ws_connected" => connected_count += 1,
            "standby" => standby_count += 1,
            "ws_sleeping" => sleeping_count += 1,
            "ws_reconnecting" => reconnecting_count += 1,
            _ => {}
        }
        outbox_total = outbox_total.saturating_add(outbox_depth);
        if let Some(rtt) = rtt_ms {
            rtt_sum = rtt_sum.saturating_add(rtt);
            rtt_count += 1;
        }

        let telemetry: Option<PeerTelemetry> = live
            .and_then(|v| v.get("telemetry"))
            .and_then(|t| serde_json::from_value::<PeerTelemetry>(t.clone()).ok())
            .or_else(|| {
                if state != "ws_connected" {
                    route_by_target.get(peer_name).and_then(|r| {
                        if cfg.mesh.allow_cross_zone_relay || r.zone == zone {
                            r.telemetry.clone()
                        } else {
                            None
                        }
                    })
                } else {
                    None
                }
            })
            .map(|t| scrub_telemetry(t, web_token));

        peers_json.push(json!({
            "peer": peer_name,
            "zone": zone,
            "role_hint": role_hint,
            "is_primary_hub": is_primary_hub,
            "state": state,
            "peer_node_state": peer_node_state,
            "ws_configured": ws_configured,
            "psk_configured": psk_configured,
            "rtt_ms": rtt_ms,
            "rtt_history_ms": rtt_history_ms,
            "last_seen_ms": last_seen_ms,
            "last_error": last_error,
            "outbox_depth": outbox_depth,
            "via_hub": via_hub,
            "hop_count": hop_count,
            "allow_inbound": pcfg.allow_inbound,
            "allow_outbound": pcfg.allow_outbound,
            "telemetry": telemetry,
        }));

        let edge_state = match state {
            "ws_connected" => "active",
            "standby" => "standby",
            "ws_sleeping" => "sleeping",
            "ws_reconnecting" => "degraded",
            _ => {
                if last_error.is_some() || outbox_depth > 0 {
                    "degraded"
                } else {
                    "standby"
                }
            }
        };
        let (edge_source, edge_kind, edge_hops) = if let Some(ref hub) = via_hub {
            (hub.as_str(), "multi_hop", hop_count.max(2))
        } else if state == "standby" {
            (device_id.as_str(), "standby_failover", 1)
        } else if state == "ssh_only" {
            (device_id.as_str(), "ssh_fallback", 1)
        } else if cfg.mesh.role == MeshRole::Router && role_hint == "router" {
            (device_id.as_str(), "backbone_ws", 1)
        } else {
            (device_id.as_str(), "direct_ws", 1)
        };

        edges_json.push(json!({
            "source": edge_source,
            "target": peer_name,
            "zone": zone,
            "kind": edge_kind,
            "state": edge_state,
            "rtt_ms": rtt_ms,
            "hop_count": edge_hops,
        }));
    }

    // Strict local zone allowlist for route exposure & multi-hop peer discovery.
    // Fail-closed whenever `allow_cross_zone_relay == false`.
    let router_explicit_zones: HashSet<&str> = if cfg.mesh.role == MeshRole::Router {
        cfg.zones
            .iter()
            .filter(|(_, zcfg)| zcfg.hubs.iter().any(|h| h == &device_id))
            .map(|(z, _)| z.as_str())
            .collect()
    } else {
        HashSet::new()
    };
    let allowed_named_zones: HashSet<&str> = zone_entries.keys().map(String::as_str).collect();
    let allows_unzoned = cfg.peers.values().any(|p| p.zone.is_none());
    let is_zone_allowed = |z: Option<&str>| -> bool {
        if cfg.mesh.allow_cross_zone_relay {
            return true;
        }
        if !router_explicit_zones.is_empty() {
            return z.is_some_and(|zn| router_explicit_zones.contains(zn));
        }
        match z {
            Some(zn) => allowed_named_zones.contains(zn),
            None => allows_unzoned,
        }
    };

    // Build top-level `routes` array (ALWAYS an array `[]`, NEVER `null`) and surface
    // intra-zone multi-hop peers discovered via live hubs (strictly enforcing zone isolation).
    let mut routes_json: Vec<Value> = Vec::with_capacity(routes.len());
    let mut seen_route_devices: HashSet<String> = HashSet::new();

    for route in routes {
        if route.target == device_id {
            continue;
        }
        let resolved_via_hub = if route.hop_count <= 1 {
            None
        } else {
            route
                .via_hub
                .clone()
                .or_else(|| {
                    live_peer_map
                        .get(&route.target)
                        .and_then(|v| v.get("via_hub"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .or_else(|| {
                    route.zone.as_deref().and_then(|rz| {
                        zone_entries.get(rz).and_then(|(hubs, _)| {
                            hubs.iter()
                                .find(|h| {
                                    live_peer_map
                                        .get(*h)
                                        .and_then(|v| v.get("state"))
                                        .and_then(Value::as_str)
                                        == Some("ws_connected")
                                })
                                .or_else(|| hubs.first())
                                .cloned()
                        })
                    })
                })
        };

        // Enforce strict zone isolation before exposing any route or discovered peer.
        if !is_zone_allowed(route.zone.as_deref()) {
            continue;
        }
        if let Some(ref hub) = resolved_via_hub {
            if let Some(hub_zone_opt) = peer_zones.get(hub) {
                let hub_zone = hub_zone_opt.as_deref();
                if !cfg.mesh.allow_cross_zone_relay && hub_zone != route.zone.as_deref() {
                    continue;
                }
            }
        }
        if let Some(target_zone_opt) = peer_zones.get(&route.target) {
            if !cfg.mesh.allow_cross_zone_relay
                && target_zone_opt.as_deref() != route.zone.as_deref()
            {
                continue;
            }
        }

        let node_state = route.node_state.as_deref().unwrap_or("ready");
        let clean_route_telemetry = route.telemetry.map(|t| scrub_telemetry(t, web_token));
        if seen_route_devices.insert(route.target.clone()) {
            routes_json.push(json!({
                "device_id": route.target,
                "zone": route.zone,
                "via_hub": resolved_via_hub,
                "hop_count": route.hop_count,
                "node_state": node_state,
                "rtt_ms": route.rtt_ms,
                "telemetry": clean_route_telemetry,
            }));
        }

        if seen_peers.contains(&route.target) {
            continue;
        }
        let Some(via_hub) = resolved_via_hub else {
            continue;
        };
        let eff_zone = route.zone.clone();
        let role_hint = route
            .role_hint
            .as_deref()
            .map(|s| if s == "router" { "router" } else { "sed" })
            .unwrap_or("sed");
        let hop_count = route.hop_count.max(2);
        seen_peers.insert(route.target.clone());
        connected_count += 1;
        if let Some(rtt) = route.rtt_ms {
            rtt_sum = rtt_sum.saturating_add(rtt);
            rtt_count += 1;
        }
        peers_json.push(json!({
            "peer": route.target,
            "zone": eff_zone,
            "role_hint": role_hint,
            "is_primary_hub": false,
            "state": "ws_connected",
            "peer_node_state": node_state,
            "ws_configured": false,
            "psk_configured": false,
            "rtt_ms": route.rtt_ms,
            "rtt_history_ms": route.rtt_ms.into_iter().collect::<Vec<_>>(),
            "last_seen_ms": Value::Null,
            "last_error": Value::Null,
            "outbox_depth": 0,
            "via_hub": via_hub,
            "hop_count": hop_count,
            "allow_inbound": true,
            "allow_outbound": true,
            "telemetry": clean_route_telemetry,
        }));
        edges_json.push(json!({
            "source": via_hub,
            "target": route.target,
            "zone": eff_zone,
            "kind": "multi_hop",
            "state": "active",
            "rtt_ms": route.rtt_ms,
            "hop_count": hop_count,
        }));
    }

    let recent_events = collect_recent_mesh_events(state_dir, web_token);
    let avg_rtt_ms = (rtt_count > 0).then(|| rtt_sum / rtt_count);
    let zone_count = zones_json.len();
    let peer_count = peers_json.len();
    let router_listening =
        cfg.mesh.role == MeshRole::Router && (listen_addr.is_some() || uds_active);

    let payload = json!({
        "schema": 1,
        "device_id": device_id,
        "role": cfg.mesh.role.as_str(),
        "listen_addr": listen_addr,
        "allow_cross_zone_relay": cfg.mesh.allow_cross_zone_relay,
        "local_node_state": local_node_state,
        "uds_active": uds_active,
        "updated_at_ms": updated_at_ms,
        "zones": zones_json,
        "peers": peers_json,
        "edges": edges_json,
        "routes": routes_json,
        "recent_events": recent_events,
        "stats": {
            "zone_count": zone_count,
            "peer_count": peer_count,
            "connected_count": connected_count,
            "standby_count": standby_count,
            "sleeping_count": sleeping_count,
            "outbox_total": outbox_total,
            "avg_rtt_ms": avg_rtt_ms,
        },
    });

    let summary = MeshSummaryStats {
        zone_count,
        peer_count,
        ws_peer_count,
        connected_count,
        standby_count,
        sleeping_count,
        reconnecting_count,
        outbox_total,
        router_listening,
    };
    (payload, summary)
}

/// Build the live `"mesh"` station signal for `GET /api/v1/overview` when Mesh is configured
/// (`mesh.role == router || !peers.is_empty()`). Returns `None` when Mesh is not configured.
pub(crate) fn build_overview_mesh_signal(ctx: &WebContext, cfg: &Config) -> Option<Value> {
    if cfg.mesh.role != MeshRole::Router && cfg.peers.is_empty() {
        return None;
    }
    let tok = ctx.current_token_snapshot();
    let (_, stats) = assemble_mesh_topology(&ctx.state_dir, cfg, &tok);

    let health = if stats.reconnecting_count > 0 || stats.outbox_total > 0 {
        "warn"
    } else if stats.connected_count > 0
        || stats.standby_count > 0
        || stats.sleeping_count > 0
        || stats.router_listening
        || stats.ws_peer_count == 0
    {
        "ok"
    } else {
        "warn"
    };

    let time = if stats.peer_count == 0 && stats.router_listening {
        "监听中".to_string()
    } else if stats.connected_count > 0 {
        format!("{}/{} 在线", stats.connected_count, stats.peer_count)
    } else if stats.reconnecting_count > 0 {
        "重连中".to_string()
    } else if stats.sleeping_count > 0 {
        "休眠缓冲".to_string()
    } else if stats.ws_peer_count == 0 && stats.peer_count > 0 {
        "SSH 待命".to_string()
    } else {
        "待命".to_string()
    };

    let mut summary_parts = Vec::new();
    if stats.peer_count == 0 && stats.router_listening {
        summary_parts.push("Router 监听中 · 0 个对端".to_string());
    } else {
        summary_parts.push(format!(
            "{}/{} 节点在线 · {} 分区",
            stats.connected_count, stats.peer_count, stats.zone_count
        ));
    }
    if stats.reconnecting_count > 0 {
        summary_parts.push(format!("{} 重连中", stats.reconnecting_count));
    }
    if stats.outbox_total > 0 {
        summary_parts.push(format!("队列 {}", stats.outbox_total));
    }
    let badge = if stats.outbox_total > 0 {
        json!(format!("待发 {}", stats.outbox_total))
    } else if stats.reconnecting_count > 0 {
        json!("重连中")
    } else {
        Value::Null
    };

    Some(json!({
        "id": "mesh",
        "name": "Mesh 互联",
        "health": health,
        "time": time,
        "summary": summary_parts.join(" · "),
        "badge": badge,
        "target_hub": "mesh",
    }))
}

/// `GET /api/v1/mesh/topology`
pub fn handle_mesh_topology(ctx: &WebContext) -> WebResponse {
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    let tok = ctx.current_token_snapshot();
    let (payload, _) = assemble_mesh_topology(&ctx.state_dir, &cfg, &tok);
    ctx.json_ok(payload)
}

#[derive(Debug, Deserialize)]
struct MeshPingInput {
    peer: String,
}

/// `POST /api/v1/mesh/ping`
pub fn handle_mesh_ping(ctx: &WebContext, body: &[u8]) -> WebResponse {
    let input: MeshPingInput = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
    };
    let peer = input.peer.trim();
    if let Err(e) = validate_slug(peer) {
        return ctx.json_error(400, "invalid_peer", &format!("Invalid peer slug: {e}"));
    }
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    if !cfg.peers.contains_key(peer) {
        return ctx.json_error(
            404,
            "unknown_peer",
            &format!("Peer `{peer}` is not configured in `[peers]`"),
        );
    }

    let tok = ctx.current_token_snapshot();
    match crate::cmd::mesh_supervisor::call_local_mesh_uds(
        &ctx.state_dir,
        &LocalMeshRequest::Ping {
            peer: peer.to_string(),
        },
        MESH_UDS_RPC_TIMEOUT,
    ) {
        Some(LocalMeshResponse::Pong {
            peer: pong_peer,
            rtt_ms,
            zone,
            peer_state,
        }) => ctx.json_ok(json!({
            "ok": true,
            "peer": pong_peer,
            "rtt_ms": rtt_ms,
            "zone": zone,
            "peer_state": peer_state,
            "transport": "ws",
        })),
        Some(LocalMeshResponse::NotConnected { reason }) => ctx.json_ok(json!({
            "ok": false,
            "peer": peer,
            "reason": scrub_secrets(&reason, &tok),
            "transport": "offline",
        })),
        Some(LocalMeshResponse::Error { message }) => ctx.json_ok(json!({
            "ok": false,
            "peer": peer,
            "reason": scrub_secrets(&message, &tok),
            "transport": "offline",
        })),
        Some(_) => ctx.json_ok(json!({
            "ok": false,
            "peer": peer,
            "reason": "Unexpected response from local mesh daemon",
            "transport": "offline",
        })),
        None => ctx.json_ok(json!({
            "ok": false,
            "peer": peer,
            "reason": "Mesh daemon UDS is not active on this machine",
            "transport": "offline",
        })),
    }
}

#[derive(Debug, Default, Deserialize)]
struct MeshFlushInput {
    #[serde(default)]
    peer: Option<String>,
}

/// `POST /api/v1/mesh/flush`
pub fn handle_mesh_flush(ctx: &WebContext, body: &[u8]) -> WebResponse {
    let input: MeshFlushInput = if body.is_empty() {
        MeshFlushInput::default()
    } else {
        match serde_json::from_slice(body) {
            Ok(v) => v,
            Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
        }
    };
    let peer = match input
        .peer
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => {
            if let Err(e) = validate_slug(raw) {
                return ctx.json_error(400, "invalid_peer", &format!("Invalid peer slug: {e}"));
            }
            let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
            if !cfg.peers.contains_key(raw) {
                return ctx.json_error(
                    404,
                    "unknown_peer",
                    &format!("Peer `{raw}` is not configured in `[peers]`"),
                );
            }
            Some(raw.to_string())
        }
        None => None,
    };

    let tok = ctx.current_token_snapshot();
    match crate::cmd::mesh_supervisor::call_local_mesh_uds(
        &ctx.state_dir,
        &LocalMeshRequest::Flush { peer },
        MESH_UDS_RPC_TIMEOUT,
    ) {
        Some(LocalMeshResponse::Flushed {
            delivered,
            buffered,
        }) => ctx.json_ok(json!({
            "ok": true,
            "delivered": delivered,
            "buffered": buffered,
        })),
        Some(LocalMeshResponse::NotConnected { reason }) => ctx.json_ok(json!({
            "ok": false,
            "delivered": 0,
            "buffered": 0,
            "reason": scrub_secrets(&reason, &tok),
        })),
        Some(LocalMeshResponse::Error { message }) => ctx.json_ok(json!({
            "ok": false,
            "delivered": 0,
            "buffered": 0,
            "reason": scrub_secrets(&message, &tok),
        })),
        Some(_) => ctx.json_ok(json!({
            "ok": false,
            "delivered": 0,
            "buffered": 0,
            "reason": "Unexpected response from local mesh daemon",
        })),
        None => ctx.json_ok(json!({
            "ok": false,
            "delivered": 0,
            "buffered": 0,
            "reason": "Mesh daemon UDS is not active on this machine",
        })),
    }
}

/// Fail-closed zone isolation check for local Web Console peer RPCs on a Router.
fn check_local_peer_zone_access(cfg: &Config, peer_cfg: &PeerConfig) -> Result<(), String> {
    if cfg.mesh.allow_cross_zone_relay || cfg.mesh.role != MeshRole::Router {
        return Ok(());
    }
    let local_device = cfg.mesh.effective_device_id();
    let router_explicit_zones: HashSet<&str> = cfg
        .zones
        .iter()
        .filter(|(_, zcfg)| zcfg.hubs.iter().any(|h| h == &local_device))
        .map(|(z, _)| z.as_str())
        .collect();
    if router_explicit_zones.is_empty() {
        return Ok(());
    }
    match peer_cfg.zone.as_deref() {
        Some(z) if router_explicit_zones.contains(z) => Ok(()),
        other => Err(format!(
            "Cross-zone access to zone `{}` is blocked on router `{local_device}` (`allow_cross_zone_relay = false`)",
            other.unwrap_or("<none>")
        )),
    }
}

/// `GET /api/v1/mesh/peers/<peer>/sessions` (optional `?all=1` or `?all=true`)
pub fn handle_mesh_peer_sessions(ctx: &WebContext, raw_peer: &str, query: &str) -> WebResponse {
    let peer = raw_peer.trim();
    if let Err(e) = validate_slug(peer) {
        return ctx.json_error(400, "invalid_peer", &format!("Invalid peer slug: {e}"));
    }
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    let Some(peer_cfg) = cfg.peers.get(peer) else {
        return ctx.json_error(
            404,
            "unknown_peer",
            &format!("Peer `{peer}` is not configured in `[peers]`"),
        );
    };
    if let Err(msg) = check_local_peer_zone_access(&cfg, peer_cfg) {
        return ctx.json_error(403, "cross_zone_forbidden", &msg);
    }

    let include_all = url_query_param(query, "all")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true"))
        .unwrap_or(false);

    let tok = ctx.current_token_snapshot();
    match crate::cmd::mesh_supervisor::call_local_mesh_uds(
        &ctx.state_dir,
        &LocalMeshRequest::ListSessions {
            peer: peer.to_string(),
            include_all,
        },
        MESH_UDS_RPC_TIMEOUT,
    ) {
        Some(LocalMeshResponse::Sessions {
            peer: resp_peer,
            zone,
            rtt_ms,
            hop_count,
            via_hub,
            sessions,
        }) => ctx.json_ok(json!({
            "ok": true,
            "peer": resp_peer,
            "zone": zone.or_else(|| peer_cfg.zone.clone()),
            "transport": "ws",
            "rtt_ms": rtt_ms,
            "hop_count": hop_count,
            "via_hub": via_hub,
            "sessions": sessions,
        })),
        Some(LocalMeshResponse::NotConnected { reason }) => ctx.json_ok(json!({
            "ok": false,
            "peer": peer,
            "zone": peer_cfg.zone,
            "transport": "none",
            "rtt_ms": Value::Null,
            "hop_count": 0,
            "via_hub": Value::Null,
            "sessions": [],
            "error": scrub_secrets(&reason, &tok),
        })),
        Some(LocalMeshResponse::Error { message }) => ctx.json_ok(json!({
            "ok": false,
            "peer": peer,
            "zone": peer_cfg.zone,
            "transport": "none",
            "rtt_ms": Value::Null,
            "hop_count": 0,
            "via_hub": Value::Null,
            "sessions": [],
            "error": scrub_secrets(&message, &tok),
        })),
        Some(_) => ctx.json_ok(json!({
            "ok": false,
            "peer": peer,
            "zone": peer_cfg.zone,
            "transport": "none",
            "rtt_ms": Value::Null,
            "hop_count": 0,
            "via_hub": Value::Null,
            "sessions": [],
            "error": "Unexpected response from local mesh daemon",
        })),
        None => ctx.json_ok(json!({
            "ok": false,
            "peer": peer,
            "zone": peer_cfg.zone,
            "transport": "none",
            "rtt_ms": Value::Null,
            "hop_count": 0,
            "via_hub": Value::Null,
            "sessions": [],
            "error": "Mesh daemon UDS is not active on this machine",
        })),
    }
}

#[derive(Debug, Deserialize)]
struct MeshPeerSendInput {
    slot: String,
    body: String,
    #[serde(default)]
    urgent: bool,
}

/// `POST /api/v1/mesh/peers/<peer>/send` (Host and Steward; protected by Host + Origin/SFS + CSRF gate)
pub fn handle_mesh_peer_send(ctx: &WebContext, raw_peer: &str, body: &[u8]) -> WebResponse {
    let peer = raw_peer.trim();
    if let Err(e) = validate_slug(peer) {
        return ctx.json_error(400, "invalid_peer", &format!("Invalid peer slug: {e}"));
    }
    let cfg = Config::load_from(&ctx.cfg_path).unwrap_or_default();
    let Some(peer_cfg) = cfg.peers.get(peer) else {
        return ctx.json_error(
            404,
            "unknown_peer",
            &format!("Peer `{peer}` is not configured in `[peers]`"),
        );
    };
    if let Err(msg) = check_local_peer_zone_access(&cfg, peer_cfg) {
        return ctx.json_error(403, "cross_zone_forbidden", &msg);
    }
    if !peer_cfg.allow_outbound {
        return ctx.json_error(
            403,
            "outbound_denied",
            &format!("Outbound delivery to peer `{peer}` is disabled (`allow_outbound = false`)"),
        );
    }

    let input: MeshPeerSendInput = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => return ctx.json_error(400, "invalid_json", &format!("Invalid JSON: {e}")),
    };

    let slot = input.slot.trim();
    if slot.is_empty()
        || slot.chars().count() > MAX_WEB_SEND_SLOT_CHARS
        || slot.len() > MAX_WEB_SEND_SLOT_CHARS
        || slot.chars().any(char::is_control)
        || slot == "."
        || slot == ".."
        || slot.contains("..")
        || slot.contains('/')
        || slot.contains('\\')
        || slot.contains(':')
    {
        return ctx.json_error(
            400,
            "invalid_slot",
            "Target slot must be 1..=128 characters without control characters, `:`, `/`, `\\`, or `..`",
        );
    }

    let msg_body = input.body.trim();
    if msg_body.is_empty() || msg_body.chars().count() > MAX_WEB_SEND_BODY_CHARS {
        return ctx.json_error(
            400,
            "invalid_body",
            "Message body must be 1..=4000 non-whitespace characters",
        );
    }

    let now = now_ms();
    let priority = if input.urgent {
        SlotMessagePriority::Urgent
    } else {
        SlotMessagePriority::Normal
    };
    let envelope = match build_remote_envelope(
        &cfg,
        peer,
        peer_cfg,
        None,
        "web-console".to_string(),
        slot.to_string(),
        msg_body.to_string(),
        priority,
        None,
        None,
        None,
        now,
    ) {
        Ok(env) => env,
        Err(e) => {
            return ctx.json_error(400, "invalid_envelope", &format!("Invalid envelope: {e}"));
        }
    };

    let tok = ctx.current_token_snapshot();
    match send_remote_envelope_ws_or_outbox(&ctx.state_dir, peer, envelope, now) {
        Ok(WebPeerSendOutcome::Sent {
            message_id,
            delivered,
            queued,
            transport,
            rtt_ms,
            delivery_status,
        }) => ctx.json_ok(json!({
            "ok": true,
            "peer": peer,
            "slot": slot,
            "message_id": message_id,
            "delivered": delivered,
            "queued": queued,
            "transport": transport,
            "rtt_ms": rtt_ms,
            "delivery_status": delivery_status,
        })),
        Ok(WebPeerSendOutcome::Rejected {
            code,
            reason,
            message_id,
        }) => {
            let status = if (400..=599).contains(&code) {
                code
            } else {
                400
            };
            let clean_reason = scrub_secrets(&reason, &tok);
            ctx.json_status(
                status,
                json!({
                    "ok": false,
                    "error": clean_reason,
                    "code": clean_reason,
                    "message": format!("Peer `{peer}` rejected message ({code}): {clean_reason}"),
                    "peer": peer,
                    "slot": slot,
                    "message_id": message_id,
                }),
            )
        }
        Err(e) => ctx.json_error(
            500,
            "send_failed",
            &format!(
                "Failed sending mesh message: {}",
                scrub_secrets(&e.to_string(), &tok)
            ),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize};
    use std::sync::{Arc, Mutex};

    use moss_core::mesh_p2p::{
        save_peer_psk, write_runtime_status, NodeReadiness, PeerLinkState, PeerRuntimeStatus,
        PeerTelemetry, RouteAdvertEntry, RUNTIME_STATUS_SCHEMA,
    };
    use moss_core::moss::act::audit_path;

    use crate::cmd::web::auth::AuthState;

    fn make_ctx(dir: &Path, config_toml: &str) -> WebContext {
        let state_dir = dir.join("state");
        let cfg_path = dir.join("config.toml");
        std::fs::create_dir_all(&state_dir).unwrap();
        std::fs::write(&cfg_path, config_toml).unwrap();
        WebContext {
            state_dir,
            cfg_path,
            port: 17420,
            auth: Mutex::new(AuthState::new("deadbeef".repeat(8))),
            auth_epoch: AtomicU64::new(0),
            web_stop: Arc::new(AtomicBool::new(false)),
            daemon_stop: Arc::new(AtomicBool::new(false)),
            sse_active: Arc::new(AtomicUsize::new(0)),
            sse_workers: Arc::new(Mutex::new(Vec::new())),
        }
    }

    #[test]
    fn mesh_topology_builds_zones_peers_edges_stats_and_never_leaks_psk() {
        let _psk_env_guard = crate::cmd::mesh_supervisor::MESH_PSKS_ENV_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let cfg_toml = r#"
[mesh]
device_id = "laptop-a"
role = "sed"

[zones.home]
hubs = ["hub-home-primary", "hub-home-backup"]
allow_intra_zone_failover = true

[zones.office]
hubs = ["hub-office"]
allow_intra_zone_failover = false

[peers.hub-home-primary]
ssh_host = "100.64.0.10"
zone = "home"
ws_url = "ws://100.64.0.10:17421/mesh"

[peers.hub-home-backup]
ssh_host = "100.64.0.11"
zone = "home"
ws_url = "ws://100.64.0.11:17421/mesh"

[peers.hub-office]
ssh_host = "100.64.0.20"
zone = "office"
ws_url = "ws://100.64.0.20:17421/mesh"
"#;
        let ctx = make_ctx(dir.path(), cfg_toml);
        let cfg = Config::load_from(&ctx.cfg_path).unwrap();

        // Store PSK in private file fallback (never touches real macOS Keychain).
        let psk_secret = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let store = PrivateMeshPskFileStore::new(ctx.state_dir.join("mesh/psks.json"));
        save_peer_psk(
            &store,
            "hub-home-primary",
            &cfg.peers["hub-home-primary"],
            psk_secret,
        )
        .unwrap();

        // Persist runtime-status snapshot.
        let snap = MeshRuntimeStatus {
            schema: RUNTIME_STATUS_SCHEMA,
            device_id: "laptop-a".into(),
            role: MeshRole::Sed,
            listen_addr: None,
            allow_cross_zone_relay: false,
            local_node_state: NodeReadiness::Ready,
            uds_active: true,
            updated_at_ms: 1_700_000_000_000,
            peers: vec![
                PeerRuntimeStatus {
                    peer: "hub-home-primary".into(),
                    zone: Some("home".into()),
                    state: PeerLinkState::WsConnected,
                    peer_node_state: NodeReadiness::Ready,
                    rtt_ms: Some(10),
                    rtt_history_ms: vec![12, 10],
                    via_hub: None,
                    hop_count: 1,
                    last_seen_ms: Some(1_700_000_000_000),
                    last_error: None,
                    outbox_depth: 0,
                    telemetry: Some(PeerTelemetry {
                        app_version: Some("0.4.1-dev.81".into()),
                        moss_name: Some("HubMoss".into()),
                        host_mode: true,
                        running_sessions: 3,
                        slack_connected: true,
                    }),
                },
                PeerRuntimeStatus {
                    peer: "hub-home-backup".into(),
                    zone: Some("home".into()),
                    state: PeerLinkState::Standby,
                    peer_node_state: NodeReadiness::Ready,
                    rtt_ms: None,
                    rtt_history_ms: Vec::new(),
                    via_hub: None,
                    hop_count: 1,
                    last_seen_ms: None,
                    last_error: None,
                    outbox_depth: 0,
                    telemetry: None,
                },
                PeerRuntimeStatus {
                    peer: "hub-office".into(),
                    zone: Some("office".into()),
                    state: PeerLinkState::WsConnected,
                    peer_node_state: NodeReadiness::Ready,
                    rtt_ms: Some(14),
                    rtt_history_ms: vec![14],
                    via_hub: None,
                    hop_count: 1,
                    last_seen_ms: Some(1_700_000_000_000),
                    last_error: None,
                    outbox_depth: 0,
                    telemetry: None,
                },
            ],
            routes: Vec::new(),
        };
        write_runtime_status(&ctx.state_dir, &snap).unwrap();

        // Seed audit.jsonl with mesh-ingress, mesh-egress, and unrelated entries.
        let audit_lines = [
            json!({
                "schema": 1,
                "at": "2026-12-20T07:00:00Z",
                "by": "moss",
                "action": "inspect",
                "outcome": "done",
                "message": "non-mesh event must be filtered out"
            }),
            json!({
                "schema": 1,
                "at": "2026-12-20T07:01:00Z",
                "by": "mesh-ingress",
                "action": "mesh_ingress_accept",
                "outcome": "accepted",
                "message": "delivered via ws tunnel",
                "from_device": "hub-home-primary",
                "to_slot": "dev-slot"
            }),
            json!({
                "schema": 1,
                "at": "2026-12-20T07:02:00Z",
                "by": "mesh-egress",
                "action": "mesh_egress_queued",
                "outcome": "queued",
                "message": "peer unreachable; queued in local outbox",
                "peer": "hub-office",
                "to_slot": "moss"
            }),
        ];
        std::fs::write(
            audit_path(&ctx.state_dir),
            audit_lines
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
                + "\n",
        )
        .unwrap();

        let resp = handle_mesh_topology(&ctx);
        assert_eq!(resp.status, 200);
        let raw_text = String::from_utf8_lossy(&resp.body);
        assert!(
            !raw_text.contains(psk_secret),
            "PSK secret MUST NEVER appear in /api/v1/mesh/topology response!"
        );

        let body: Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(body["schema"], 1);
        assert_eq!(body["device_id"], "laptop-a");
        assert_eq!(body["role"], "sed");
        assert_eq!(body["allow_cross_zone_relay"], false);
        assert_eq!(body["local_node_state"], "ready");
        assert_eq!(body["uds_active"], true);

        let zones = body["zones"].as_array().unwrap();
        assert_eq!(zones.len(), 2);

        let peers = body["peers"].as_array().unwrap();
        assert_eq!(peers.len(), 3);
        let primary = peers
            .iter()
            .find(|p| p["peer"] == "hub-home-primary")
            .unwrap();
        assert_eq!(primary["is_primary_hub"], true);
        assert_eq!(primary["role_hint"], "router");
        assert_eq!(primary["state"], "ws_connected");
        assert_eq!(primary["ws_configured"], true);
        assert_eq!(primary["rtt_ms"], 10);
        assert_eq!(primary["rtt_history_ms"], json!([12, 10]));
        assert_eq!(primary["psk_configured"], true);
        assert_eq!(primary["telemetry"]["app_version"], "0.4.1-dev.81");
        assert_eq!(primary["telemetry"]["moss_name"], "HubMoss");
        assert_eq!(primary["telemetry"]["host_mode"], true);
        assert_eq!(primary["telemetry"]["running_sessions"], 3);
        assert_eq!(primary["telemetry"]["slack_connected"], true);

        let backup = peers
            .iter()
            .find(|p| p["peer"] == "hub-home-backup")
            .unwrap();
        assert_eq!(backup["is_primary_hub"], false);
        assert_eq!(backup["state"], "standby");
        assert!(backup["telemetry"].is_null());

        // Top-level `routes` MUST always be an array `[]` (never null).
        let routes = body["routes"]
            .as_array()
            .expect("routes must always be a JSON array");
        assert!(routes.is_empty());

        let edges = body["edges"].as_array().unwrap();
        assert_eq!(edges.len(), 3);
        let backup_edge = edges
            .iter()
            .find(|e| e["target"] == "hub-home-backup")
            .unwrap();
        assert_eq!(backup_edge["kind"], "standby_failover");
        assert_eq!(backup_edge["state"], "standby");

        let stats = &body["stats"];
        assert_eq!(stats["zone_count"], 2);
        assert_eq!(stats["peer_count"], 3);
        assert_eq!(stats["connected_count"], 2);
        assert_eq!(stats["standby_count"], 1);
        assert_eq!(stats["sleeping_count"], 0);
        assert_eq!(stats["outbox_total"], 0);
        assert_eq!(stats["avg_rtt_ms"], 12);

        let events = body["recent_events"].as_array().unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["direction"], "out");
        assert_eq!(events[0]["transport"], "queued");
        assert_eq!(events[0]["outcome"], "queued");
        assert_eq!(events[1]["direction"], "in");
        assert_eq!(events[1]["transport"], "ws");
        assert_eq!(events[1]["outcome"], "accepted");

        // Overview mesh signal reports `ok` when connected + standby with 0 outbox.
        let sig = build_overview_mesh_signal(&ctx, &cfg).expect("mesh signal present");
        assert_eq!(sig["id"], "mesh");
        assert_eq!(sig["health"], "ok");
    }

    #[test]
    fn mesh_ping_and_flush_validate_inputs_and_handle_offline_uds() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_toml = r#"
[mesh]
device_id = "node-a"
role = "sed"

[peers.hub-a]
ssh_host = "100.64.0.10"
zone = "home"
ws_url = "ws://100.64.0.10:17421/mesh"
"#;
        let ctx = make_ctx(dir.path(), cfg_toml);

        // Invalid slug -> 400
        let bad = handle_mesh_ping(&ctx, br#"{"peer":"../evil"}"#);
        assert_eq!(bad.status, 400);

        // Unconfigured peer -> 404
        let missing = handle_mesh_ping(&ctx, br#"{"peer":"hub-missing"}"#);
        assert_eq!(missing.status, 404);

        // Configured peer with offline UDS -> calm HTTP 200 ok=false
        let offline_ping = handle_mesh_ping(&ctx, br#"{"peer":"hub-a"}"#);
        assert_eq!(offline_ping.status, 200);
        let ping_json: Value = serde_json::from_slice(&offline_ping.body).unwrap();
        assert_eq!(ping_json["ok"], false);
        assert_eq!(ping_json["peer"], "hub-a");
        assert_eq!(ping_json["transport"], "offline");

        // Flush with empty body and offline UDS -> calm HTTP 200 ok=false
        let offline_flush = handle_mesh_flush(&ctx, b"");
        assert_eq!(offline_flush.status, 200);
        let flush_json: Value = serde_json::from_slice(&offline_flush.body).unwrap();
        assert_eq!(flush_json["ok"], false);
        assert_eq!(flush_json["delivered"], 0);
        assert_eq!(flush_json["buffered"], 0);
    }

    #[test]
    fn mesh_topology_populates_top_level_routes_and_enforces_strict_zone_isolation() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_toml = r#"
[mesh]
device_id = "office-hub-1"
role = "router"
listen_addr = "100.64.0.20:17421"
allow_cross_zone_relay = false

[zones.office]
hubs = ["office-hub-1", "office-hub-2"]

[peers.office-hub-2]
ssh_host = "100.64.0.21"
zone = "office"
ws_url = "ws://100.64.0.21:17421/mesh"
"#;
        let ctx = make_ctx(dir.path(), cfg_toml);

        // Seed runtime-status with:
        // - 1-hop intra-zone route `office-hub-2`
        // - 2-hop intra-zone route `office-hub-3` via `office-hub-2`
        // - Cross-zone route `home-hub` (zone = "home") -> MUST be filtered out!
        // - Unzoned route `rogue-node` (zone = None) -> MUST be filtered out!
        let snap = MeshRuntimeStatus {
            schema: RUNTIME_STATUS_SCHEMA,
            device_id: "office-hub-1".into(),
            role: MeshRole::Router,
            listen_addr: Some("100.64.0.20:17421".into()),
            allow_cross_zone_relay: false,
            local_node_state: NodeReadiness::Ready,
            uds_active: true,
            updated_at_ms: 1_750_000_000_000,
            peers: vec![PeerRuntimeStatus {
                peer: "office-hub-2".into(),
                zone: Some("office".into()),
                state: PeerLinkState::WsConnected,
                peer_node_state: NodeReadiness::Ready,
                rtt_ms: Some(5),
                rtt_history_ms: vec![5],
                via_hub: None,
                hop_count: 1,
                last_seen_ms: Some(1_750_000_000_000),
                last_error: None,
                outbox_depth: 0,
                telemetry: None,
            }],
            routes: vec![
                RouteAdvertEntry {
                    device_id: "office-hub-2".into(),
                    zone: Some("office".into()),
                    via_hub: None,
                    hop_count: 1,
                    node_state: NodeReadiness::Ready,
                    rtt_ms: Some(5),
                    telemetry: None,
                },
                RouteAdvertEntry {
                    device_id: "office-hub-3".into(),
                    zone: Some("office".into()),
                    via_hub: Some("office-hub-2".into()),
                    hop_count: 2,
                    node_state: NodeReadiness::Ready,
                    rtt_ms: Some(12),
                    telemetry: None,
                },
                RouteAdvertEntry {
                    device_id: "home-hub".into(),
                    zone: Some("home".into()),
                    via_hub: Some("office-hub-2".into()),
                    hop_count: 2,
                    node_state: NodeReadiness::Ready,
                    rtt_ms: Some(9),
                    telemetry: None,
                },
                RouteAdvertEntry {
                    device_id: "rogue-node".into(),
                    zone: None,
                    via_hub: Some("office-hub-2".into()),
                    hop_count: 2,
                    node_state: NodeReadiness::Ready,
                    rtt_ms: Some(7),
                    telemetry: None,
                },
            ],
        };
        write_runtime_status(&ctx.state_dir, &snap).unwrap();

        let resp = handle_mesh_topology(&ctx);
        assert_eq!(resp.status, 200);
        let raw = String::from_utf8_lossy(&resp.body);
        assert!(
            !raw.contains("home-hub") && !raw.contains("rogue-node"),
            "cross-zone or unzoned routes MUST NEVER leak when allow_cross_zone_relay == false: {raw}"
        );

        let body: Value = serde_json::from_slice(&resp.body).unwrap();
        let routes = body["routes"].as_array().expect("routes array");
        assert_eq!(routes.len(), 2);

        let r1 = routes
            .iter()
            .find(|r| r["device_id"] == "office-hub-2")
            .expect("1-hop route present");
        assert_eq!(r1["zone"], "office");
        assert!(r1["via_hub"].is_null());
        assert_eq!(r1["hop_count"], 1);
        assert_eq!(r1["node_state"], "ready");
        assert_eq!(r1["rtt_ms"], 5);

        let r2 = routes
            .iter()
            .find(|r| r["device_id"] == "office-hub-3")
            .expect("2-hop route present");
        assert_eq!(r2["zone"], "office");
        assert_eq!(r2["via_hub"], "office-hub-2");
        assert_eq!(r2["hop_count"], 2);
        assert_eq!(r2["node_state"], "ready");
        assert_eq!(r2["rtt_ms"], 12);
    }

    #[test]
    fn mesh_peer_sessions_and_send_enforce_validation_zone_policy_and_live_ws_or_outbox() {
        let _psk_env_guard = crate::cmd::mesh_supervisor::MESH_PSKS_ENV_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let cfg_toml = r#"
[mesh]
device_id = "office-hub-1"
role = "router"
listen_addr = "127.0.0.1:0"
allow_cross_zone_relay = false

[zones.office]
hubs = ["office-hub-1", "office-hub-2"]

[peers.office-hub-2]
ssh_host = "100.64.0.21"
zone = "office"
ws_url = "ws://100.64.0.21:17421/mesh"
allow_outbound = true

[peers.office-readonly]
ssh_host = "100.64.0.22"
zone = "office"
allow_outbound = false

[peers.home-hub]
ssh_host = "100.64.0.10"
zone = "home"
ws_url = "ws://100.64.0.10:17421/mesh"
allow_outbound = true
"#;
        let ctx = make_ctx(dir.path(), cfg_toml);

        // 1. Invalid slug -> 400, unknown peer -> 404, cross-zone on Router -> 403.
        assert_eq!(handle_mesh_peer_sessions(&ctx, "../evil", "").status, 400);
        assert_eq!(handle_mesh_peer_sessions(&ctx, "missing", "").status, 404);
        assert_eq!(handle_mesh_peer_sessions(&ctx, "home-hub", "").status, 403);

        // 2. Offline intra-zone peer -> calm HTTP 200 ok=false transport="none".
        let off_sess = handle_mesh_peer_sessions(&ctx, "office-hub-2", "all=1");
        assert_eq!(off_sess.status, 200);
        let sj: Value = serde_json::from_slice(&off_sess.body).unwrap();
        assert_eq!(sj["ok"], false);
        assert_eq!(sj["peer"], "office-hub-2");
        assert_eq!(sj["zone"], "office");
        assert_eq!(sj["transport"], "none");
        assert!(sj["rtt_ms"].is_null());
        assert_eq!(sj["hop_count"], 0);
        assert!(sj["via_hub"].is_null());
        assert_eq!(sj["sessions"], json!([]));
        assert!(sj["error"].as_str().is_some_and(|s| !s.is_empty()));

        // 3. POST /send validations: bad slug 400, unknown 404, cross-zone 403, allow_outbound=false 403.
        assert_eq!(
            handle_mesh_peer_send(&ctx, "../evil", br#"{"slot":"moss","body":"hi"}"#).status,
            400
        );
        assert_eq!(
            handle_mesh_peer_send(&ctx, "missing", br#"{"slot":"moss","body":"hi"}"#).status,
            404
        );
        assert_eq!(
            handle_mesh_peer_send(&ctx, "home-hub", br#"{"slot":"moss","body":"hi"}"#).status,
            403
        );
        assert_eq!(
            handle_mesh_peer_send(&ctx, "office-readonly", br#"{"slot":"moss","body":"hi"}"#)
                .status,
            403
        );
        // Invalid slot & body -> 400
        assert_eq!(
            handle_mesh_peer_send(&ctx, "office-hub-2", br#"{"slot":"","body":"hi"}"#).status,
            400
        );
        assert_eq!(
            handle_mesh_peer_send(&ctx, "office-hub-2", br#"{"slot":"../bad","body":"hi"}"#).status,
            400
        );
        assert_eq!(
            handle_mesh_peer_send(&ctx, "office-hub-2", br#"{"slot":"moss","body":"   "}"#).status,
            400
        );
        let too_long_body = serde_json::to_vec(&json!({
            "slot": "moss",
            "body": "x".repeat(4001),
        }))
        .unwrap();
        assert_eq!(
            handle_mesh_peer_send(&ctx, "office-hub-2", &too_long_body).status,
            400
        );

        // 4. Offline valid send -> queues cleanly in Outbox (HTTP 200 transport="outbox").
        let queued_resp = handle_mesh_peer_send(
            &ctx,
            "office-hub-2",
            br#"{"slot":"moss","body":"check nightly","urgent":true}"#,
        );
        assert_eq!(queued_resp.status, 200);
        let qj: Value = serde_json::from_slice(&queued_resp.body).unwrap();
        assert_eq!(qj["ok"], true);
        assert_eq!(qj["peer"], "office-hub-2");
        assert_eq!(qj["slot"], "moss");
        assert_eq!(qj["delivered"], false);
        assert_eq!(qj["queued"], true);
        assert_eq!(qj["transport"], "outbox");
        assert!(qj["rtt_ms"].is_null());
        assert_eq!(qj["delivery_status"], "queued_outbox");
        let queued_items = outbox_list(&ctx.state_dir, "office-hub-2", now_ms()).unwrap();
        assert_eq!(queued_items.len(), 1);
        assert_eq!(queued_items[0].from_slot, "web-console");
        assert_eq!(queued_items[0].priority, SlotMessagePriority::Urgent);
        assert_eq!(queued_items[0].text, "check nightly");
    }

    #[test]
    fn mesh_peer_sessions_and_send_deliver_live_over_ws_and_never_leak_psk() {
        use moss_core::event::{Context as EvContext, Event, StartSource};
        use moss_core::mesh_p2p::{generate_random_hex, MESH_PSKS_FILE_ENV};
        use moss_core::registry::Registry;
        use std::time::Instant;

        let _psk_env_guard = crate::cmd::mesh_supervisor::MESH_PSKS_ENV_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let hub_state = dir.path().join("hub-state");
        let sed_state = dir.path().join("sed-state");
        std::fs::create_dir_all(&hub_state).unwrap();
        std::fs::create_dir_all(&sed_state).unwrap();

        // Seed a live running session on hub-a.
        {
            let mut reg = Registry::open(&hub_state.join("registry.db")).unwrap();
            let ev_ctx = EvContext {
                pid: None,
                pid_start: None,
                tmux: None,
                launch_args: None,
                provider: None,
                now_ms: now_ms(),
            };
            reg.apply(
                &Event::Start {
                    source: StartSource::Startup,
                    session_id: "hub-sess-1".into(),
                    cwd: "/tmp/workspace/service-api".into(),
                    title: Some("api-dev".into()),
                    transcript_path: None,
                },
                &ev_ctx,
            )
            .unwrap();
        }

        let psks_file = dir.path().join("api-mesh-psks.json");
        let psk_secret = generate_random_hex(32).unwrap();
        let store = moss_core::slack::keychain::FileSecretStore::new(psks_file.clone());
        store.set("link:web-ws", &psk_secret).unwrap();
        std::env::set_var(MESH_PSKS_FILE_ENV, &psks_file);

        let hub_cfg_path = dir.path().join("hub.toml");
        std::fs::write(
            &hub_cfg_path,
            r#"
[mesh]
device_id = "hub-a"
role = "router"
listen_addr = "127.0.0.1:0"

[peers.laptop-a]
ssh_host = "127.0.0.1"
zone = "home"
keychain_ref = "link:web-ws"
allow_inbound = true
"#,
        )
        .unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let noop = |_: &str| {};
        let mut hub = crate::cmd::mesh_supervisor::MeshSupervisor::new(
            hub_state.clone(),
            hub_cfg_path,
            Arc::clone(&stop),
        );
        hub.tick(Instant::now(), false, &noop);
        let addr = read_runtime_status(&hub_state)
            .and_then(|s| s.listen_addr)
            .expect("hub bound");

        let sed_cfg_path = dir.path().join("sed.toml");
        std::fs::write(
            &sed_cfg_path,
            format!(
                r#"
[mesh]
device_id = "laptop-a"
role = "sed"

[peers.hub-a]
ssh_host = "127.0.0.1"
zone = "home"
ws_url = "ws://{addr}/mesh"
keychain_ref = "link:web-ws"
allow_outbound = true
"#
            ),
        )
        .unwrap();
        let mut sed = crate::cmd::mesh_supervisor::MeshSupervisor::new(
            sed_state.clone(),
            sed_cfg_path.clone(),
            Arc::clone(&stop),
        );
        sed.tick(Instant::now(), false, &noop);

        // Wait for WS connection.
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if read_runtime_status(&sed_state).is_some_and(|st| {
                st.peers
                    .iter()
                    .any(|p| p.peer == "hub-a" && p.state == PeerLinkState::WsConnected)
            }) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }

        let ctx = WebContext {
            state_dir: sed_state.clone(),
            cfg_path: sed_cfg_path,
            port: 17420,
            auth: Mutex::new(AuthState::new("deadbeef".repeat(8))),
            auth_epoch: AtomicU64::new(0),
            web_stop: Arc::new(AtomicBool::new(false)),
            daemon_stop: Arc::new(AtomicBool::new(false)),
            sse_active: Arc::new(AtomicUsize::new(0)),
            sse_workers: Arc::new(Mutex::new(Vec::new())),
        };

        // 1. Live GET /sessions over WS returns hub-a's active session and never leaks PSK.
        let sess_resp = handle_mesh_peer_sessions(&ctx, "hub-a", "");
        assert_eq!(sess_resp.status, 200);
        let sess_raw = String::from_utf8_lossy(&sess_resp.body);
        assert!(!sess_raw.contains(&psk_secret));
        let sj: Value = serde_json::from_slice(&sess_resp.body).unwrap();
        assert_eq!(sj["ok"], true);
        assert_eq!(sj["peer"], "hub-a");
        assert_eq!(sj["zone"], "home");
        assert_eq!(sj["transport"], "ws");
        assert_eq!(sj["hop_count"], 1);
        assert!(sj["via_hub"].is_null());
        let sessions = sj["sessions"].as_array().unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0]["name"], "api-dev");
        assert_eq!(sessions[0]["cwd_label"], "service-api");

        // 2. Live POST /send over WS delivers directly to hub-a's moss inbox and never leaks PSK.
        let send_resp = handle_mesh_peer_send(
            &ctx,
            "hub-a",
            br#"{"slot":"moss","body":"live ws ping from drawer","urgent":false}"#,
        );
        assert_eq!(send_resp.status, 200);
        let send_raw = String::from_utf8_lossy(&send_resp.body);
        assert!(!send_raw.contains(&psk_secret));
        let dj: Value = serde_json::from_slice(&send_resp.body).unwrap();
        assert_eq!(dj["ok"], true);
        assert_eq!(dj["peer"], "hub-a");
        assert_eq!(dj["slot"], "moss");
        assert_eq!(dj["delivered"], true);
        assert_eq!(dj["queued"], false);
        assert_eq!(dj["transport"], "ws");
        assert!(dj["rtt_ms"].as_u64().is_some());
        assert_eq!(
            moss_core::moss::inbox::count(&moss_core::moss::home_dir(&hub_state)),
            1
        );

        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        sed.join();
        hub.join();
        std::env::remove_var(MESH_PSKS_FILE_ENV);
    }
}
