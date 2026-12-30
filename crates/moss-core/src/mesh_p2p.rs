//! Zero-relay IoT-style multi-zone P2P WebSocket Mesh protocol, crypto, PSK store,
//! bind-address guard, and live runtime status primitives.
//!
//! Design invariants:
//! - Pure-sync Rust (zero Tokio, zero new crates): uses FIPS 180-4 SHA-256 + RFC 2104
//!   HMAC-SHA256, `/dev/urandom` CSPRNG, constant-time MAC verification (`ct_eq`), and
//!   existing [`crate::slack::keychain::SecretStore`] (`MacKeychainStore` on macOS,
//!   private `0o600` file store on Linux/tests).
//! - Strict private-network bind guard: `role = "router"` may ONLY bind Tailscale
//!   (`100.64.0.0/10`, `fd7a:115c:a1e0::/48`), RFC 1918 LAN, RFC 4193 ULA, or loopback.
//!   Wildcard (`0.0.0.0` / `::`) and public internet IPs are unconditionally rejected.
//! - Multi-zone (e.g. personal vs work VPC) strict isolation: `allow_cross_zone_relay = false`
//!   by default; outbound `Hello` frames for zone `Z` never carry peer/slot metadata from
//!   any other zone, and inbound `Hello` frames with mismatched zones are fail-closed rejected.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::config::{Config, MeshRole, PeerConfig};
use crate::fs_atomic::{ensure_private_dir, read_no_follow, write_atomic_private};
use crate::mesh::{validate_slug, MeshEnvelope};
#[cfg(target_os = "macos")]
use crate::slack::keychain::MacKeychainStore;
use crate::slack::keychain::{FileSecretStore, SecretError, SecretStore};

/// Wire schema version for P2P Mesh WebSocket JSON frames.
pub const MESH_WIRE_SCHEMA: u32 = 1;
/// Maximum WebSocket frame payload accepted on P2P links (256 KiB).
pub const MAX_WIRE_FRAME_BYTES: usize = 256 * 1024;
/// Anti-replay clock-skew window for mutual challenge-response handshakes (60 seconds).
pub const HANDSHAKE_MAX_SKEW_MS: i64 = 60_000;
/// Length of a generated peer PSK in raw bytes (32 bytes = 64 lowercase hex chars).
pub const MESH_PSK_BYTES: usize = 32;
/// Length of a handshake challenge nonce in raw bytes (16 bytes = 32 lowercase hex chars).
pub const HANDSHAKE_NONCE_BYTES: usize = 16;
/// Environment variable overriding the PSK store with an isolated `0o600` JSON file (for tests / non-Keychain automation).
pub const MESH_PSKS_FILE_ENV: &str = "CC_MOSS_MESH_PSKS_FILE";
/// Maximum allowed hop count for loop-free intra-zone multi-hop forwarding.
pub const MAX_MESH_HOPS: u8 = 3;
/// Periodic intra-zone `ROUTE_ADVERT` gossip cadence in seconds.
pub const ROUTE_ADVERT_INTERVAL_SECS: u64 = 30;
/// Expiration TTL for gossip-learned routes when not refreshed (3× advert cadence).
pub const ROUTE_ENTRY_TTL_SECS: u64 = 90;
/// Maximum number of recent RTT samples retained per peer for telemetry sparklines.
pub const RTT_HISTORY_MAX: usize = 10;

/// Runtime status snapshot file schema (`<state_dir>/mesh/runtime-status.json`).
pub const RUNTIME_STATUS_SCHEMA: u32 = 1;
const MESH_DIR: &str = "mesh";
const RUNTIME_STATUS_FILE: &str = "runtime-status.json";
const UDS_SOCK_FILE: &str = "mesh.sock";
const MESH_PSKS_FILE: &str = "psks.json";
const MAX_PSKS_FILE_BYTES: usize = 256 * 1024;

/// Path to the daemon's local Unix Domain Socket (`<state_dir>/mesh/mesh.sock`).
///
/// If `<state_dir>/mesh/mesh.sock` would exceed macOS's 104-byte `sun_path` limit,
/// falls back deterministically to `/tmp/cc-moss-mesh-<uid>-<hash16>.sock`.
pub fn mesh_uds_socket_path(state_dir: &Path) -> PathBuf {
    let direct = state_dir.join(MESH_DIR).join(UDS_SOCK_FILE);
    if direct.to_string_lossy().len() <= 96 {
        return direct;
    }
    let hash = sha256_hex(state_dir.to_string_lossy().as_bytes());
    let uid = unsafe { libc::geteuid() };
    PathBuf::from(format!("/tmp/cc-moss-mesh-{uid}-{}.sock", &hash[..16]))
}

/// Path to the daemon's live P2P runtime status file (`<state_dir>/mesh/runtime-status.json`).
pub fn runtime_status_path(state_dir: &Path) -> PathBuf {
    state_dir.join(MESH_DIR).join(RUNTIME_STATUS_FILE)
}

/// Validate a router's `listen_addr` (`IP:port`).
///
/// Rejects:
/// - non-IP hostnames
/// - port `0`? Wait: port `0` is permitted ONLY on loopback (`127.0.0.1:0` / `[::1]:0`) for ephemeral test binding;
///   non-loopback addresses require an explicit non-zero port.
/// - wildcard bind (`0.0.0.0`, `::`) unconditionally
/// - public routable internet IPs, multicast, broadcast, or link-local addresses
///
/// Accepts ONLY:
/// - Tailscale CGNAT IPv4 `100.64.0.0/10` (`100.64.0.0..=100.127.255.255`)
/// - Tailscale IPv6 ULA `fd7a:115c:a1e0::/48`
/// - RFC 1918 private LAN (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`)
/// - RFC 4193 IPv6 Unique Local (`fc00::/7`)
/// - Loopback (`127.0.0.1`, `::1`)
pub fn validate_mesh_bind_addr(raw: &str) -> Result<SocketAddr> {
    let trimmed = raw.trim();
    let addr: SocketAddr = trimmed
        .parse()
        .with_context(|| format!("invalid mesh listen_addr `{trimmed}` (expected IP:port)"))?;
    if !is_allowed_private_or_tailscale_ip(addr.ip()) {
        bail!(
            "refusing unsafe mesh listen_addr `{trimmed}`: must bind a Tailscale (100.64.0.0/10), RFC 1918 LAN, IPv6 ULA, or loopback address (never 0.0.0.0, ::, or a public IP)"
        );
    }
    if addr.port() == 0 && !addr.ip().is_loopback() {
        bail!("invalid mesh listen_addr `{trimmed}`: non-loopback address requires an explicit port (e.g. :17421)");
    }
    Ok(addr)
}

/// Returns `true` iff `ip` is Tailscale CGNAT/ULA, RFC 1918 LAN, RFC 4193 ULA, or loopback.
pub fn is_allowed_private_or_tailscale_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_allowed_ipv4(v4),
        IpAddr::V6(v6) => is_allowed_ipv6(v6),
    }
}

fn is_allowed_ipv4(ip: Ipv4Addr) -> bool {
    if ip.is_unspecified() || ip.is_broadcast() || ip.is_multicast() || ip.is_link_local() {
        return false;
    }
    if ip.is_loopback() || ip.is_private() {
        return true;
    }
    // Tailscale CGNAT range: 100.64.0.0/10 (second octet 64..=127).
    let [a, b, _, _] = ip.octets();
    a == 100 && (64..=127).contains(&b)
}

fn is_allowed_ipv6(ip: Ipv6Addr) -> bool {
    if ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    if ip.is_loopback() {
        return true;
    }
    // RFC 4193 Unique Local (fc00::/7), which includes Tailscale fd7a:115c:a1e0::/48.
    (ip.segments()[0] & 0xfe00) == 0xfc00
}

/// Validate a peer `ws_url` (`ws://host:port[/path]` or `wss://host:port[/path]`).
/// Rejects whitespace, control chars, userinfo credentials (`@`), and non-ws schemes.
pub fn validate_ws_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        bail!("invalid mesh ws_url: must be 1..=256 bytes");
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        bail!("invalid mesh ws_url: whitespace and control characters are not allowed");
    }
    let rest = trimmed
        .strip_prefix("ws://")
        .or_else(|| trimmed.strip_prefix("wss://"))
        .ok_or_else(|| {
            anyhow::anyhow!("invalid mesh ws_url `{trimmed}`: must start with ws:// or wss://")
        })?;
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        bail!(
            "invalid mesh ws_url `{trimmed}`: empty authority or embedded credentials not allowed"
        );
    }
    Ok(trimmed.to_string())
}

