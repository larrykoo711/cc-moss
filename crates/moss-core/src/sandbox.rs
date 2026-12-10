//! Read-only external container / sandbox environment detector.
//!
//! Purely observational: inspects well-known container marker files,
//! `/proc/1/cgroup` (bounded read), and standard environment variables.
//! Never spawns processes, creates sandboxes, or makes privileged calls.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Maximum bytes read from `/proc/1/cgroup` so a malformed or synthetic file
/// can never cause unbounded allocation.
const MAX_CGROUP_BYTES: u64 = 64 * 1024;

/// Environment variables consulted by [`detect`].
const PROBED_ENV_KEYS: &[&str] = &[
    "CODESPACES",
    "REMOTE_CONTAINERS",
    "APP_SANDBOX_CONTAINER_ID",
    "KUBERNETES_SERVICE_HOST",
    "container",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxKind {
    Docker,
    Podman,
    Container,
    Codespaces,
    Devcontainer,
    AppSandbox,
    Kubernetes,
}

impl SandboxKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Docker => "docker",
            Self::Podman => "podman",
            Self::Container => "container",
            Self::Codespaces => "codespaces",
            Self::Devcontainer => "devcontainer",
            Self::AppSandbox => "app_sandbox",
            Self::Kubernetes => "kubernetes",
        }
    }

    fn priority(self) -> u8 {
        match self {
            Self::Codespaces => 7,
            Self::Devcontainer => 6,
            Self::Kubernetes => 5,
            Self::AppSandbox => 4,
            Self::Podman => 3,
            Self::Docker => 2,
            Self::Container => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxStatus {
    pub detected: bool,
    pub kind: Option<SandboxKind>,
    pub signals: Vec<String>,
}

#[derive(Debug, Default, Clone)]
pub struct SandboxProbeInput {
    pub dockerenv_exists: bool,
    pub containerenv_exists: bool,
    pub cgroup_text: Option<String>,
    pub env: BTreeMap<String, String>,
}

/// Pure, deterministic sandbox classification from collected host signals.
pub fn detect_with(input: &SandboxProbeInput) -> SandboxStatus {
    let mut signals: Vec<String> = Vec::new();
    let mut kind: Option<SandboxKind> = None;

    let mut record = |sig: String, candidate: SandboxKind| {
        signals.push(sig);
        if kind.is_none_or(|cur| candidate.priority() > cur.priority()) {
            kind = Some(candidate);
        }
    };

    if input.dockerenv_exists {
        record("file:/.dockerenv".to_string(), SandboxKind::Docker);
    }
    if input.containerenv_exists {
        record("file:/run/.containerenv".to_string(), SandboxKind::Podman);
    }

    if let Some(cgroup) = input.cgroup_text.as_deref() {
        for line in cgroup.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            // Standard `/proc/1/cgroup` format is `hierarchy:controllers:path`.
            // Restrict matching to the path field when present so normal host
            // lines like `0::/` never false-positive.
            let path = trimmed
                .splitn(3, ':')
                .nth(2)
                .unwrap_or(trimmed)
                .to_ascii_lowercase();
            if path.contains("kubepods") {
                record("cgroup:kubepods".to_string(), SandboxKind::Kubernetes);
            }
            if path.contains("docker") {
                record("cgroup:docker".to_string(), SandboxKind::Docker);
            }
            if path.contains("libpod") {
                record("cgroup:libpod".to_string(), SandboxKind::Podman);
            } else if path.contains("podman") {
                record("cgroup:podman".to_string(), SandboxKind::Podman);
            }
            if path.contains("containerd") {
                record("cgroup:containerd".to_string(), SandboxKind::Container);
            }
            if path.contains("lxc") {
                record("cgroup:lxc".to_string(), SandboxKind::Container);
            }
        }
    }

    if input
        .env
        .get("CODESPACES")
        .is_some_and(|v| is_truthy_env(v))
    {
        record("env:CODESPACES".to_string(), SandboxKind::Codespaces);
    }
    if input
        .env
        .get("REMOTE_CONTAINERS")
        .is_some_and(|v| is_truthy_env(v))
    {
        record(
            "env:REMOTE_CONTAINERS".to_string(),
            SandboxKind::Devcontainer,
        );
    }
    if input
        .env
        .get("APP_SANDBOX_CONTAINER_ID")
        .is_some_and(|v| !v.trim().is_empty())
    {
        record(
            "env:APP_SANDBOX_CONTAINER_ID".to_string(),
            SandboxKind::AppSandbox,
        );
    }
    if input
        .env
        .get("KUBERNETES_SERVICE_HOST")
        .is_some_and(|v| !v.trim().is_empty())
    {
        record(
            "env:KUBERNETES_SERVICE_HOST".to_string(),
            SandboxKind::Kubernetes,
        );
    }
    if let Some(raw) = input.env.get("container") {
        let trimmed = raw.trim();
        let lower = trimmed.to_ascii_lowercase();
        if !lower.is_empty() && !matches!(lower.as_str(), "false" | "0" | "no" | "off" | "none") {
            let candidate = match lower.as_str() {
                "docker" => SandboxKind::Docker,
                "podman" | "libpod" => SandboxKind::Podman,
                _ => SandboxKind::Container,
            };
            let sig = if lower.len() <= 32
                && lower
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            {
                format!("env:container={lower}")
            } else {
                "env:container".to_string()
            };
            record(sig, candidate);
        }
    }

    signals.sort();
    signals.dedup();
    let detected = !signals.is_empty();
    SandboxStatus {
        detected,
        kind: detected.then_some(kind).flatten(),
        signals,
    }
}

/// Detect whether the current process is running inside an external container
/// or sandbox environment using read-only host probes.
pub fn detect() -> SandboxStatus {
    let mut env = BTreeMap::new();
    for &key in PROBED_ENV_KEYS {
        if let Ok(val) = std::env::var(key) {
            env.insert(key.to_string(), val);
        }
    }
    let input = SandboxProbeInput {
        dockerenv_exists: Path::new("/.dockerenv").exists(),
        containerenv_exists: Path::new("/run/.containerenv").exists(),
        cgroup_text: read_bounded_file(Path::new("/proc/1/cgroup"), MAX_CGROUP_BYTES),
        env,
    };
    detect_with(&input)
}

fn is_truthy_env(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    !lower.is_empty() && !matches!(lower.as_str(), "false" | "0" | "no" | "off")
}

fn read_bounded_file(path: &Path, limit: u64) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut buf = Vec::new();
    file.take(limit).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    #[test]
    fn detect_host_clean_returns_false() {
        let empty = detect_with(&SandboxProbeInput::default());
        assert_eq!(
            empty,
            SandboxStatus {
                detected: false,
                kind: None,
                signals: vec![],
            }
        );

        // Plain Linux host `/proc/1/cgroup` must never false-positive.
        let linux_host = detect_with(&SandboxProbeInput {
            cgroup_text: Some("0::/\n1:name=systemd:/init.scope\n".to_string()),
            ..SandboxProbeInput::default()
        });
        assert!(!linux_host.detected);
        assert_eq!(linux_host.kind, None);
        assert!(linux_host.signals.is_empty());

        // Explicit falsy env flags must not trigger detection.
        let falsy = detect_with(&SandboxProbeInput {
            env: env_of(&[
                ("CODESPACES", "false"),
                ("REMOTE_CONTAINERS", "0"),
                ("APP_SANDBOX_CONTAINER_ID", "   "),
                ("KUBERNETES_SERVICE_HOST", ""),
                ("container", "none"),
            ]),
            ..SandboxProbeInput::default()
        });
        assert!(!falsy.detected);
        assert_eq!(falsy.kind, None);
        assert!(falsy.signals.is_empty());
    }

    #[test]
    fn detect_all_sandbox_signals() {
        // /.dockerenv
        let s = detect_with(&SandboxProbeInput {
            dockerenv_exists: true,
            ..SandboxProbeInput::default()
        });
        assert!(s.detected);
        assert_eq!(s.kind, Some(SandboxKind::Docker));
        assert_eq!(s.signals, vec!["file:/.dockerenv"]);

        // /run/.containerenv
        let s = detect_with(&SandboxProbeInput {
            containerenv_exists: true,
            ..SandboxProbeInput::default()
        });
        assert!(s.detected);
        assert_eq!(s.kind, Some(SandboxKind::Podman));
        assert_eq!(s.signals, vec!["file:/run/.containerenv"]);

        // /proc/1/cgroup markers
        for (line, expected_kind, expected_sig) in [
            (
                "0::/docker/abcdef123456\n",
                SandboxKind::Docker,
                "cgroup:docker",
            ),
            (
                "12:pids:/kubepods.slice/kubepods-burstable.slice/pod123\n",
                SandboxKind::Kubernetes,
                "cgroup:kubepods",
            ),
            (
                "0::/machine.slice/libpod-1234.scope\n",
                SandboxKind::Podman,
                "cgroup:libpod",
            ),
            (
                "0::/system.slice/containerd.service/abc\n",
                SandboxKind::Container,
                "cgroup:containerd",
            ),
        ] {
            let s = detect_with(&SandboxProbeInput {
                cgroup_text: Some(line.to_string()),
                ..SandboxProbeInput::default()
            });
            assert!(s.detected, "{line:?}");
            assert_eq!(s.kind, Some(expected_kind), "{line:?}");
            assert_eq!(s.signals, vec![expected_sig], "{line:?}");
        }

        // CODESPACES=true vs CODESPACES=false
        let cs_true = detect_with(&SandboxProbeInput {
            env: env_of(&[("CODESPACES", "true")]),
            ..SandboxProbeInput::default()
        });
        assert!(cs_true.detected);
        assert_eq!(cs_true.kind, Some(SandboxKind::Codespaces));
        assert_eq!(cs_true.signals, vec!["env:CODESPACES"]);

        let cs_false = detect_with(&SandboxProbeInput {
            env: env_of(&[("CODESPACES", "false")]),
            ..SandboxProbeInput::default()
        });
        assert!(!cs_false.detected);
        assert_eq!(cs_false.kind, None);

        // REMOTE_CONTAINERS=true
        let rc = detect_with(&SandboxProbeInput {
            env: env_of(&[("REMOTE_CONTAINERS", "true")]),
            ..SandboxProbeInput::default()
        });
        assert!(rc.detected);
        assert_eq!(rc.kind, Some(SandboxKind::Devcontainer));
        assert_eq!(rc.signals, vec!["env:REMOTE_CONTAINERS"]);

        // APP_SANDBOX_CONTAINER_ID
        let app = detect_with(&SandboxProbeInput {
            env: env_of(&[("APP_SANDBOX_CONTAINER_ID", "com.example.sandbox")]),
            ..SandboxProbeInput::default()
        });
        assert!(app.detected);
        assert_eq!(app.kind, Some(SandboxKind::AppSandbox));
        assert_eq!(app.signals, vec!["env:APP_SANDBOX_CONTAINER_ID"]);

        // KUBERNETES_SERVICE_HOST
        let k8s = detect_with(&SandboxProbeInput {
            env: env_of(&[("KUBERNETES_SERVICE_HOST", "10.96.0.1")]),
            ..SandboxProbeInput::default()
        });
        assert!(k8s.detected);
        assert_eq!(k8s.kind, Some(SandboxKind::Kubernetes));
        assert_eq!(k8s.signals, vec!["env:KUBERNETES_SERVICE_HOST"]);

        // container=podman / container=oci
        let podman = detect_with(&SandboxProbeInput {
            env: env_of(&[("container", "podman")]),
            ..SandboxProbeInput::default()
        });
        assert!(podman.detected);
        assert_eq!(podman.kind, Some(SandboxKind::Podman));
        assert_eq!(podman.signals, vec!["env:container=podman"]);

        let oci = detect_with(&SandboxProbeInput {
            env: env_of(&[("container", "oci")]),
            ..SandboxProbeInput::default()
        });
        assert!(oci.detected);
        assert_eq!(oci.kind, Some(SandboxKind::Container));
        assert_eq!(oci.signals, vec!["env:container=oci"]);

        // Multiple signals: deterministic sorted & deduplicated signals + highest-specificity kind.
        let multi = detect_with(&SandboxProbeInput {
            dockerenv_exists: true,
            containerenv_exists: false,
            cgroup_text: Some("0::/docker/aaa\n1:cpu:/docker/aaa\n".to_string()),
            env: env_of(&[("CODESPACES", "true"), ("REMOTE_CONTAINERS", "true")]),
        });
        assert!(multi.detected);
        assert_eq!(multi.kind, Some(SandboxKind::Codespaces));
        assert_eq!(
            multi.signals,
            vec![
                "cgroup:docker",
                "env:CODESPACES",
                "env:REMOTE_CONTAINERS",
                "file:/.dockerenv",
            ]
        );
    }

    #[test]
    fn detect_serializes_as_doctor_json_contract() {
        let status = detect_with(&SandboxProbeInput {
            env: env_of(&[("REMOTE_CONTAINERS", "true")]),
            ..SandboxProbeInput::default()
        });
        let val = serde_json::to_value(&status).unwrap();
        assert_eq!(
            val,
            serde_json::json!({
                "detected": true,
                "kind": "devcontainer",
                "signals": ["env:REMOTE_CONTAINERS"],
            })
        );
    }

    #[test]
    fn read_bounded_file_survives_multibyte_utf8_truncation() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cgroup");
        // Prefix is 15 ASCII bytes + a 3-byte UTF-8 character (`中`); slicing at 17 bytes
        // cuts mid-codepoint, which `read_to_string` would fail with `None`.
        std::fs::write(&file, "0::/docker/abc\n中文tail").unwrap();
        let text = read_bounded_file(&file, 17).expect("lossy bounded read must not return None");
        assert!(text.starts_with("0::/docker/abc\n"), "{text:?}");
        let status = detect_with(&SandboxProbeInput {
            cgroup_text: Some(text),
            ..SandboxProbeInput::default()
        });
        assert!(status.detected);
        assert_eq!(status.kind, Some(SandboxKind::Docker));
        assert_eq!(status.signals, vec!["cgroup:docker"]);
    }
}