// ============================================================================
// Pure-Rust FIPS 180-4 SHA-256 + RFC 2104 HMAC-SHA256 + CSPRNG + ct_eq
// ============================================================================

/// Compute raw 32-byte FIPS 180-4 SHA-256 digest.
pub fn sha256_bytes(input: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(input);
    h.finalize()
}

/// Compute lowercase 64-character SHA-256 hex digest.
pub fn sha256_hex(input: &[u8]) -> String {
    bytes_to_hex(&sha256_bytes(input))
}

/// Compute raw 32-byte RFC 2104 HMAC-SHA256(key, data).
pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut key_block = [0u8; BLOCK];
    if key.len() > BLOCK {
        let hashed = sha256_bytes(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5cu8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(&ipad);
    inner.update(data);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(&opad);
    outer.update(&inner_digest);
    outer.finalize()
}

/// Compute lowercase 64-character hex RFC 2104 HMAC-SHA256(key, data).
pub fn hmac_sha256_hex(key: &[u8], data: &[u8]) -> String {
    bytes_to_hex(&hmac_sha256(key, data))
}

/// Constant-time byte-slice equality check (prevents HMAC timing side channels).
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Generate `n_bytes` of cryptographically secure randomness from `/dev/urandom` as lowercase hex.
pub fn generate_random_hex(n_bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; n_bytes];
    let mut f = File::open("/dev/urandom").context("open /dev/urandom")?;
    f.read_exact(&mut buf).context("read /dev/urandom")?;
    Ok(bytes_to_hex(&buf))
}

/// Validate a PSK string (32..=128 printable non-whitespace ASCII chars, no quotes/backslashes).
pub fn validate_psk(psk: &str) -> Result<&str> {
    let trimmed = psk.trim();
    if trimmed.len() < 32 || trimmed.len() > 128 {
        bail!("mesh PSK length must be 32..=128 characters");
    }
    if trimmed
        .chars()
        .any(|c| !c.is_ascii_graphic() || c == '"' || c == '\\')
    {
        bail!(
            "mesh PSK must contain only printable ASCII characters without quotes or backslashes"
        );
    }
    Ok(trimmed)
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bytes: u64,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];

    fn new() -> Self {
        Self {
            state: [
                0x6a09_e667,
                0xbb67_ae85,
                0x3c6e_f372,
                0xa54f_f53a,
                0x510e_527f,
                0x9b05_688c,
                0x1f83_d9ab,
                0x5be0_cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_bytes: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bytes = self.total_bytes.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let total_bits = self.total_bytes.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..] {
                *b = 0;
            }
            let block = self.buf;
            self.compress(&block);
            self.buf = [0u8; 64];
            self.buf_len = 0;
        } else {
            for b in &mut self.buf[self.buf_len..56] {
                *b = 0;
            }
        }
        self.buf[56..64].copy_from_slice(&total_bits.to_be_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for (i, &wi) in w.iter().enumerate() {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(Self::K[i])
                .wrapping_add(wi);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }
}

// ============================================================================
// PSK Storage (`cc-moss.mesh` Keychain on macOS + `0o600` Private File Fallback)
// ============================================================================

/// Symlink-safe `0o600` JSON PSK file store (`<state_dir>/mesh/psks.json`).
///
/// Used on Linux and as an automatic fallback on headless macOS servers whose
/// login Keychain is locked (`errSecInteractionNotAllowed`) over SSH or after
/// an unattended reboot. Uses `O_NOFOLLOW`, `0o700` parent dirs, and atomic `0o600` writes.
#[derive(Debug, Clone)]
pub struct PrivateMeshPskFileStore {
    path: PathBuf,
}

impl PrivateMeshPskFileStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    fn read_map(&self) -> std::result::Result<BTreeMap<String, String>, SecretError> {
        match read_no_follow(&self.path, MAX_PSKS_FILE_BYTES) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| SecretError::Io(format!("invalid mesh psks file: {e}"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(SecretError::Io(format!("read mesh psks file: {e}"))),
        }
    }

    fn write_map(&self, map: &BTreeMap<String, String>) -> std::result::Result<(), SecretError> {
        if let Some(parent) = self.path.parent() {
            ensure_private_dir(parent)
                .map_err(|e| SecretError::Io(format!("create mesh psks dir: {e}")))?;
        }
        let bytes = serde_json::to_vec_pretty(map)
            .map_err(|e| SecretError::Io(format!("serialize mesh psks file: {e}")))?;
        write_atomic_private(&self.path, &bytes)
            .map_err(|e| SecretError::Io(format!("write mesh psks file: {e}")))?;
        Ok(())
    }
}

impl SecretStore for PrivateMeshPskFileStore {
    fn get(&self, account: &str) -> std::result::Result<String, SecretError> {
        self.read_map()?
            .get(account)
            .cloned()
            .ok_or(SecretError::NotFound)
    }

    fn set(&self, account: &str, secret: &str) -> std::result::Result<(), SecretError> {
        let mut map = self.read_map()?;
        map.insert(account.to_string(), secret.to_string());
        self.write_map(&map)
    }

    fn delete(&self, account: &str) -> std::result::Result<(), SecretError> {
        let mut map = self.read_map()?;
        if map.remove(account).is_some() {
            self.write_map(&map)?;
        }
        Ok(())
    }
}

/// Primary + fallback [`SecretStore`]: tries primary (e.g. macOS Keychain) first and
/// falls back transparently to a private `0o600` file store whenever the Keychain is
/// locked (`SecretError::Locked`) or does not hold the item (headless macOS survival).
pub struct FallbackPskStore {
    primary: Box<dyn SecretStore>,
    fallback: Box<dyn SecretStore>,
}

impl FallbackPskStore {
    pub fn new(primary: Box<dyn SecretStore>, fallback: Box<dyn SecretStore>) -> Self {
        Self { primary, fallback }
    }
}

impl SecretStore for FallbackPskStore {
    fn get(&self, account: &str) -> std::result::Result<String, SecretError> {
        match self.primary.get(account) {
            Ok(secret) => Ok(secret),
            Err(SecretError::Locked) | Err(SecretError::NotFound) => self.fallback.get(account),
            Err(other) => self.fallback.get(account).or(Err(other)),
        }
    }

    fn set(&self, account: &str, secret: &str) -> std::result::Result<(), SecretError> {
        match self.primary.set(account, secret) {
            Ok(()) => {
                // Keep secrets single-source in Keychain whenever Keychain is unlocked.
                let _ = self.fallback.delete(account);
                Ok(())
            }
            Err(SecretError::Locked) => self.fallback.set(account, secret),
            Err(other) => Err(other),
        }
    }

    fn delete(&self, account: &str) -> std::result::Result<(), SecretError> {
        let _ = self.fallback.delete(account);
        match self.primary.delete(account) {
            Ok(()) | Err(SecretError::NotFound) | Err(SecretError::Locked) => Ok(()),
            Err(other) => Err(other),
        }
    }
}

/// Resolve the default PSK [`SecretStore`] for `cfg` and `state_dir`.
///
/// Precedence:
/// 1. `CC_MOSS_MESH_PSKS_FILE` env var (for isolated tests or scripted overrides) -> [`FileSecretStore`].
/// 2. On macOS -> [`FallbackPskStore`] trying [`MacKeychainStore`] (`cc-moss.mesh`) first,
///    falling back cleanly to `0o600` `<state_dir>/mesh/psks.json` when login Keychain is locked
///    (e.g. headless Mac Studio / Mac mini over SSH or after unattended power-outage reboot).
/// 3. On Linux -> [`PrivateMeshPskFileStore`] at `<state_dir>/mesh/psks.json` (`0o600` private file).
pub fn default_psk_store(state_dir: &Path, service: &str) -> Box<dyn SecretStore> {
    if let Some(path) = std::env::var_os(MESH_PSKS_FILE_ENV).filter(|v| !v.is_empty()) {
        return Box::new(FileSecretStore::new(PathBuf::from(path)));
    }
    let fallback_path = state_dir.join(MESH_DIR).join(MESH_PSKS_FILE);
    #[cfg(any(debug_assertions, test))]
    if std::env::var_os(crate::slack::keychain::FORBID_KEYCHAIN_ENV).is_some() {
        let _ = service;
        return Box::new(PrivateMeshPskFileStore::new(fallback_path));
    }
    #[cfg(target_os = "macos")]
    {
        Box::new(FallbackPskStore::new(
            Box::new(MacKeychainStore::with_binary(
                service,
                PathBuf::from("/usr/bin/security"),
            )),
            Box::new(PrivateMeshPskFileStore::new(fallback_path)),
        ))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = service;
        Box::new(PrivateMeshPskFileStore::new(fallback_path))
    }
}

/// Load a peer's PSK from `store` using `peer_cfg.effective_keychain_ref(peer_name)`.
pub fn load_peer_psk(
    store: &dyn SecretStore,
    peer_name: &str,
    peer_cfg: &PeerConfig,
) -> std::result::Result<String, SecretError> {
    let account = peer_cfg.effective_keychain_ref(peer_name);
    store.get(&account)
}

/// Save a validated PSK into `store` for `peer_name`.
pub fn save_peer_psk(
    store: &dyn SecretStore,
    peer_name: &str,
    peer_cfg: &PeerConfig,
    psk: &str,
) -> Result<()> {
    let clean = validate_psk(psk)?;
    let account = peer_cfg.effective_keychain_ref(peer_name);
    store
        .set(&account, clean)
        .map_err(|e| anyhow::anyhow!("store mesh PSK for `{peer_name}`: {e}"))
}

/// Update `[peers.<peer_name>]` `zone` and/or `ws_url` in `config.toml` via `toml_edit`,
/// preserving existing comments and unrelated settings. Never writes PSK secrets to disk.
pub fn upsert_peer_ws_config(
    cfg_path: &Path,
    peer_name: &str,
    zone: Option<&str>,
    ws_url: Option<&str>,
) -> Result<()> {
    validate_slug(peer_name)?;
    if let Some(z) = zone {
        validate_slug(z)?;
    }
    let validated_url = match ws_url {
        Some(u) => Some(validate_ws_url(u)?),
        None => None,
    };

    let existing = match std::fs::read_to_string(cfg_path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("read {}", cfg_path.display())),
    };
    let mut doc: toml_edit::DocumentMut = existing
        .parse()
        .with_context(|| format!("parse {}", cfg_path.display()))?;

    let peers_item = doc.entry("peers").or_insert_with(|| {
        let mut t = toml_edit::Table::new();
        t.set_implicit(true);
        toml_edit::Item::Table(t)
    });
    let Some(peers_tbl) = peers_item.as_table_mut() else {
        bail!("[peers] in {} is not a table", cfg_path.display());
    };
    let peer_item = peers_tbl
        .entry(peer_name)
        .or_insert_with(|| toml_edit::Item::Table(toml_edit::Table::new()));
    let Some(peer_tbl) = peer_item.as_table_mut() else {
        bail!(
            "[peers.{peer_name}] in {} is not a table",
            cfg_path.display()
        );
    };

    if let Some(z) = zone {
        peer_tbl.insert("zone", toml_edit::value(z));
    }
    if let Some(u) = validated_url {
        peer_tbl.insert("ws_url", toml_edit::value(u));
    }

    if let Some(parent) = cfg_path.parent() {
        ensure_private_dir(parent)?;
    }
    write_atomic_private(cfg_path, doc.to_string().as_bytes())?;
    Ok(())
}

// ============================================================================
// Wire Protocol & Mutual Challenge-Response Authentication
// ============================================================================

/// Runtime readiness of a node's local slots.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeReadiness {
    /// BootRecovery is still restoring tmux/CLI sessions; remote 404s must be deferred, not ACK-deleted.
    Restoring,
    /// Node is awake and slots are ready for immediate delivery.
    #[default]
    Ready,
    /// SED declared impending lid-close / sleep; Hub buffers inbound messages in parent Outbox.
    Sleeping,
}

/// Outcome status carried inside `EnvelopeAck`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireAckStatus {
    Accepted,
    Duplicate,
    BufferedAtHub,
    DeferredRestoring,
    Rejected,
}

/// Lightweight optional runtime telemetry exchanged between authenticated P2P mesh peers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerTelemetry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moss_name: Option<String>,
    #[serde(default)]
    pub host_mode: bool,
    #[serde(default)]
    pub running_sessions: u32,
    #[serde(default)]
    pub slack_connected: bool,
}

/// Lightweight remote session summary exchanged over authenticated P2P mesh links.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteSessionSummary {
    pub slot_id: String,
    pub name: String,
    pub agent: String,
    pub status: String,
    pub activity: String,
    #[serde(default)]
    pub busy: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attention: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_active_ms: Option<i64>,
}

/// One reachable intra-zone peer advertised by a Router in `ROUTE_ADVERT` gossip
/// and exposed in [`MeshRuntimeStatus::routes`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteAdvertEntry {
    pub device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_hub: Option<String>,
    pub hop_count: u8,
    #[serde(default)]
    pub node_state: NodeReadiness,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtt_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telemetry: Option<PeerTelemetry>,
}

fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

/// JSON frames exchanged over P2P Mesh WebSocket connections.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MeshWireFrame {
    /// Client -> Server initial greeting (strictly scoped to ONE zone; zero cross-zone leakage).
    Hello {
        schema: u32,
        device_id: String,
        instance_id: String,
        role: MeshRole,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
        #[serde(default)]
        node_state: NodeReadiness,
        client_nonce: String,
        ts_ms: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        telemetry: Option<PeerTelemetry>,
    },
    /// Server -> Client challenge with fresh server nonce and server clock.
    Challenge {
        device_id: String,
        instance_id: String,
        role: MeshRole,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
        server_nonce: String,
        ts_ms: i64,
    },
    /// Client -> Server HMAC proof of shared PSK.
    Auth { client_mac: String },
    /// Server -> Client mutual HMAC proof confirming server authenticity.
    AuthOk {
        server_mac: String,
        server_device_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        server_zone: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        telemetry: Option<PeerTelemetry>,
    },
    /// Either direction: push a standard `MeshEnvelope` over the live WS tunnel.
    ///
    /// Phase 2 extends this frame additively (`#[serde(default)]`) with loop-free
    /// intra-zone multi-hop metadata (`hop_count`, `via`) and end-to-end `origin_mac`
    /// while remaining 100% wire-compatible with Phase 1 nodes.
    #[serde(alias = "deliver")]
    SendEnvelope {
        envelope: MeshEnvelope,
        #[serde(default, skip_serializing_if = "is_zero_u8")]
        hop_count: u8,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        via: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin_mac: Option<String>,
    },
    /// Router -> intra-zone neighbor: periodic (30s) & link-event route advertisement.
    /// Strictly filtered so ONLY peers in the recipient link's own zone are ever advertised.
    RouteAdvert {
        schema: u32,
        from_device: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
        #[serde(default)]
        routes: Vec<RouteAdvertEntry>,
        ts_ms: i64,
    },
    /// Either direction: synchronous acknowledgment for a pushed `MeshEnvelope`.
    EnvelopeAck {
        msg_id: String,
        status: WireAckStatus,
        code: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        remote_slot_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delivery_status: Option<String>,
    },
    /// SED -> Hub right before lid-close suspend: switch Hub to parent Outbox buffering.
    WillSleep {
        est_ttl_secs: u64,
        #[serde(default)]
        reason: String,
    },
    /// SED -> Hub after wake or BootRecovery completion: flush parent Outbox.
    WakeReady { node_state: NodeReadiness },
    /// Keepalive / post-wake half-open probe.
    Ping {
        seq: u64,
        ts_ms: i64,
        #[serde(default)]
        reason: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        telemetry: Option<PeerTelemetry>,
    },
    /// Reply to `Ping`.
    Pong {
        seq: u64,
        ts_ms: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        telemetry: Option<PeerTelemetry>,
    },
    /// Either direction (post-HMAC `AuthOk`): request remote session summaries (1-hop or intra-zone multi-hop).
    ListSessionsReq {
        request_id: String,
        target_device: String,
        #[serde(default)]
        include_all: bool,
        #[serde(default)]
        hop_count: u8,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        via: Vec<String>,
    },
    /// Either direction (post-HMAC `AuthOk`): reply to `ListSessionsReq`.
    ListSessionsResp {
        request_id: String,
        from_device: String,
        ok: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        sessions: Vec<RemoteSessionSummary>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Fatal or non-fatal protocol error.
    Error { code: u16, reason: String },
}

/// Canonical transcript string signed by client (`c2s`) or server (`s2c`) during handshake.
#[allow(clippy::too_many_arguments)]
pub fn compute_handshake_mac(
    psk: &str,
    direction: &str,
    sender_id: &str,
    receiver_id: &str,
    zone: Option<&str>,
    sender_nonce: &str,
    receiver_nonce: &str,
    sender_ts_ms: i64,
    receiver_ts_ms: i64,
) -> String {
    let z = zone.unwrap_or("");
    let transcript = format!(
        "cc-moss-mesh-v1|{direction}|{sender_id}|{receiver_id}|{z}|{sender_nonce}|{receiver_nonce}|{sender_ts_ms}|{receiver_ts_ms}"
    );
    hmac_sha256_hex(psk.as_bytes(), transcript.as_bytes())
}

/// Constant-time verification of a handshake MAC.
#[allow(clippy::too_many_arguments)]
pub fn verify_handshake_mac(
    psk: &str,
    direction: &str,
    sender_id: &str,
    receiver_id: &str,
    zone: Option<&str>,
    sender_nonce: &str,
    receiver_nonce: &str,
    sender_ts_ms: i64,
    receiver_ts_ms: i64,
    candidate_hex: &str,
) -> bool {
    let expected = compute_handshake_mac(
        psk,
        direction,
        sender_id,
        receiver_id,
        zone,
        sender_nonce,
        receiver_nonce,
        sender_ts_ms,
        receiver_ts_ms,
    );
    ct_eq(expected.as_bytes(), candidate_hex.trim().as_bytes())
}

/// Validate handshake timestamp against `now_ms` within [`HANDSHAKE_MAX_SKEW_MS`].
pub fn validate_handshake_timestamp(ts_ms: i64, now_ms: i64) -> Result<()> {
    let skew = (now_ms - ts_ms).abs();
    if skew > HANDSHAKE_MAX_SKEW_MS {
        bail!(
            "handshake timestamp outside anti-replay window (skew={}ms > {}ms)",
            skew,
            HANDSHAKE_MAX_SKEW_MS
        );
    }
    Ok(())
}

fn push_len_prefixed(buf: &mut String, field: &str) {
    use std::fmt::Write as _;
    let _ = write!(buf, "{}:{field}|", field.len());
}

/// Compute an end-to-end HMAC-SHA256 `origin_mac` over an envelope's immutable
/// canonical fields using the origin <-> destination shared PSK.
///
/// Prevents intermediate intra-zone relay routers from altering sender identity,
/// target slot, payload text, dedup/epoch fencing fields, or TTL expiry.
pub fn compute_origin_mac(psk: &str, envelope: &MeshEnvelope) -> String {
    let text_hash = sha256_hex(envelope.text.as_bytes());
    let mut canonical = String::with_capacity(256);
    canonical.push_str("cc-moss-mesh-origin-v1|");
    push_len_prefixed(&mut canonical, &envelope.schema.to_string());
    push_len_prefixed(&mut canonical, &envelope.msg_id);
    push_len_prefixed(&mut canonical, &envelope.from_device);
    push_len_prefixed(&mut canonical, &envelope.from_instance);
    push_len_prefixed(&mut canonical, &envelope.from_slot);
    push_len_prefixed(&mut canonical, &envelope.to_device);
    push_len_prefixed(&mut canonical, &envelope.to_instance);
    push_len_prefixed(&mut canonical, &envelope.to_slot);
    push_len_prefixed(&mut canonical, envelope.priority.as_str());
    push_len_prefixed(&mut canonical, envelope.kind.as_str());
    push_len_prefixed(&mut canonical, &text_hash);
    push_len_prefixed(&mut canonical, envelope.dedup_key.as_deref().unwrap_or(""));
    push_len_prefixed(
        &mut canonical,
        &envelope.epoch.map(|e| e.to_string()).unwrap_or_default(),
    );
    push_len_prefixed(
        &mut canonical,
        envelope.watchdog_id.as_deref().unwrap_or(""),
    );
    push_len_prefixed(&mut canonical, &envelope.created_at_ms.to_string());
    push_len_prefixed(&mut canonical, &envelope.expires_at_ms.to_string());
    hmac_sha256_hex(psk.as_bytes(), canonical.as_bytes())
}

/// Constant-time verification of a multi-hop `origin_mac` against `psk`.
pub fn verify_origin_mac(psk: &str, envelope: &MeshEnvelope, candidate_hex: &str) -> bool {
    let expected = compute_origin_mac(psk, envelope);
    ct_eq(expected.as_bytes(), candidate_hex.trim().as_bytes())
}

/// Validate loop-free forwarding invariants before a Router relays a frame further.
///
/// Rejects:
/// - `hop_count >= MAX_MESH_HOPS` (`400 hop_limit_exceeded`)
/// - `local_device == from_device` or `via.contains(local_device)` (`400 loop_detected`)
pub fn validate_forward_hop(
    local_device: &str,
    from_device: &str,
    hop_count: u8,
    via: &[String],
) -> std::result::Result<(), (u16, &'static str)> {
    if hop_count >= MAX_MESH_HOPS {
        return Err((400, "hop_limit_exceeded"));
    }
    if from_device == local_device || via.iter().any(|h| h == local_device) {
        return Err((400, "loop_detected"));
    }
    Ok(())
}

// ============================================================================
// Multi-Zone Isolation Helpers (Personal ✕ Work Hard Boundary)
// ============================================================================

/// Check that two peers/zones do not violate `allow_cross_zone_relay = false`.
///
/// Fail-closed: when `allow_cross_zone_relay == false`, any zone mismatch—including
/// crossing between a named zone (`Some("home")`) and an unzoned peer (`None`)—is denied.
pub fn check_zone_isolation(
    cfg: &Config,
    source_zone: Option<&str>,
    target_zone: Option<&str>,
) -> Result<()> {
    if cfg.mesh.allow_cross_zone_relay {
        return Ok(());
    }
    if source_zone != target_zone {
        bail!(
            "cross-zone relay forbidden by isolation policy (`{}` -> `{}`; mesh.allow_cross_zone_relay = false)",
            source_zone.unwrap_or("<none>"),
            target_zone.unwrap_or("<none>")
        );
    }
    Ok(())
}

/// Strictly filter `ROUTE_ADVERT` entries for a specific neighbor link.
///
/// Enforces:
/// - Split horizon: never advertises `recipient_device` back to itself.
/// - Hop cap: drops routes with `hop_count == 0` or `hop_count >= MAX_MESH_HOPS`
///   (since the recipient adds 1 hop).
/// - Strict zone isolation: when `allow_cross_zone_relay == false`, ONLY entries whose
///   `zone` matches `recipient_zone` exactly are emitted (zero cross-zone metadata leakage).
pub fn filter_route_advert_for_zone(
    entries: &[RouteAdvertEntry],
    recipient_device: &str,
    recipient_zone: Option<&str>,
    allow_cross_zone_relay: bool,
) -> Vec<RouteAdvertEntry> {
    entries
        .iter()
        .filter(|e| {
            e.device_id != recipient_device
                && e.hop_count > 0
                && e.hop_count < MAX_MESH_HOPS
                && (allow_cross_zone_relay || e.zone.as_deref() == recipient_zone)
        })
        .cloned()
        .collect()
}

/// Deterministic tie-breaker for Router-to-Router backbone WS link deduplication:
/// the router with the lexicographically smaller `device_id` owns the canonical outbound link.
pub fn should_prefer_outbound_router_link(local_device: &str, peer_device: &str) -> bool {
    local_device < peer_device
}

/// Resolve intra-zone outbound backbone targets for a `role = "router"` node.
///
/// Returns `(peer_name, peer_zone)` pairs for peers with `allow_outbound && ws_url.is_some()`
/// that belong to this router's own zone(s), strictly enforcing [`check_zone_isolation`].
/// Never dials peers in another zone when `allow_cross_zone_relay == false`.
pub fn resolve_router_backbone_targets(cfg: &Config) -> Vec<(String, Option<String>)> {
    let local_device = cfg.mesh.effective_device_id();

    // 1. Authoritative zones explicitly listing this router in `[zones.<z>].hubs`.
    let explicit_local_zones: Vec<String> = cfg
        .zones
        .iter()
        .filter(|(_, zcfg)| zcfg.hubs.iter().any(|h| h == &local_device))
        .map(|(z, _)| z.clone())
        .collect();

    // 2. Fallback when `[zones.*]` doesn't list `local_device`: infer local zone only
    //    if all zoned peers belong to a single unambiguous zone.
    let inferred_zone: Option<Option<String>> = if !explicit_local_zones.is_empty() {
        None
    } else {
        let mut distinct: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
        for pcfg in cfg.peers.values() {
            if let Some(z) = pcfg.zone.as_deref() {
                distinct.insert(z);
            }
        }
        match distinct.len() {
            0 => Some(None),
            1 => Some(distinct.into_iter().next().map(ToString::to_string)),
            // Ambiguous multi-zone peer list with no local zone declaration: fail closed
            // unless `allow_cross_zone_relay` is explicitly enabled.
            _ => None,
        }
    };

    let mut targets = Vec::new();
    for (peer_name, pcfg) in &cfg.peers {
        if peer_name == &local_device || !pcfg.allow_outbound || pcfg.ws_url.is_none() {
            continue;
        }
        if cfg.mesh.allow_cross_zone_relay {
            targets.push((peer_name.clone(), pcfg.zone.clone()));
            continue;
        }
        let allowed = if !explicit_local_zones.is_empty() {
            explicit_local_zones.iter().any(|lz| {
                check_zone_isolation(cfg, Some(lz.as_str()), pcfg.zone.as_deref()).is_ok()
            })
        } else if let Some(ref local_z) = inferred_zone {
            check_zone_isolation(cfg, local_z.as_deref(), pcfg.zone.as_deref()).is_ok()
        } else {
            false
        };
        if allowed {
            targets.push((peer_name.clone(), pcfg.zone.clone()));
        }
    }
    targets
}

/// Validate that an inbound peer's claimed `hello_zone` matches the peer's configured zone (when configured).
pub fn verify_inbound_peer_zone(
    peer_name: &str,
    peer_cfg: &PeerConfig,
    hello_zone: Option<&str>,
) -> Result<()> {
    if let Some(expected) = peer_cfg.zone.as_deref() {
        validate_slug(expected)?;
        if hello_zone != Some(expected) {
            bail!(
                "peer `{peer_name}` zone mismatch (expected `{expected}`, got `{}`)",
                hello_zone.unwrap_or("<none>")
            );
        }
    }
    Ok(())
}

/// Resolve every independent outbound zone target for a multi-homed controller (`role = "sed"`).
///
/// Returns `zone_name -> ordered list of peer names` that have `ws_url` configured.
/// Peers with a `ws_url` that are NOT listed in `[zones.*]` get placed under their
/// `peer.zone` (or `"default"`) so simple 2-machine setups work without extra `[zones.*]` boilerplate.
pub fn resolve_outbound_zone_targets(cfg: &Config) -> BTreeMap<String, Vec<String>> {
    let mut zones: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut assigned: std::collections::HashSet<String> = std::collections::HashSet::new();

    for (zone_name, zcfg) in &cfg.zones {
        let hubs: Vec<String> = zcfg
            .hubs
            .iter()
            .filter(|peer| {
                cfg.peers
                    .get(*peer)
                    .is_some_and(|p| p.allow_outbound && p.ws_url.is_some())
            })
            .cloned()
            .collect();
        if !hubs.is_empty() {
            for h in &hubs {
                assigned.insert(h.clone());
            }
            zones.insert(zone_name.clone(), hubs);
        }
    }

    for (peer_name, pcfg) in &cfg.peers {
        if assigned.contains(peer_name) || !pcfg.allow_outbound || pcfg.ws_url.is_none() {
            continue;
        }
        let zname = pcfg
            .zone
            .clone()
            .unwrap_or_else(|| format!("peer:{peer_name}"));
        zones.entry(zname).or_default().push(peer_name.clone());
    }

    zones
}

// ============================================================================
// Local UDS RPC Contract (`mesh.sock`: CLI -> Daemon Live WS Delegation)
// ============================================================================

/// Request sent by `cc-moss send` / `cc-moss peer` over `<state_dir>/mesh/mesh.sock`.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum LocalMeshRequest {
    /// Attempt to deliver `envelope` to `peer` over an active authenticated WS tunnel.
    Send {
        peer: String,
        envelope: MeshEnvelope,
    },
    /// Probe live WS link to `peer` with an immediate `Ping`.
    Ping { peer: String },
    /// Ask the daemon to flush queued Outbox envelopes for `peer` over live WS.
    Flush { peer: Option<String> },
    /// Query live runtime status snapshot directly.
    Status,
    /// Query remote peer sessions over live WS (1-hop or intra-zone multi-hop).
    ListSessions {
        peer: String,
        #[serde(default)]
        include_all: bool,
    },
}

/// Response returned by `MeshSupervisor` over `<state_dir>/mesh/mesh.sock`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum LocalMeshResponse {
    Delivered {
        status: WireAckStatus,
        code: u16,
        reason: Option<String>,
        remote_slot_id: Option<String>,
        delivery_status: Option<String>,
        rtt_ms: u64,
    },
    NotConnected {
        reason: String,
    },
    Pong {
        peer: String,
        rtt_ms: u64,
        zone: Option<String>,
        peer_state: NodeReadiness,
    },
    Flushed {
        delivered: usize,
        buffered: usize,
    },
    Status {
        snapshot: MeshRuntimeStatus,
    },
    Sessions {
        peer: String,
        zone: Option<String>,
        rtt_ms: u64,
        hop_count: u8,
        via_hub: Option<String>,
        sessions: Vec<RemoteSessionSummary>,
    },
    Error {
        message: String,
    },
}

// ============================================================================
// Live Runtime Status Snapshot (`<state_dir>/mesh/runtime-status.json`)
// ============================================================================

/// Connection state of a single peer's P2P WebSocket channel.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerLinkState {
    /// Authenticated full-duplex WS tunnel is live.
    WsConnected,
    /// Peer (or local SED) is intentionally sleeping; Hub is buffering in parent Outbox.
    WsSleeping,
    /// Idle non-primary backup hub in a zone whose primary/active hub is currently connected.
    #[serde(rename = "standby")]
    Standby,
    /// WS configured and attempting reconnect (falls back to SSH until re-established).
    WsReconnecting,
    /// No WS configured or WS idle; pure SSH transport active.
    #[default]
    SshOnly,
}

/// Per-peer live status reported in [`MeshRuntimeStatus`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerRuntimeStatus {
    pub peer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    pub state: PeerLinkState,
    pub peer_node_state: NodeReadiness,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtt_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rtt_history_ms: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_hub: Option<String>,
    #[serde(default)]
    pub hop_count: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    pub outbox_depth: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telemetry: Option<PeerTelemetry>,
}

impl PeerRuntimeStatus {
    /// Record a new RTT sample in milliseconds, retaining up to the last [`RTT_HISTORY_MAX`] samples.
    pub fn push_rtt_sample(&mut self, rtt_ms: u64) {
        self.rtt_ms = Some(rtt_ms);
        if self.rtt_history_ms.len() >= RTT_HISTORY_MAX {
            let excess = self.rtt_history_ms.len() + 1 - RTT_HISTORY_MAX;
            self.rtt_history_ms.drain(0..excess);
        }
        self.rtt_history_ms.push(rtt_ms);
    }
}

/// Snapshot persisted atomically at `<state_dir>/mesh/runtime-status.json` (`0o600`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshRuntimeStatus {
    pub schema: u32,
    pub device_id: String,
    pub role: MeshRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listen_addr: Option<String>,
    pub allow_cross_zone_relay: bool,
    pub local_node_state: NodeReadiness,
    pub uds_active: bool,
    pub updated_at_ms: i64,
    pub peers: Vec<PeerRuntimeStatus>,
    #[serde(default)]
    pub routes: Vec<RouteAdvertEntry>,
}

/// Atomically persist `<state_dir>/mesh/runtime-status.json` with `0o600` permissions.
pub fn write_runtime_status(state_dir: &Path, status: &MeshRuntimeStatus) -> Result<()> {
    let dir = state_dir.join(MESH_DIR);
    ensure_private_dir(&dir)?;
    let bytes = serde_json::to_vec_pretty(status).context("serialize mesh runtime status")?;
    write_atomic_private(&runtime_status_path(state_dir), &bytes)?;
    Ok(())
}

/// Read `<state_dir>/mesh/runtime-status.json` if present and valid.
pub fn read_runtime_status(state_dir: &Path) -> Option<MeshRuntimeStatus> {
    let bytes = read_no_follow(&runtime_status_path(state_dir), MAX_WIRE_FRAME_BYTES).ok()?;
    let status: MeshRuntimeStatus = serde_json::from_slice(&bytes).ok()?;
    if status.schema != RUNTIME_STATUS_SCHEMA {
        return None;
    }
    Some(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_sha256_matches_rfc4231_official_vectors() {
        // RFC 4231 Test Case 1
        let key1 = [0x0bu8; 20];
        let mac1 = hmac_sha256_hex(&key1, b"Hi There");
        assert_eq!(
            mac1,
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );

        // RFC 4231 Test Case 2
        let mac2 = hmac_sha256_hex(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            mac2,
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );

        // RFC 4231 Test Case 3
        let key3 = [0xaau8; 20];
        let data3 = [0xddu8; 50];
        let mac3 = hmac_sha256_hex(&key3, &data3);
        assert_eq!(
            mac3,
            "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe"
        );
    }

    #[test]
    fn bind_addr_guard_allows_private_tailscale_and_rejects_wildcard_and_public() {
        // Allowed: Tailscale CGNAT, Tailscale IPv6 ULA, RFC 1918, Loopback
        assert!(validate_mesh_bind_addr("100.64.0.2:17421").is_ok());
        assert!(validate_mesh_bind_addr("100.127.255.254:17421").is_ok());
        assert!(validate_mesh_bind_addr("[fd7a:115c:a1e0::1]:17421").is_ok());
        assert!(validate_mesh_bind_addr("192.168.1.50:17421").is_ok());
        assert!(validate_mesh_bind_addr("10.0.0.5:17421").is_ok());
        assert!(validate_mesh_bind_addr("172.16.10.2:17421").is_ok());
        assert!(validate_mesh_bind_addr("127.0.0.1:0").is_ok());
        assert!(validate_mesh_bind_addr("[::1]:17421").is_ok());

        // Rejected: wildcard, public internet, link-local, non-loopback port 0
        assert!(validate_mesh_bind_addr("0.0.0.0:17421").is_err());
        assert!(validate_mesh_bind_addr("[::]:17421").is_err());
        assert!(validate_mesh_bind_addr("8.8.8.8:17421").is_err());
        assert!(validate_mesh_bind_addr("1.1.1.1:17421").is_err());
        assert!(validate_mesh_bind_addr("169.254.1.2:17421").is_err());
        assert!(validate_mesh_bind_addr("100.64.0.2:0").is_err());
    }

    #[test]
    fn mutual_handshake_mac_verifies_and_rejects_tampering() {
        let psk = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let c_mac = compute_handshake_mac(
            psk,
            "c2s",
            "laptop-a",
            "hub-home",
            Some("home"),
            "nonce_c_1",
            "nonce_s_1",
            1_700_000_000_000,
            1_700_000_000_050,
        );
        assert!(verify_handshake_mac(
            psk,
            "c2s",
            "laptop-a",
            "hub-home",
            Some("home"),
            "nonce_c_1",
            "nonce_s_1",
            1_700_000_000_000,
            1_700_000_000_050,
            &c_mac,
        ));
        // Wrong zone fails verification
        assert!(!verify_handshake_mac(
            psk,
            "c2s",
            "laptop-a",
            "hub-home",
            Some("office"),
            "nonce_c_1",
            "nonce_s_1",
            1_700_000_000_000,
            1_700_000_000_050,
            &c_mac,
        ));
        // Wrong direction fails reflection attack
        assert!(!verify_handshake_mac(
            psk,
            "s2c",
            "laptop-a",
            "hub-home",
            Some("home"),
            "nonce_c_1",
            "nonce_s_1",
            1_700_000_000_000,
            1_700_000_000_050,
            &c_mac,
        ));
        // Timestamp outside 60s anti-replay window fails
        assert!(validate_handshake_timestamp(1_700_000_000_000, 1_700_000_059_999).is_ok());
        assert!(validate_handshake_timestamp(1_700_000_000_000, 1_700_000_060_001).is_err());
    }

    #[test]
    fn zone_isolation_blocks_cross_zone_and_keeps_outbound_targets_partitioned() {
        let cfg: Config = toml::from_str(
            r#"
            [mesh]
            device_id = "laptop-main"
            role = "sed"

            [zones.home]
            hubs = ["hub-home"]

            [zones.office]
            hubs = ["hub-office-a", "hub-office-b"]

            [peers.hub-home]
            ssh_host = "100.64.0.10"
            zone = "home"
            ws_url = "ws://100.64.0.10:17421/mesh"

            [peers.hub-office-a]
            ssh_host = "100.64.0.20"
            zone = "office"
            ws_url = "ws://100.64.0.20:17421/mesh"

            [peers.hub-office-b]
            ssh_host = "100.64.0.21"
            zone = "office"
            ws_url = "ws://100.64.0.21:17421/mesh"
            "#,
        )
        .unwrap();

        assert!(!cfg.mesh.allow_cross_zone_relay);
        assert!(check_zone_isolation(&cfg, Some("home"), Some("home")).is_ok());
        assert!(check_zone_isolation(&cfg, Some("home"), Some("office")).is_err());
        assert!(verify_inbound_peer_zone("hub-home", &cfg.peers["hub-home"], Some("home")).is_ok());
        assert!(
            verify_inbound_peer_zone("hub-home", &cfg.peers["hub-home"], Some("office")).is_err()
        );

        let targets = resolve_outbound_zone_targets(&cfg);
        assert_eq!(targets.get("home").unwrap(), &vec!["hub-home".to_string()]);
        assert_eq!(
            targets.get("office").unwrap(),
            &vec!["hub-office-a".to_string(), "hub-office-b".to_string()]
        );
    }

    #[test]
    fn psk_generation_and_file_store_roundtrip() {
        let psk = generate_random_hex(MESH_PSK_BYTES).unwrap();
        assert_eq!(psk.len(), 64);
        assert!(validate_psk(&psk).is_ok());
        assert!(validate_psk("too-short").is_err());
        assert!(validate_psk(&format!("{}\"quote", "a".repeat(32))).is_err());

        let tmp = tempfile::tempdir().unwrap();
        let store = FileSecretStore::new(tmp.path().join("psks.json"));
        let peer_cfg = PeerConfig::default();
        save_peer_psk(&store, "hub-home", &peer_cfg, &psk).unwrap();
        assert_eq!(load_peer_psk(&store, "hub-home", &peer_cfg).unwrap(), psk);

        // Headless locked-Keychain fallback test: locked primary transparently uses 0o600 private file!
        let locked_primary = FileSecretStore::new(tmp.path().join("locked-primary.json"));
        locked_primary.set_locked(true).unwrap();
        let priv_path = tmp.path().join("mesh").join("psks.json");
        let composite = FallbackPskStore::new(
            Box::new(locked_primary),
            Box::new(PrivateMeshPskFileStore::new(&priv_path)),
        );
        save_peer_psk(&composite, "hub-headless", &peer_cfg, &psk).unwrap();
        assert_eq!(
            load_peer_psk(&composite, "hub-headless", &peer_cfg).unwrap(),
            psk
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&priv_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    fn sample_envelope(from: &str, to: &str, text: &str) -> MeshEnvelope {
        use crate::mesh::{DEFAULT_MESH_TTL_SECS, MESH_ENVELOPE_SCHEMA};
        use crate::slot_inbox::{SlotMessageKind, SlotMessagePriority};
        let now = 1_750_000_000_000i64;
        MeshEnvelope {
            schema: MESH_ENVELOPE_SCHEMA,
            msg_id: "01JMESHPHASE20000000000001".to_string(),
            from_device: from.to_string(),
            from_instance: "default".to_string(),
            from_slot: "chief".to_string(),
            to_device: to.to_string(),
            to_instance: "default".to_string(),
            to_slot: "worker-1".to_string(),
            priority: SlotMessagePriority::Normal,
            kind: SlotMessageKind::Chat,
            text: text.to_string(),
            dedup_key: Some("k1".to_string()),
            epoch: Some(2),
            watchdog_id: Some("wd-1".to_string()),
            created_at_ms: now,
            expires_at_ms: now + (DEFAULT_MESH_TTL_SECS as i64) * 1000,
            folded_count: 0,
        }
    }

    #[test]
    fn standby_state_and_phase1_runtime_status_serde_compat() {
        let encoded = serde_json::to_string(&PeerLinkState::Standby).unwrap();
        assert_eq!(encoded, "\"standby\"");
        let decoded: PeerLinkState = serde_json::from_str("\"standby\"").unwrap();
        assert_eq!(decoded, PeerLinkState::Standby);

        // Phase 1 runtime-status.json without Phase 2 fields deserializes cleanly via #[serde(default)].
        let phase1_json = r#"{
            "schema": 1,
            "device_id": "laptop-a",
            "role": "sed",
            "allow_cross_zone_relay": false,
            "local_node_state": "ready",
            "uds_active": true,
            "updated_at_ms": 1750000000000,
            "peers": [{
                "peer": "office-hub-1",
                "zone": "office",
                "state": "ws_connected",
                "peer_node_state": "ready",
                "rtt_ms": 8,
                "outbox_depth": 0
            }]
        }"#;
        let status: MeshRuntimeStatus = serde_json::from_str(phase1_json).unwrap();
        assert!(status.routes.is_empty());
        assert_eq!(status.peers.len(), 1);
        assert!(status.peers[0].via_hub.is_none());
        assert_eq!(status.peers[0].hop_count, 0);
        assert!(status.peers[0].rtt_history_ms.is_empty());

        // RTT history ring buffer retains only the latest 10 samples.
        let mut peer_st = status.peers[0].clone();
        for sample in 1..=14u64 {
            peer_st.push_rtt_sample(sample * 5);
        }
        assert_eq!(peer_st.rtt_ms, Some(70));
        assert_eq!(peer_st.rtt_history_ms.len(), RTT_HISTORY_MAX);
        assert_eq!(
            peer_st.rtt_history_ms,
            vec![25, 30, 35, 40, 45, 50, 55, 60, 65, 70]
        );
    }

    #[test]
    fn origin_mac_verifies_and_detects_tampering_and_wire_compat() {
        let psk = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let other_psk = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
        let env = sample_envelope("laptop-a", "office-hub-1", "run build");

        let mac = compute_origin_mac(psk, &env);
        assert_eq!(mac.len(), 64);
        assert!(verify_origin_mac(psk, &env, &mac));
        assert!(!verify_origin_mac(other_psk, &env, &mac));

        // Tampering any signed field invalidates the MAC.
        let mut tampered_text = env.clone();
        tampered_text.text = "run rm -rf".to_string();
        assert!(!verify_origin_mac(psk, &tampered_text, &mac));

        let mut tampered_sender = env.clone();
        tampered_sender.from_device = "office-hub-2".to_string();
        assert!(!verify_origin_mac(psk, &tampered_sender, &mac));

        let mut tampered_ttl = env.clone();
        tampered_ttl.expires_at_ms += 1000;
        assert!(!verify_origin_mac(psk, &tampered_ttl, &mac));

        // Phase 1 SendEnvelope JSON without hop_count/via/origin_mac deserializes cleanly.
        let phase1_frame = serde_json::json!({
            "type": "send_envelope",
            "envelope": env,
        });
        let parsed: MeshWireFrame = serde_json::from_value(phase1_frame).unwrap();
        assert!(matches!(
            parsed,
            MeshWireFrame::SendEnvelope {
                hop_count: 0,
                ref via,
                origin_mac: None,
                ..
            } if via.is_empty()
        ));

        // `"type": "deliver"` alias also deserializes into SendEnvelope.
        let deliver_alias = serde_json::json!({
            "type": "deliver",
            "envelope": env,
            "hop_count": 1,
            "via": ["office-hub-2"],
            "origin_mac": mac,
        });
        let parsed_alias: MeshWireFrame = serde_json::from_value(deliver_alias).unwrap();
        assert!(matches!(
            parsed_alias,
            MeshWireFrame::SendEnvelope {
                hop_count: 1,
                ref via,
                origin_mac: Some(_),
                ..
            } if via == &vec!["office-hub-2".to_string()]
        ));
    }

    #[test]
    fn route_advert_zone_filtering_and_hop_loop_guards() {
        let entries = vec![
            RouteAdvertEntry {
                device_id: "office-hub-1".into(),
                zone: Some("office".into()),
                via_hub: None,
                hop_count: 1,
                node_state: NodeReadiness::Ready,
                rtt_ms: Some(4),
                telemetry: None,
            },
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
                device_id: "office-edge".into(),
                zone: Some("office".into()),
                via_hub: Some("office-hub-1".into()),
                hop_count: 2,
                node_state: NodeReadiness::Sleeping,
                rtt_ms: Some(12),
                telemetry: None,
            },
            RouteAdvertEntry {
                device_id: "office-too-far".into(),
                zone: Some("office".into()),
                via_hub: Some("office-hub-1".into()),
                hop_count: 3, // >= MAX_MESH_HOPS -> cannot be advertised further
                node_state: NodeReadiness::Ready,
                rtt_ms: Some(20),
                telemetry: None,
            },
            RouteAdvertEntry {
                device_id: "home-hub".into(),
                zone: Some("home".into()),
                via_hub: None,
                hop_count: 1,
                node_state: NodeReadiness::Ready,
                rtt_ms: Some(3),
                telemetry: None,
            },
            RouteAdvertEntry {
                device_id: "unzoned-peer".into(),
                zone: None,
                via_hub: None,
                hop_count: 1,
                node_state: NodeReadiness::Ready,
                rtt_ms: Some(2),
                telemetry: None,
            },
        ];

        // Strict zone isolation: recipient in `office` sees ONLY `office` entries < MAX_MESH_HOPS,
        // never itself (split horizon), never `home`, never unzoned peers!
        let filtered =
            filter_route_advert_for_zone(&entries, "office-hub-2", Some("office"), false);
        let ids: Vec<&str> = filtered.iter().map(|e| e.device_id.as_str()).collect();
        assert_eq!(ids, vec!["office-hub-1", "office-edge"]);

        // Hop limit & loop detection checks.
        assert!(validate_forward_hop("office-hub-2", "laptop-a", 0, &[]).is_ok());
        assert!(
            validate_forward_hop("office-hub-2", "laptop-a", 2, &["office-hub-1".into()]).is_ok()
        );
        assert_eq!(
            validate_forward_hop("office-hub-2", "laptop-a", 3, &["office-hub-1".into()]),
            Err((400, "hop_limit_exceeded"))
        );
        assert_eq!(
            validate_forward_hop("office-hub-2", "laptop-a", 1, &["office-hub-2".into()]),
            Err((400, "loop_detected"))
        );
        assert_eq!(
            validate_forward_hop("office-hub-2", "office-hub-2", 0, &[]),
            Err((400, "loop_detected"))
        );

        // Router backbone target selection strictly excludes cross-zone peers when relay disabled.
        let router_cfg: Config = toml::from_str(
            r#"
            [mesh]
            device_id = "office-hub-1"
            role = "router"
            listen_addr = "100.64.0.10:17421"
            allow_cross_zone_relay = false

            [zones.office]
            hubs = ["office-hub-1", "office-hub-2"]

            [peers.office-hub-2]
            ssh_host = "100.64.0.11"
            zone = "office"
            ws_url = "ws://100.64.0.11:17421/mesh"

            [peers.home-hub]
            ssh_host = "100.64.0.20"
            zone = "home"
            ws_url = "ws://100.64.0.20:17421/mesh"
            "#,
        )
        .unwrap();
        let backbone = resolve_router_backbone_targets(&router_cfg);
        assert_eq!(
            backbone,
            vec![("office-hub-2".to_string(), Some("office".to_string()))]
        );
        assert!(should_prefer_outbound_router_link(
            "office-hub-1",
            "office-hub-2"
        ));
        assert!(!should_prefer_outbound_router_link(
            "office-hub-2",
            "office-hub-1"
        ));
        assert!(check_zone_isolation(&router_cfg, Some("office"), None).is_err());
        assert!(check_zone_isolation(&router_cfg, None, None).is_ok());
    }

    #[test]
    fn peer_telemetry_serde_and_dev80_wire_compat() {
        // Legacy dev.80 frames omitting `telemetry` deserialize cleanly with `telemetry: None`.
        let legacy_hello = serde_json::json!({
            "type": "hello",
            "schema": 1,
            "device_id": "laptop-a",
            "instance_id": "default",
            "role": "sed",
            "zone": "home",
            "node_state": "ready",
            "client_nonce": "00112233",
            "ts_ms": 1_750_000_000_000i64
        });
        assert!(matches!(
            serde_json::from_value::<MeshWireFrame>(legacy_hello).unwrap(),
            MeshWireFrame::Hello {
                telemetry: None,
                ..
            }
        ));

        let legacy_auth_ok = serde_json::json!({
            "type": "auth_ok",
            "server_mac": "abcd",
            "server_device_id": "hub-home",
            "server_zone": "home"
        });
        assert!(matches!(
            serde_json::from_value::<MeshWireFrame>(legacy_auth_ok).unwrap(),
            MeshWireFrame::AuthOk {
                telemetry: None,
                ..
            }
        ));

        let legacy_ping = serde_json::json!({
            "type": "ping",
            "seq": 7,
            "ts_ms": 1_750_000_000_000i64,
            "reason": "keepalive"
        });
        assert!(matches!(
            serde_json::from_value::<MeshWireFrame>(legacy_ping).unwrap(),
            MeshWireFrame::Ping {
                telemetry: None,
                ..
            }
        ));

        let legacy_pong = serde_json::json!({
            "type": "pong",
            "seq": 7,
            "ts_ms": 1_750_000_000_000i64
        });
        assert!(matches!(
            serde_json::from_value::<MeshWireFrame>(legacy_pong).unwrap(),
            MeshWireFrame::Pong {
                telemetry: None,
                ..
            }
        ));

        // Roundtrip with populated PeerTelemetry and verify skip_serializing_if when None.
        let sample = PeerTelemetry {
            app_version: Some("0.4.1-dev.81".into()),
            moss_name: Some("Moss".into()),
            host_mode: true,
            running_sessions: 3,
            slack_connected: true,
        };
        let ping_with = MeshWireFrame::Ping {
            seq: 9,
            ts_ms: 1_750_000_000_000,
            reason: "keepalive".into(),
            telemetry: Some(sample.clone()),
        };
        let wire_str = serde_json::to_string(&ping_with).unwrap();
        assert!(wire_str.contains("\"telemetry\""));
        let decoded: MeshWireFrame = serde_json::from_str(&wire_str).unwrap();
        assert_eq!(decoded, ping_with);

        let pong_without = MeshWireFrame::Pong {
            seq: 9,
            ts_ms: 1_750_000_000_000,
            telemetry: None,
        };
        let wire_none = serde_json::to_string(&pong_without).unwrap();
        assert!(!wire_none.contains("telemetry"));

        // Legacy RouteAdvertEntry without `via_hub` or `telemetry` (dev.81) deserializes cleanly.
        let legacy_route: RouteAdvertEntry = serde_json::from_str(
            r#"{"device_id":"hub-a","zone":"home","hop_count":1,"node_state":"ready","rtt_ms":4}"#,
        )
        .unwrap();
        assert!(legacy_route.via_hub.is_none());
        assert!(legacy_route.telemetry.is_none());
        let legacy_reencoded = serde_json::to_string(&legacy_route).unwrap();
        assert!(!legacy_reencoded.contains("telemetry"));

        // RouteAdvertEntry with telemetry roundtrips cleanly.
        let route_with_telem = RouteAdvertEntry {
            device_id: "hub-b".into(),
            zone: Some("home".into()),
            via_hub: Some("hub-a".into()),
            hop_count: 2,
            node_state: NodeReadiness::Ready,
            rtt_ms: Some(9),
            telemetry: Some(sample.clone()),
        };
        let route_wire = serde_json::to_string(&route_with_telem).unwrap();
        assert!(route_wire.contains("\"telemetry\""));
        let route_decoded: RouteAdvertEntry = serde_json::from_str(&route_wire).unwrap();
        assert_eq!(route_decoded, route_with_telem);
    }

    #[test]
    fn list_sessions_wire_and_uds_frames_roundtrip_and_default_cleanly() {
        let req = MeshWireFrame::ListSessionsReq {
            request_id: "req-001".into(),
            target_device: "hub-b".into(),
            include_all: false,
            hop_count: 1,
            via: vec!["hub-a".into()],
        };
        let req_wire = serde_json::to_string(&req).unwrap();
        assert!(req_wire.contains("\"type\":\"list_sessions_req\""));
        assert_eq!(
            serde_json::from_str::<MeshWireFrame>(&req_wire).unwrap(),
            req
        );

        // Minimal ListSessionsReq omitting defaulted fields parses cleanly.
        let min_req: MeshWireFrame = serde_json::from_str(
            r#"{"type":"list_sessions_req","request_id":"req-002","target_device":"hub-a"}"#,
        )
        .unwrap();
        assert_eq!(
            min_req,
            MeshWireFrame::ListSessionsReq {
                request_id: "req-002".into(),
                target_device: "hub-a".into(),
                include_all: false,
                hop_count: 0,
                via: Vec::new(),
            }
        );

        let summary = RemoteSessionSummary {
            slot_id: "slot-1".into(),
            name: "api-worker".into(),
            agent: "claude".into(),
            status: "running".into(),
            activity: "working".into(),
            busy: true,
            attention: Some("permission".into()),
            cwd_label: Some("~/work/proj".into()),
            last_active_ms: Some(1_760_000_000_000),
        };
        let resp = MeshWireFrame::ListSessionsResp {
            request_id: "req-001".into(),
            from_device: "hub-b".into(),
            ok: true,
            sessions: vec![summary.clone()],
            error: None,
        };
        let resp_wire = serde_json::to_string(&resp).unwrap();
        assert!(resp_wire.contains("\"type\":\"list_sessions_resp\""));
        assert!(!resp_wire.contains("\"error\""));
        assert_eq!(
            serde_json::from_str::<MeshWireFrame>(&resp_wire).unwrap(),
            resp
        );

        // UDS request & response roundtrip.
        let uds_req = LocalMeshRequest::ListSessions {
            peer: "hub-b".into(),
            include_all: true,
        };
        let uds_req_json = serde_json::to_string(&uds_req).unwrap();
        assert!(uds_req_json.contains("\"op\":\"list_sessions\""));
        assert!(matches!(
            serde_json::from_str::<LocalMeshRequest>(&uds_req_json).unwrap(),
            LocalMeshRequest::ListSessions { ref peer, include_all: true } if peer == "hub-b"
        ));

        let uds_resp = LocalMeshResponse::Sessions {
            peer: "hub-b".into(),
            zone: Some("office".into()),
            rtt_ms: 7,
            hop_count: 2,
            via_hub: Some("hub-a".into()),
            sessions: vec![summary],
        };
        let uds_resp_json = serde_json::to_string(&uds_resp).unwrap();
        assert!(uds_resp_json.contains("\"result\":\"sessions\""));
        assert!(matches!(
            serde_json::from_str::<LocalMeshResponse>(&uds_resp_json).unwrap(),
            LocalMeshResponse::Sessions {
                ref peer,
                hop_count: 2,
                ref sessions,
                ..
            } if peer == "hub-b" && sessions.len() == 1
        ));
    }
}
