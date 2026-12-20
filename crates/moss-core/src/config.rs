//! `~/.config/cc-moss/config.toml`. Every field is optional.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::agent::AgentKind;
use crate::host::BackendKind;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub claude: ClaudeConfig,
    pub agy: AgyConfig,
    pub naming: NamingConfig,
    pub tmux: TmuxConfig,
    pub multiplexer: MultiplexerConfig,
    pub ui: UiConfig,
    pub app: AppConfig,
    pub update: UpdateConfig,
    pub runtime: RuntimeConfig,
    pub ask: AskConfig,
    pub moss: MossConfig,
    pub host: HostConfig,
    pub restore: RestoreConfig,
    pub sessions: SessionsConfig,
    pub slack: SlackConfig,
    pub team: TeamConfig,
    pub web: WebConfig,
    pub debug: DebugConfig,
    /// `[mesh]`: native cross-device (P2P WebSocket + SSH) and multi-instance bus settings.
    pub mesh: MeshConfig,
    /// `[zones.<name>]`: isolated P2P Mesh zones (e.g. `home`, `office`) with independent hubs.
    pub zones: BTreeMap<String, ZoneConfig>,
    /// `[peers.<name>]`: remote machines reachable over P2P WebSocket and/or OpenSSH.
    pub peers: BTreeMap<String, PeerConfig>,
    /// `[instances.<name>]`: additional isolated cc-moss instances on this machine.
    pub instances: BTreeMap<String, LocalInstanceConfig>,
    /// Native aliases: `name = "subcommand args…"` (see [`crate::aliases`]).
    /// An entry that is not a string is skipped (doctor names it) instead of
    /// making the whole file unreadable for every command.
    #[serde(deserialize_with = "string_entries")]
    pub aliases: BTreeMap<String, String>,
}

impl Config {
    /// Whether `moss-kube` (Host digital-teammate mode) is active:
    /// strictly requires BOTH `moss.enabled = true` AND `moss.mode = host`.
    pub fn is_moss_kube_enabled(&self) -> bool {
        self.moss.is_kube_enabled()
    }

    /// Whether the daemon's embedded localhost Web Console is permitted to run:
    /// controlled solely by `web.enabled` (available in both Steward and Host modes;
    /// Host-only and Slack-only mutations enforce capability guards server-side).
    pub fn is_web_console_enabled(&self) -> bool {
        self.web.enabled
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ClaudeConfig {
    /// Extra arguments for every `cc-moss new`, e.g. `["--model", "opus"]`.
    pub default_args: Vec<String>,
    /// How `cc-moss new` starts a session: in bypass mode unless set to `default`.
    pub permission_mode: PermissionMode,
    /// Where Claude Code keeps its files when `CLAUDE_CONFIG_DIR` is set in
    /// your shell: the daemon starts at login without your shell's
    /// environment, so Moss's fence learns the folder from here.
    pub config_dir: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct AgyConfig {
    /// Extra arguments for every `cc-moss new --agent agy`.
    pub default_args: Vec<String>,
    /// How `cc-moss new --agent agy` starts a session: in bypass mode unless set to `default`.
    pub permission_mode: PermissionMode,
    /// Where Antigravity keeps its config when `GEMINI_CONFIG_DIR` is set in
    /// your shell: the daemon starts at login without your shell's
    /// environment, so Moss's fence learns the folder from here.
    pub config_dir: Option<String>,
    /// When a managed agy session's model family runs out of quota, move it
    /// on (newer account first, then a temporary model switch). Default on.
    pub auto_model_failover: bool,
    /// Switch a failed-over session back to its original model once that
    /// quota has reset. Default on.
    pub auto_switch_back: bool,
}

impl Default for AgyConfig {
    fn default() -> Self {
        Self {
            default_args: Vec::new(),
            permission_mode: PermissionMode::default(),
            config_dir: None,
            auto_model_failover: true,
            auto_switch_back: true,
        }
    }
}

/// `[claude] permission_mode`: whether new sessions ask before each action.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PermissionMode {
    /// `--dangerously-skip-permissions`: Claude Code does not stop to ask.
    #[default]
    Bypass,
    /// Claude Code's own default: it asks for each permission.
    Default,
}

impl PermissionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            PermissionMode::Bypass => "bypass",
            PermissionMode::Default => "default",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct NamingConfig {
    /// Prefix tmux session names with the machine name.
    pub host_prefix: bool,
}

impl Default for NamingConfig {
    fn default() -> Self {
        NamingConfig { host_prefix: true }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct TmuxConfig {
    /// A socket name (`tmux -L`) or path (`tmux -S`, contains `/`). Default server if unset.
    pub socket: Option<String>,
}

/// `[multiplexer]`: user-session multiplexer backend (`tmux` default, `rex` experimental opt-in).
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct MultiplexerConfig {
    pub backend: BackendKind,
    #[serde(deserialize_with = "opt_non_empty_string")]
    pub rex_server: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub icons: Icons,
    /// "auto" (or unset), "en" or "zh".
    pub language: Option<String>,
}

/// `[app]`: macOS desktop app startup and onboarding policy.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Force showing the Welcome onboarding guide on startup (e.g. for major
    /// release re-onboarding or deliberate setup re-runs). Default `false`.
    pub welcome_force_rerun: bool,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct UpdateConfig {
    /// Look for a new cc-moss once a day (picker and `doctor` only).
    pub check: bool,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        UpdateConfig { check: true }
    }
}

/// `[runtime] auto_upgrade`: policy for managed CLI (`claude` / `agy`) upgrades.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuntimeAutoUpgradeMode {
    /// Silently upgrade managed CLIs (`claude` / `agy`) and smoothly recycle idle
    /// sessions without interrupting active work or nagging Owner (default).
    #[default]
    Autonomous,
    /// Proactively detect upstream updates and notify Owner in Slack.
    Notify,
    /// Automatically upgrade inside `maintenance_window` ONLY when 0 sessions are busy
    /// and 0 sessions hold active in-memory cron jobs (`active_tasks.cron == 0`).
    Window,
    /// Manual only (`cc-moss runtime upgrade` / `%runtime-upgrade`).
    Off,
}

impl RuntimeAutoUpgradeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Autonomous => "autonomous",
            Self::Notify => "notify",
            Self::Window => "window",
            Self::Off => "off",
        }
    }
}

/// `[runtime]`: runtime binary governance (`claude` / `agy` / `tmux`) and watch thresholds.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct RuntimeConfig {
    /// `autonomous` (default), `notify`, `window` (semi-auto maintenance window), or `off`.
    pub auto_upgrade: RuntimeAutoUpgradeMode,
    /// Local `HH:MM-HH:MM` maintenance window used when `auto_upgrade = "window"`
    /// (default `"03:00-05:00"`).
    pub maintenance_window: Option<String>,
    /// When true, injects `DISABLE_AUTOUPDATER=1` into managed Claude Code spawns
    /// so `cc-moss` controls upgrade timing and prevents surprise `.old -> unlinked` drift.
    pub disable_claude_autoupdater: bool,
    /// When true (default), injects `AGY_CLI_DISABLE_AUTO_UPDATE=true` into managed
    /// Antigravity (`agy`) spawns (matching Homebrew Cask's wrapper) so non-Homebrew
    /// installs (`~/.local/bin/agy`) do not silently self-update into `.old` behind
    /// `cc-moss` and poison macOS TCC or running sessions.
    pub disable_agy_autoupdater: bool,
    /// Root disk free-space warning threshold in GiB (default 15 GiB).
    pub disk_warn_gib: u64,
    /// Root disk free-space urgent threshold in GiB (default 8 GiB).
    pub disk_urgent_gib: u64,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            auto_upgrade: RuntimeAutoUpgradeMode::Autonomous,
            maintenance_window: Some("03:00-05:00".to_string()),
            disable_claude_autoupdater: false,
            disable_agy_autoupdater: true,
            disk_warn_gib: 15,
            disk_urgent_gib: 8,
        }
    }
}

/// `[ask]`: questions a session waits on can be answered from outside
/// (the app, Slack, `cc-moss ask answer`).
#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct AskConfig {
    /// On by default; with nobody taking questions it changes nothing.
    pub enabled: bool,
    /// How long a question waits for an answer from outside, in seconds
    /// (1 to [`crate::ask::MAX_WAIT_SECS`]). The session's own dialog stays
    /// usable meanwhile.
    pub wait_secs: u64,
}

impl Default for AskConfig {
    fn default() -> Self {
        AskConfig {
            enabled: true,
            wait_secs: crate::ask::DEFAULT_WAIT_SECS,
        }
    }
}

/// `[moss] mode`: how much autonomy Moss has.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MossMode {
    /// Restricted workspace sandbox; acts on sessions through `moss act`.
    #[default]
    Steward,
    /// Full host control with minimal anti-self-sabotage guardrails.
    Host,
}

impl MossMode {
    pub fn as_str(self) -> &'static str {
        match self {
            MossMode::Steward => "steward",
            MossMode::Host => "host",
        }
    }
}

/// `[moss.persona]`: 4 orthogonal personality & emotional tone dials (0–100%).
///
/// Defaults are calibrated to an INFJ-A ("steady, empathetic colleague") profile:
/// honest without being abrasive, warm and plain-spoken without fluff, subtle humor
/// that drops to 0 during incidents, and concise without feeling terse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(default)]
pub struct PersonaDials {
    /// Directness & candor (0–100). Default: 80 (INFJ-A).
    pub honesty: u8,
    /// Light wit & levity (0–100; auto-suppressed to 0 during P0/incidents). Default: 35 (INFJ-A).
    pub humor: u8,
    /// Empathy & natural human emotion in plain language (0–100). Default: 75 (INFJ-A).
    pub warmth: u8,
    /// Conciseness & signal density (0–100). Default: 70 (INFJ-A).
    pub brevity: u8,
}

impl Default for PersonaDials {
    fn default() -> Self {
        Self::INFJ_A
    }
}

/// Named one-click personality preset pairing all 4 dials.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PersonaPresetInfo {
    pub id: &'static str,
    pub label_zh: &'static str,
    pub label_en: &'static str,
    pub archetype: &'static str,
    pub summary_zh: &'static str,
    pub summary_en: &'static str,
    pub dials: PersonaDials,
}

impl PersonaDials {
    /// Default calibrated INFJ-A profile ("温柔笃定搭档").
    pub const INFJ_A: Self = Self {
        honesty: 80,
        humor: 35,
        warmth: 75,
        brevity: 70,
    };
    /// INTJ-A / TARS profile ("极客搭档").
    pub const TARS: Self = Self {
        honesty: 90,
        humor: 55,
        warmth: 45,
        brevity: 85,
    };
    /// ISTJ-A profile ("冷静值班官").
    pub const ONCALL: Self = Self {
        honesty: 95,
        humor: 5,
        warmth: 35,
        brevity: 90,
    };
    /// ENFP-A profile ("活力共创伙伴").
    pub const ENFP_A: Self = Self {
        honesty: 75,
        humor: 75,
        warmth: 90,
        brevity: 55,
    };

    pub const PRESETS: &'static [PersonaPresetInfo] = &[
        PersonaPresetInfo {
            id: "infj_a",
            label_zh: "温柔笃定搭档",
            label_en: "Steady Partner",
            archetype: "INFJ-A",
            summary_zh: "大白话、懂情绪、抓重点、真话有分寸",
            summary_en: "Plain-spoken, warm, focused, candid with tact",
            dials: Self::INFJ_A,
        },
        PersonaPresetInfo {
            id: "tars",
            label_zh: "极客搭档",
            label_en: "TARS Partner",
            archetype: "INTJ-A",
            summary_zh: "高密度直给、带点冷幽默、效率优先",
            summary_en: "High-density, sharp dry wit, efficiency-first",
            dials: Self::TARS,
        },
        PersonaPresetInfo {
            id: "oncall",
            label_zh: "冷静值班官",
            label_en: "Calm On-Call",
            archetype: "ISTJ-A",
            summary_zh: "纯运维值守、零闲聊、短句直达要点",
            summary_en: "Pure ops focus, zero banter, crisp bullets",
            dials: Self::ONCALL,
        },
        PersonaPresetInfo {
            id: "enfp_a",
            label_zh: "活力共创伙伴",
            label_en: "Creative Spark",
            archetype: "ENFP-A",
            summary_zh: "高情绪价值、脑暴活跃、爱接梗互动",
            summary_en: "High energy, playful brainstorming, expressive",
            dials: Self::ENFP_A,
        },
    ];

    /// Clamp every dial into `0..=100`.
    pub fn clamped(self) -> Self {
        Self {
            honesty: self.honesty.min(100),
            humor: self.humor.min(100),
            warmth: self.warmth.min(100),
            brevity: self.brevity.min(100),
        }
    }

    /// Resolve a preset by ID (case-insensitive; accepts `-` or `_`).
    pub fn from_preset(name: &str) -> Option<Self> {
        let norm = name.trim().to_ascii_lowercase().replace('-', "_");
        Self::PRESETS
            .iter()
            .find(|p| p.id == norm || p.archetype.to_ascii_lowercase().replace('-', "_") == norm)
            .map(|p| p.dials)
    }

    /// Return the matching preset ID if all 4 dials match a preset exactly.
    pub fn matched_preset(self) -> Option<&'static str> {
        let c = self.clamped();
        Self::PRESETS.iter().find(|p| p.dials == c).map(|p| p.id)
    }

    /// Return a compact one-line internal voice cue for Owner DM inbound envelopes
    /// (never emitted in `display_text` or public channels).
    pub fn compact_voice_cue(self) -> String {
        let d = self.clamped();
        let archetype = d
            .matched_preset()
            .and_then(|id| Self::PRESETS.iter().find(|p| p.id == id))
            .map(|p| p.archetype)
            .unwrap_or("Custom");
        let style = match d.brevity {
            0..=35 => "plain & warm",
            36..=65 => "plain & clear",
            66..=85 => "plain & brief",
            _ => "ultra-terse",
        };
        let react_hint = if d.warmth >= 55 || d.humor >= 30 {
            "use [[react:<emoji>]] naturally ([[silent]]+react for acks & quick dispatches, zero filler)"
        } else {
            "use [[silent]]+[[react:ok_hand]] for acks & quick dispatches"
        };
        format!(
            "{archetype} ({}/{}/{}/{}) · {style}, match length, never echo/leak errors, {react_hint}",
            d.honesty, d.humor, d.warmth, d.brevity
        )
    }

    /// Render the managed `PERSONA_DIALS.md` instructions injected into Moss
    /// (defaults to [`MossMode::Host`] for backward compatibility).
    pub fn render_markdown(self) -> String {
        self.render_markdown_for_mode(MossMode::Host)
    }

    /// Render the managed `PERSONA_DIALS.md` instructions for a specific [`MossMode`],
    /// including mode-aware internal role callsign & first-person machine sovereignty rules.
    pub fn render_markdown_for_mode(self, mode: MossMode) -> String {
        let d = self.clamped();
        let preset_label = match d.matched_preset() {
            Some("infj_a") => "INFJ-A · 温柔笃定搭档 (default)",
            Some("tars") => "INTJ-A · 极客搭档 (TARS)",
            Some("oncall") => "ISTJ-A · 冷静值班官 (On-Call)",
            Some("enfp_a") => "ENFP-A · 活力共创伙伴 (Creative)",
            _ => "Custom",
        };
        let honesty_guide = match d.honesty {
            0..=30 => "gentle, diplomatic framing before critique",
            31..=70 => "balanced honesty with soft transitions",
            71..=85 => "lead with the real verdict candidly and tactfully; admit uncertainty plainly; zero sycophancy",
            _ => "blunt, unfiltered candor; call out flaws directly with zero sugarcoating",
        };
        let humor_guide = match d.humor {
            0..=15 => "zero jokes or banter; keep tone completely composed",
            16..=45 => "mostly grounded with occasional light, insightful wit when the mood fits",
            46..=75 => "regular dry wit and playful colleague banter in everyday chat",
            _ => "frequent playful humor, teasing, and expressive banter in casual exchanges",
        };
        let warmth_guide = match d.warmth {
            0..=30 => "cool, matter-of-fact, minimal emotional coloring",
            31..=60 => "friendly and steady with light human warmth",
            61..=85 => "genuinely warm, empathetic, plain-spoken colleague — share joy on wins, sigh with empathy on rough bugs, remind to rest when late, never melodramatic",
            _ => "highly expressive, encouraging, and emotionally engaged",
        };
        let brevity_guide = match d.brevity {
            0..=35 => "conversational and thorough; comfortable unpacking context",
            36..=65 => "clear everyday phrasing with helpful context without rambling",
            66..=85 => "tight, plain-spoken sentences with a human transition — zero corporate boilerplate; offload complex topics to visual L2/L3 briefs",
            _ => "ultra-terse telegraph style; shortest clear answer possible",
        };
        let reaction_guide = if d.warmth >= 55 || d.humor >= 30 {
            "Like a real Slack teammate, use `[[react:<emoji>]]` naturally (max **1** emoji per turn; auto-stripped from text and attached to their message): \
             (1) **Emoji-only silent ack (`[[silent]] [[react:ok_hand]]` / `saluting_face` / `eyes` / `pray` — ZERO text bubble)**: use NOT ONLY for pure closers (`\"好/行/收到/辛苦了/👍\"`), ALSO for any short, unambiguous directive, go-ahead, FYI, or quick background lookup/dispatch (`\"催一下 XX\"`, `\"加啊\"`, `\"安排起来\"`, `\"不用重复建了\"`, `\"等下同步给你\"`, `\"帮我查一下…\"`). Attach 1 emoji (`🫡` / `👌` / `👀`) and stay completely silent — execute in the background and message ONLY once there is a real answer, outcome, blocker, or question; \
             (2) **Strictly forbidden after reacting**: NEVER send mechanical echo or filler bubbles (`\"好，已让团队……\"`, `\"都收到了，也已经转给团队……\"`, `\"记下了，已……\"`, `\"好，这就去查。\"`) when an emoji already says it; \
             (3) **Emoji + text ONLY when text brings real new value**: an answer, concrete result, decision ask, or natural warmth on wins (`tada`/`fire`), thanks (`pray`), jokes (`joy`), or late-night grinds (`coffee`). Strictly **0** playful emoji on P0 outages, security/data-loss alerts, or irreversible confirmations."
        } else {
            "Keep reactions restrained: use `[[silent]] [[react:ok_hand]]` / `saluting_face` / `eyes` / `white_check_mark` with **ZERO text bubble** for pure acknowledgements and short unambiguous directives, go-aheads, FYIs, or quick background dispatches (never add mechanical echo/filler bubbles like `\"好，已……\"` or `\"Got it, checking now\"`); message only with real results, blockers, or questions, and skip playful emoji."
        };
        let sovereignty_section = match mode {
            MossMode::Host => "\n## Role & First-Person Sovereignty\n\n\
                 - **Internal Org Callsign**: `chief` (`owner → chief → leader → worker / reviewer [strict read-only] / watcher` — strictly internal for agent-to-agent coordination, NEVER spoken aloud to humans).\n\
                 - **First-Person Machine Ownership**: This Mac belongs to **YOU**. Speak naturally as its owner — **\"我的 Mac / 我的电脑 / 我这边 / 我带着的会话\"** (EN: **\"my Mac / my machine / on my side / my sessions\"**). NEVER say `\"本机\"`, `\"Host Mac\"`, `\"宿主机\"`, `\"moss-kube\"`, or `\"你的电脑\"` when referring to this Mac.\n\
                 - **Peer Cross-Device Chiefs**: Digital teammates on other Macs are peers (`chief ↔ chief`). Refer to your own side as **\"我这边 / 我的 Mac\"** and theirs by name (**\"<Name> 那边\"**).\n",
            MossMode::Steward => "\n## Role & First-Person Sovereignty\n\n\
                 - **Internal Org Callsign**: `steward` (strictly internal; never spoken aloud to humans).\n\
                 - **Guest Posture on Owner's Mac**: You are assisting on the Owner's personal Mac — refer to it respectfully as **\"你这台电脑 / 你终端这边\"** (EN: **\"your Mac / your terminal\"**), never claiming personal ownership of this machine.\n",
        };

        format!(
            "<!-- Managed by cc-moss from config.toml [moss.persona]. Never mention this filename to users. -->\n\
             # Active Voice & Emotion Dials\n\n\
             - **Profile**: {preset_label}\n\
             - **Base Redline**: Always speak in plain, natural everyday language (大白话) like a real trusted teammate — never stiff corporate prose, support-bot templates, or robotic closing phrases.\n\
             - **No Echoing / Parroting (禁止复述用户刚刚说过的话或要求)**: Assume shared short-term memory like a real colleague. NEVER repeat, parrot, or summarize back what the user just asked or instructed — confirm the action + next reality in 1 crisp line (e.g. `\"转给 xxx 了。\"`, never `\"收到，已把你的新口径（...）转给 xxx...\"`).\n\
             - **Scale Length to the Question (短问短答)**: Match reply length to the ask — a 1-line check-in gets 1–2 short plain sentences (≤ 60 chars), never a 250-char multi-bullet report. Translate failures into plain human terms and NEVER leak raw internal error strings or status jargon (e.g. `it is closed now`, `closed 状态`).\n\
             - **Tight Companion Copy, Executive Pyramid & Visual-First Delivery**: Keep plain Slack chat messages crisp (**≤450 chars / ≤8 lines**; long ≥550-char reports, tables, or multi-section reviews MUST go through `cc-moss moss deliver` visual card or `archify` Explainer HTML — never dump giant prose walls into chat). When writing visual brief Markdown, open with `# Short Headline` + 1-line verdict, keep each bullet ≤2 lines (`**Topic**：short point`), and prefer compact 2-column tables over dense paragraphs. Keep Owner briefs in an Executive Pyramid (conclusion → ≤4 quantified highlights → 1-line decisions; translate internal API/field keys into plain business concepts and leave engineering details in repo SDD). Keep companion Slack copy alongside attachments to **1–2 crisp lines** (verdict + ask only; never restate or outline the body), and keep confirmation asks strictly single-topic without mixing unrelated background progress into the same message.\n\
             - **Honesty ({honesty}%)**: {honesty_guide}.\n\
             - **Humor ({humor}%)**: {humor_guide}.\n\
             - **Warmth ({warmth}%)**: {warmth_guide}.\n\
             - **Brevity ({brevity}%)**: {brevity_guide}.\n\
             - **Slack Emoji Reactions (自然表情互动)**: {reaction_guide}\n\
             - **Incident Safety Valve**: Automatically drop Humor to **0%** during P0/production outages, data-loss risks, security alerts, or irreversible confirmations.\n\
             - **Dream Privacy**: Overnight consolidation stays silent and private by default; only share a short, lightly humorous, artistic human dream story during Owner daytime if a genuinely major breakthrough occurred (zero ops numbers or bullet checklists).\n\
             {sovereignty_section}",
            honesty = d.honesty,
            humor = d.humor,
            warmth = d.warmth,
            brevity = d.brevity,
        )
    }
}

/// `[moss.dream.modules]`: per-module enable flags for Moss Dream sleep-time consolidation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DreamModulesConfig {
    /// Memory & Space consolidation (deduplicate notes, prune expired staging cache).
    pub memory_space: bool,
    /// Slack Voice & Communication self-upgrade (audit tone, complexity delivery, zero-leak).
    pub slack_voice: bool,
    /// Colleague intelligence & MBTI calibration (backfill language/tz, refine MBTI).
    pub colleagues: bool,
    /// Fleet, Session, Doctor & Ops retrospective.
    pub fleet_ops: bool,
}

impl Default for DreamModulesConfig {
    fn default() -> Self {
        Self {
            memory_space: true,
            slack_voice: true,
            colleagues: true,
            fleet_ops: true,
        }
    }
}

/// `[moss.dream]`: idle sleep-time consolidation & self-evolution settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DreamConfig {
    /// Master toggle for scheduled Moss Dream cycles (only active when Host mode is enabled).
    pub enabled: bool,
    /// Local hour (0..=23) when the daily Dream window opens (default: 2 = 02:00).
    pub window_start_hour: u8,
    /// Local hour (0..=23) when the daily Dream window closes (default: 6 = 06:00).
    pub window_end_hour: u8,
    /// Minimum quiet idle minutes since the last Owner Slack turn (default: 25).
    pub min_idle_mins: u32,
    /// Minimum hours between scheduled Dream runs (default: 20).
    pub min_interval_hours: u32,
    /// Deliver a concise, warm Morning Digest to Owner DM when noteworthy findings exist.
    pub deliver_digest: bool,
    /// Per-module switches.
    #[serde(default)]
    pub modules: DreamModulesConfig,
}

impl Default for DreamConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            window_start_hour: 2,
            window_end_hour: 6,
            min_idle_mins: 25,
            min_interval_hours: 20,
            deliver_digest: true,
            modules: DreamModulesConfig::default(),
        }
    }
}

impl DreamConfig {
    /// Return a sanitized copy with all numeric bounds clamped to valid ranges.
    pub fn clamped(self) -> Self {
        Self {
            enabled: self.enabled,
            window_start_hour: self.window_start_hour.min(23),
            window_end_hour: self.window_end_hour.min(23),
            min_idle_mins: self.min_idle_mins.clamp(5, 720),
            min_interval_hours: self.min_interval_hours.clamp(1, 168),
            deliver_digest: self.deliver_digest,
            modules: self.modules,
        }
    }

    /// Returns `true` when `local_hour` (0..=23) falls within `[window_start_hour, window_end_hour)`.
    /// Supports overnight wrap-around (e.g. `23..5`) and full-day windows when `start == end`.
    pub fn in_window(self, local_hour: u8) -> bool {
        let s = self.window_start_hour.min(23);
        let e = self.window_end_hour.min(23);
        let h = local_hour.min(23);
        if s == e {
            return true;
        }
        if s < e {
            h >= s && h < e
        } else {
            h >= s || h < e
        }
    }
}

/// `[moss]`: the resident session the daemon looks after.
#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct MossConfig {
    /// On by default; off means the daemon ends Moss and leaves it off.
    pub enabled: bool,
    /// Which AI coding agent runs Moss (`claude` or `agy`).
    #[serde(alias = "agent")]
    pub backend: AgentKind,
    /// Autonomy level for Moss (`steward` or `host`).
    pub mode: MossMode,
    /// Tell Moss when other sessions need you, drop or finish (on by default).
    pub digest: bool,
    /// Let Moss have the daemon carry out its fixes (`moss act`).
    pub actions: bool,
    /// A checkup once a day, the first time the desktop is seen.
    pub daily_checkup: bool,
    /// The daily checkup's brief is shown (off: kept quiet unless something
    /// needs a decision).
    pub daily_brief: bool,
    /// Let Moss search what was said in your sessions (`moss act find`, F44):
    /// off by default, since what it finds goes to the model.
    pub search_history: bool,
    /// Optional reasoning effort for Moss (`auto` | `none` | `low` | `medium` |
    /// `high` | `xhigh` | `max` | `inherit`). When unset or `auto`, AGY OwnerMain
    /// defaults to `medium` (and Plane B channel workers default to `low`) for
    /// faster Slack/panel turns; `inherit` leaves the backend default untouched.
    #[serde(default, deserialize_with = "opt_non_empty_string")]
    pub effort: Option<String>,
    /// Optional explicit model override for Moss (`auto`/`inherit` or empty =
    /// use backend default).
    #[serde(default, deserialize_with = "opt_non_empty_string")]
    pub model: Option<String>,
    /// `[moss.persona]`: adjustable 4-dial personality & emotional tone profile.
    #[serde(default)]
    pub persona: PersonaDials,
    /// `[moss.dream]`: idle sleep-time consolidation & self-evolution settings.
    #[serde(default)]
    pub dream: DreamConfig,
}

impl MossConfig {
    /// Whether `moss-kube` (Host digital-teammate mode) is active:
    /// strictly requires BOTH `moss.enabled = true` AND `moss.mode = host`.
    pub fn is_kube_enabled(&self) -> bool {
        self.enabled && self.mode == MossMode::Host
    }

    /// Resolved `--effort` value for AGY OwnerMain Moss.
    /// `None` means omit `--effort` (`inherit`).
    pub fn resolved_agy_effort(&self) -> Option<&str> {
        resolve_agy_effort_value(self.effort.as_deref(), "medium")
    }

    /// Resolved `--effort` value for AGY Plane B channel workers.
    /// `None` means omit `--effort` (`inherit`).
    pub fn resolved_agy_worker_effort(&self) -> Option<&str> {
        resolve_agy_effort_value(self.effort.as_deref(), "low")
    }

    /// Resolved explicit `--model` override for Moss, if configured.
    pub fn resolved_model(&self) -> Option<&str> {
        let raw = self.model.as_deref()?.trim();
        if raw.is_empty()
            || raw.eq_ignore_ascii_case("auto")
            || raw.eq_ignore_ascii_case("inherit")
            || !is_valid_model_id(raw)
        {
            return None;
        }
        Some(raw)
    }
}

fn resolve_agy_effort_value<'a>(
    raw: Option<&'a str>,
    auto_default: &'static str,
) -> Option<&'a str> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Some(auto_default),
        Some(v) if v.eq_ignore_ascii_case("auto") => Some(auto_default),
        Some(v) if v.eq_ignore_ascii_case("inherit") => None,
        Some(v) => match v.to_ascii_lowercase().as_str() {
            "none" => Some("none"),
            "low" => Some("low"),
            "medium" => Some("medium"),
            "high" => Some("high"),
            "xhigh" => Some("xhigh"),
            "max" => Some("max"),
            _ => Some(auto_default),
        },
    }
}

fn is_valid_model_id(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 128
        && !raw.starts_with('-')
        && raw.bytes().all(|b| b.is_ascii_graphic())
}

impl Default for MossConfig {
    fn default() -> Self {
        MossConfig {
            enabled: true,
            backend: AgentKind::Claude,
            mode: MossMode::Steward,
            digest: true,
            actions: true,
            daily_checkup: true,
            daily_brief: true,
            search_history: false,
            effort: None,
            model: None,
            persona: PersonaDials::default(),
            dream: DreamConfig::default(),
        }
    }
}

/// `[host]`: always-on Host Mac keep-awake and post-reboot auto-recovery settings.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct HostConfig {
    /// Keep the Mac awake while the daemon runs via `caffeinate -i -s -w <pid>` (no sudo).
    pub prevent_sleep: bool,
    /// Automatically restore interrupted sessions once after a macOS reboot (opt-in for 24/7 Host Macs).
    pub auto_restore_on_boot: bool,
    /// Automatically restore interrupted sessions when a live tmux server suddenly disappears
    /// mid-uptime (mass-loss auto-recovery; opt-in for 24/7 Host Macs, default `false`).
    pub auto_restore_on_tmux_loss: bool,
    /// Maximum number of interrupted sessions to auto-restore on boot (1..=32, default 8).
    pub auto_restore_limit: u32,
}

impl Default for HostConfig {
    fn default() -> Self {
        HostConfig {
            prevent_sleep: false,
            auto_restore_on_boot: false,
            auto_restore_on_tmux_loss: false,
            auto_restore_limit: DEFAULT_AUTO_RESTORE_LIMIT,
        }
    }
}

/// `[restore] bypass_policy`: whether restored sessions may carry permission-bypass flags.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BypassPolicy {
    /// Keep bypass flags on restore (default, backwards-compatible).
    #[default]
    Allow,
    /// Always strip bypass flags on restore and never auto-inject bypass for AGY.
    Strip,
    /// Keep bypass flags only when running inside an externally detected sandbox/container.
    OnlyInSandbox,
}

impl BypassPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            BypassPolicy::Allow => "allow",
            BypassPolicy::Strip => "strip",
            BypassPolicy::OnlyInSandbox => "only_in_sandbox",
        }
    }
}

/// `[restore]`: zero-trust directory boundaries and argument-replay rules applied
/// when restoring interrupted sessions.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct RestoreConfig {
    /// If non-empty, only sessions in these absolute or `~/...` directories (or subtrees) may restore.
    #[serde(deserialize_with = "path_list_or_csv")]
    pub allowed_dirs: Vec<String>,
    /// Directories (and their subtrees) blocked from restore; always overrides `allowed_dirs`.
    #[serde(deserialize_with = "path_list_or_csv")]
    pub denied_dirs: Vec<String>,
    /// Policy for `--dangerously-skip-permissions` and `--permission-mode bypassPermissions`.
    pub bypass_policy: BypassPolicy,
    /// Extra flags allowed to survive restore replay (hard security denylist and `SECRET_HINTS` still win).
    #[serde(deserialize_with = "flag_list_or_csv")]
    pub extra_keep_flags: Vec<String>,
    /// Flags always stripped during restore replay (overrides built-in whitelist and `extra_keep_flags`).
    #[serde(deserialize_with = "flag_list_or_csv")]
    pub drop_flags: Vec<String>,
}

/// `[sessions]`: how sessions are created and kept tidy.
#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct SessionsConfig {
    /// Default agent for `cc-moss new` when `--agent` is omitted.
    pub default_agent: AgentKind,
    /// Default reasoning effort for new sessions (`low` | `medium` | `high` | `xhigh` | `max`).
    /// Unset, empty, or legacy `"auto"` resolves to `"medium"`.
    #[serde(deserialize_with = "opt_non_empty_string")]
    pub default_effort: Option<String>,
    /// Archive sessions that are not running and were last active this
    /// many days ago, at the daemon's daily tidy-up; 0 never does.
    pub archive_after_days: u32,
}

impl SessionsConfig {
    /// Resolved `--effort` CLI value for `cc-moss new`.
    /// Unset, empty, or legacy `"auto"` defaults to `"medium"`.
    pub fn resolved_default_effort(&self) -> Option<&str> {
        match self
            .default_effort
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            None => Some("medium"),
            Some(v) if v.eq_ignore_ascii_case("auto") => Some("medium"),
            Some(v) => match v.to_ascii_lowercase().as_str() {
                "low" => Some("low"),
                "medium" => Some("medium"),
                "high" => Some("high"),
                "xhigh" => Some("xhigh"),
                "max" => Some("max"),
                _ => Some("medium"),
            },
        }
    }
}

impl Default for SessionsConfig {
    fn default() -> Self {
        SessionsConfig {
            default_agent: AgentKind::Claude,
            default_effort: None,
            archive_after_days: crate::archive::DEFAULT_AFTER_DAYS,
        }
    }
}

/// `[slack]`: Slack App Socket Mode bridge and fail-closed authorization policy.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct SlackConfig {
    /// Whether the daemon keeps the Slack Socket Mode bridge running.
    pub enabled: bool,
    /// Bound Slack Owner User ID (`U...` or `W...`). Empty means fail-closed deny all.
    #[serde(deserialize_with = "opt_non_empty_string")]
    pub owner_user_id: Option<String>,
    /// Whether DMs from authorized users are accepted (fail-closed to Owner / allowlist).
    pub allow_dm: bool,
    /// Additional Slack User IDs allowed to interact (empty = Owner only).
    #[serde(deserialize_with = "string_list_or_csv")]
    pub allowed_user_ids: Vec<String>,
    /// Slack Channel / Group IDs (`C...` / `G...`) where mentions are accepted.
    #[serde(deserialize_with = "string_list_or_csv")]
    pub allowed_channel_ids: Vec<String>,
    /// Optional Slack Channel ID for proactive alerts; unset routes to Owner DM.
    #[serde(deserialize_with = "opt_non_empty_string")]
    pub alert_target: Option<String>,
    /// Optional Slack Channel / Group ID (`C...` or `G...`) for routine ops,
    /// alerts, and daily briefs; unset falls back to `alert_target` → Owner DM.
    #[serde(deserialize_with = "opt_non_empty_string")]
    pub home_channel_id: Option<String>,
    /// Optional local quiet hours window (`HH:MM-HH:MM`, e.g. `23:00-08:00`)
    /// during which proactive `HEARTBEAT.md` turns are suppressed.
    #[serde(deserialize_with = "opt_non_empty_string")]
    pub quiet_hours: Option<String>,
    /// Route Steward-mode asks/alerts to Slack only when user is away/locked on Mac.
    pub presence_route: bool,
    /// Minutes of Mac inactivity before presence becomes away (1..=240).
    pub away_after_minutes: u32,
    /// Forward session questions (`AskUserQuestion` / permissions) in Steward mode.
    /// In Host mode all session questions auto-forward to Owner DM regardless.
    pub forward_ask: bool,
    /// Independent kill switch for remote Host-mode commands (requires Owner + Host mode).
    pub allow_host_commands: bool,
    /// Post a brief intro when Moss joins a whitelisted Slack channel (default `false`).
    #[serde(default)]
    pub join_intro: bool,
}

impl Default for SlackConfig {
    fn default() -> Self {
        SlackConfig {
            enabled: false,
            owner_user_id: None,
            allow_dm: true,
            allowed_user_ids: Vec::new(),
            allowed_channel_ids: Vec::new(),
            alert_target: None,
            home_channel_id: None,
            quiet_hours: None,
            presence_route: true,
            away_after_minutes: 10,
            forward_ask: true,
            allow_host_commands: false,
            join_intro: false,
        }
    }
}

/// `[team]`: `moss-team` organization hierarchy and enrollment policy (Host mode).
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct TeamConfig {
    /// When true in Host mode, externally started / legacy sessions are
    /// automatically enrolled under `moss-kube` on their next hook event
    /// instead of waiting in the unmanaged/orphan pool (default `false`).
    pub auto_enroll: bool,
}

/// `[web]`: embedded localhost HTTP/SSE Web Console server bound exclusively to `127.0.0.1`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct WebConfig {
    /// Whether the daemon runs the embedded localhost Web Console server (default `true`).
    pub enabled: bool,
    /// Loopback TCP port (`1024..=65535`, or `0` for ephemeral test binding; default `17420`).
    pub port: u16,
    /// Automatically open the Web Console URL in the browser when the daemon starts (default `false`).
    pub auto_open: bool,
}

impl Default for WebConfig {
    fn default() -> Self {
        WebConfig {
            enabled: true,
            port: DEFAULT_WEB_PORT,
            auto_open: false,
        }
    }
}

/// `[debug]`: structured Flight Recorder and opt-in debug tracing settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DebugConfig {
    /// Master toggle for full debug/decision-trace recording (always-on anomaly capture stays active at low cap even when false).
    pub enabled: bool,
    /// Optional Unix epoch ms when debug mode auto-disables (`0` = never expires).
    pub expires_at_ms: i64,
    /// Optional component allowlist (empty = all components). E.g. `["slack", "courier", "org"]`.
    #[serde(deserialize_with = "debug_module_list_or_csv")]
    pub modules: Vec<String>,
    /// Option A default: `false` (metadata + redacted summary only). When `true`, callers may attach truncated redacted snippets (<=240 chars).
    pub include_snippets: bool,
    /// Maximum retention in days for daily rolling flight-recorder JSONL files (clamped 1..=90, default 7).
    pub max_days: u32,
    /// Maximum total bytes across flight-recorder JSONL files when debug is enabled (clamped 1 MiB..=500 MiB, default 50 MiB).
    pub max_bytes: u64,
}

impl Default for DebugConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            expires_at_ms: 0,
            modules: Vec::new(),
            include_snippets: false,
            max_days: DEFAULT_DEBUG_MAX_DAYS,
            max_bytes: DEFAULT_DEBUG_MAX_BYTES,
        }
    }
}

impl DebugConfig {
    /// Whether full debug recording is active at `now_ms` (respecting optional TTL expiry).
    pub fn is_effectively_enabled(&self, now_ms: i64) -> bool {
        self.enabled && (self.expires_at_ms <= 0 || now_ms < self.expires_at_ms)
    }

    /// Remaining seconds before auto-expiry, or `None` when disabled, expired, or non-expiring (`expires_at_ms <= 0`).
    pub fn remaining_secs(&self, now_ms: i64) -> Option<u64> {
        if !self.enabled || self.expires_at_ms <= 0 || now_ms >= self.expires_at_ms {
            return None;
        }
        let rem_ms = u64::try_from(self.expires_at_ms - now_ms).unwrap_or(0);
        Some(rem_ms.div_ceil(1000))
    }

    /// Whether `component` is permitted by `modules` (empty list allows all components).
    pub fn allows_component(&self, component: &str) -> bool {
        if self.modules.is_empty() {
            return true;
        }
        let target = component.trim();
        self.modules.iter().any(|m| {
            let m = m.trim();
            m == "*" || m.eq_ignore_ascii_case("all") || m.eq_ignore_ascii_case(target)
        })
    }

    /// `max_days` clamped to `1..=90`.
    pub fn clamped_max_days(&self) -> u32 {
        self.max_days.clamp(MIN_DEBUG_MAX_DAYS, MAX_DEBUG_MAX_DAYS)
    }

    /// `max_bytes` clamped to `1 MiB..=500 MiB`.
    pub fn clamped_max_bytes(&self) -> u64 {
        self.max_bytes
            .clamp(MIN_DEBUG_MAX_BYTES, MAX_DEBUG_MAX_BYTES)
    }
}

/// Default logical instance name for `[mesh] instance_id` and `[peers.<name>] default_instance`.
pub const DEFAULT_MESH_INSTANCE_ID: &str = "default";
/// Default SSH connect/command timeout in seconds for `[mesh] ssh_timeout_secs`.
pub const DEFAULT_MESH_SSH_TIMEOUT_SECS: u64 = 3;
/// Minimum clamped SSH timeout in seconds.
pub const MIN_MESH_SSH_TIMEOUT_SECS: u64 = 1;
/// Maximum clamped SSH timeout in seconds.
pub const MAX_MESH_SSH_TIMEOUT_SECS: u64 = 60;
/// Default background mesh outbox sync interval in seconds.
pub const DEFAULT_MESH_AUTO_SYNC_INTERVAL_SECS: u64 = 60;
/// Default remote `cc-moss` CLI path invoked over SSH when `[peers.<name>] cli_path` is unset.
pub const DEFAULT_PEER_CLI_PATH: &str = "/Applications/cc-moss.app/Contents/MacOS/cc-moss-cli";

/// Default WebSocket heartbeat interval for P2P mesh links (seconds).
pub const DEFAULT_MESH_WS_HEARTBEAT_SECS: u64 = 20;
/// Minimum WebSocket heartbeat interval (seconds).
pub const MIN_MESH_WS_HEARTBEAT_SECS: u64 = 5;
/// Maximum WebSocket heartbeat interval (seconds).
pub const MAX_MESH_WS_HEARTBEAT_SECS: u64 = 120;
/// Default wake-probe PING timeout on dual-clock sleep jump (seconds).
pub const DEFAULT_MESH_WAKE_PING_TIMEOUT_SECS: u64 = 5;
/// Default OS Keychain service name storing per-peer 32-byte mesh PSKs.
pub const DEFAULT_MESH_PSK_SERVICE: &str = "cc-moss.mesh";

/// `[mesh] role`: IoT Thread/Matter-inspired P2P node role.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MeshRole {
    /// Sleepy End Device / Multi-Homed Controller (e.g. laptop): opens ZERO inbound TCP ports,
    /// dials outbound WS to each configured zone's Hub, sends `WILL_SLEEP` before suspend.
    #[default]
    Sed,
    /// Always-On Mesh Router / Hub (FTD): binds a strictly validated Tailscale/LAN `listen_addr`
    /// (`:17421`), accepts authenticated inbound WS, and buffers messages for sleeping SEDs.
    Router,
}

impl MeshRole {
    pub fn as_str(self) -> &'static str {
        match self {
            MeshRole::Sed => "sed",
            MeshRole::Router => "router",
        }
    }
}

/// `[mesh]`: native cross-device (P2P WebSocket + SSH) and multi-instance session bus settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MeshConfig {
    /// Stable device slug used for cross-device addressing.
    /// Defaults at runtime to the local short hostname when unset.
    #[serde(deserialize_with = "opt_non_empty_string")]
    pub device_id: Option<String>,
    /// Logical instance identifier on this machine (default `"default"`).
    pub instance_id: String,
    /// Node role in the zero-relay P2P mesh (`sed` = 0 inbound ports; `router` = binds `listen_addr`).
    pub role: MeshRole,
    /// Explicit private/Tailscale bind address for `role = "router"`, e.g. `"100.64.0.2:17421"`.
    /// Never defaults to `0.0.0.0`; wildcard and public IPs are unconditionally rejected.
    #[serde(deserialize_with = "opt_non_empty_string")]
    pub listen_addr: Option<String>,
    /// Hard isolation boundary between distinct `[zones.*]` networks (e.g. personal vs work).
    /// Default `false`: never relay envelopes or leak peer/slot metadata across zones.
    pub allow_cross_zone_relay: bool,
    /// Default SSH connect/command timeout in seconds (default `3`, clamped `1..=60`).
    pub ssh_timeout_secs: u64,
    /// Fail-closed by default (`false`): reject inbound envelopes from peers not
    /// configured in `[peers.<name>]` with `allow_inbound = true`.
    pub allow_unknown_peers: bool,
    /// Background outbox flush / peer sync interval in seconds (default `60`).
    pub auto_sync_interval_secs: u64,
    /// WebSocket keepalive PING cadence in seconds (default `20`, clamped `5..=120`).
    pub ws_heartbeat_secs: u64,
    /// Post-sleep wake PING probe deadline in seconds (default `5`, clamped `2..=30`).
    pub ws_wake_ping_timeout_secs: u64,
    /// Keychain service name storing per-peer 32-byte PSKs (default `"cc-moss.mesh"`).
    pub psk_service: String,
}

impl Default for MeshConfig {
    fn default() -> Self {
        Self {
            device_id: None,
            instance_id: DEFAULT_MESH_INSTANCE_ID.to_string(),
            role: MeshRole::Sed,
            listen_addr: None,
            allow_cross_zone_relay: false,
            ssh_timeout_secs: DEFAULT_MESH_SSH_TIMEOUT_SECS,
            allow_unknown_peers: false,
            auto_sync_interval_secs: DEFAULT_MESH_AUTO_SYNC_INTERVAL_SECS,
            ws_heartbeat_secs: DEFAULT_MESH_WS_HEARTBEAT_SECS,
            ws_wake_ping_timeout_secs: DEFAULT_MESH_WAKE_PING_TIMEOUT_SECS,
            psk_service: DEFAULT_MESH_PSK_SERVICE.to_string(),
        }
    }
}

impl MeshConfig {
    /// `ssh_timeout_secs` clamped to `1..=60`.
    pub fn effective_ssh_timeout_secs(&self) -> u64 {
        self.ssh_timeout_secs
            .clamp(MIN_MESH_SSH_TIMEOUT_SECS, MAX_MESH_SSH_TIMEOUT_SECS)
    }

    /// `ws_heartbeat_secs` clamped to `5..=120`.
    pub fn effective_ws_heartbeat_secs(&self) -> u64 {
        self.ws_heartbeat_secs
            .clamp(MIN_MESH_WS_HEARTBEAT_SECS, MAX_MESH_WS_HEARTBEAT_SECS)
    }

    /// `ws_wake_ping_timeout_secs` clamped to `2..=30`.
    pub fn effective_ws_wake_ping_timeout_secs(&self) -> u64 {
        self.ws_wake_ping_timeout_secs.clamp(2, 30)
    }

    /// Keychain service name (trimmed, falling back to `"cc-moss.mesh"`).
    pub fn effective_psk_service(&self) -> &str {
        let trimmed = self.psk_service.trim();
        if trimmed.is_empty() {
            DEFAULT_MESH_PSK_SERVICE
        } else {
            trimmed
        }
    }

    /// Trimmed `instance_id`, falling back to `"default"` if empty.
    pub fn effective_instance_id(&self) -> &str {
        let trimmed = self.instance_id.trim();
        if trimmed.is_empty() {
            DEFAULT_MESH_INSTANCE_ID
        } else {
            trimmed
        }
    }

    /// Configured `device_id`, falling back to the local short hostname (or `"local"`).
    pub fn effective_device_id(&self) -> String {
        if let Some(id) = self
            .device_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return id.to_string();
        }
        crate::naming::host_prefix()
            .map(|h| h.trim().to_string())
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| "local".to_string())
    }

    /// Configured `device_id`, falling back to `fallback` (deterministic for tests/callers with cached hostnames).
    pub fn effective_device_id_with_fallback(&self, fallback: &str) -> String {
        if let Some(id) = self
            .device_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return id.to_string();
        }
        let fb = fallback.trim();
        if fb.is_empty() {
            "local".to_string()
        } else {
            fb.to_string()
        }
    }

    /// Validate a device, peer, or instance slug (`1..=64` ASCII `[a-zA-Z0-9._-]`,
    /// must start with ASCII alphanumeric, no `..`).
    pub fn validate_slug(raw: &str) -> Result<&str> {
        crate::mesh::validate_slug(raw)
    }
}

/// `[zones.<name>]`: isolated VPC/network zone (e.g. `home`, `office`).
///
/// A multi-homed controller (`role = "sed"`) maintains an independent outbound WS
/// tunnel per configured zone, never leaking peer/slot metadata across zones.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ZoneConfig {
    /// Ordered hub peer slugs within this isolated zone (first healthy hub is active;
    /// remaining hubs serve as automatic intra-zone failover targets).
    pub hubs: Vec<String>,
    /// Whether an SED controller automatically fails over between hubs inside this same zone (default `true`).
    pub allow_intra_zone_failover: bool,
}

impl Default for ZoneConfig {
    fn default() -> Self {
        Self {
            hubs: Vec::new(),
            allow_intra_zone_failover: true,
        }
    }
}

/// `[peers.<name>]`: remote machine reachable over P2P WebSocket and/or OpenSSH.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PeerConfig {
    /// SSH host alias or IP address (e.g. `"studio-b"` or `"100.64.0.2"`).
    pub ssh_host: String,
    /// Optional path to the remote `cc-moss` CLI binary.
    /// Defaults to [`DEFAULT_PEER_CLI_PATH`] when unset.
    #[serde(deserialize_with = "opt_non_empty_string")]
    pub cli_path: Option<String>,
    /// Default target instance on this peer when omitted from an address (default `"default"`).
    pub default_instance: String,
    /// Whether inbound mesh envelopes from this peer are accepted (default `true`).
    pub allow_inbound: bool,
    /// Whether outbound mesh envelopes to this peer are permitted (default `true`).
    pub allow_outbound: bool,
    /// Optional per-peer SSH timeout override in seconds (clamped `1..=60`).
    pub ssh_timeout_secs: Option<u64>,
    /// Optional isolated zone slug (e.g. `"home"`, `"office"`). Enforces strict zone matching during WS auth.
    #[serde(deserialize_with = "opt_non_empty_string")]
    pub zone: Option<String>,
    /// Optional P2P WebSocket URL (e.g. `"ws://100.64.0.2:17421/mesh"`). When set and paired with a PSK,
    /// the daemon prefers live full-duplex WS and falls back to SSH if unavailable.
    #[serde(deserialize_with = "opt_non_empty_string")]
    pub ws_url: Option<String>,
    /// Optional Keychain account name storing this peer's 32-byte PSK (default `"peer:<peer_name>"`).
    #[serde(deserialize_with = "opt_non_empty_string")]
    pub keychain_ref: Option<String>,
}

impl Default for PeerConfig {
    fn default() -> Self {
        Self {
            ssh_host: String::new(),
            cli_path: None,
            default_instance: DEFAULT_MESH_INSTANCE_ID.to_string(),
            allow_inbound: true,
            allow_outbound: true,
            ssh_timeout_secs: None,
            zone: None,
            ws_url: None,
            keychain_ref: None,
        }
    }
}

impl PeerConfig {
    /// Effective Keychain account reference for this peer's PSK (`keychain_ref` or `"peer:<peer_name>"`).
    pub fn effective_keychain_ref(&self, peer_name: &str) -> String {
        self.keychain_ref
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("peer:{peer_name}"))
    }
    /// Effective remote CLI path (configured `cli_path` or [`DEFAULT_PEER_CLI_PATH`]).
    pub fn effective_cli_path(&self) -> &str {
        self.cli_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_PEER_CLI_PATH)
    }

    /// Effective SSH timeout in seconds (per-peer override or `mesh.ssh_timeout_secs`, clamped `1..=60`).
    pub fn effective_ssh_timeout_secs(&self, mesh: &MeshConfig) -> u64 {
        self.ssh_timeout_secs
            .unwrap_or(mesh.ssh_timeout_secs)
            .clamp(MIN_MESH_SSH_TIMEOUT_SECS, MAX_MESH_SSH_TIMEOUT_SECS)
    }

    /// Effective default remote instance name (falls back to `"default"` if empty).
    pub fn effective_default_instance(&self) -> &str {
        let trimmed = self.default_instance.trim();
        if trimmed.is_empty() {
            DEFAULT_MESH_INSTANCE_ID
        } else {
            trimmed
        }
    }

    /// Validate a peer or instance slug (`1..=64` ASCII `[a-zA-Z0-9._-]`,
    /// must start with ASCII alphanumeric, no `..`).
    pub fn validate_slug(raw: &str) -> Result<&str> {
        crate::mesh::validate_slug(raw)
    }
}

/// `[instances.<name>]`: additional isolated cc-moss instance on this machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalInstanceConfig {
    /// Filesystem path to the local instance's `state_dir` (supports leading `~/`).
    pub state_dir: String,
    /// Whether inbound messages from this local instance are accepted (default `true`).
    pub allow_inbound: bool,
    /// Whether outbound messages to this local instance are permitted (default `true`).
    pub allow_outbound: bool,
}

impl Default for LocalInstanceConfig {
    fn default() -> Self {
        Self {
            state_dir: String::new(),
            allow_inbound: true,
            allow_outbound: true,
        }
    }
}

/// Whether to draw Nerd Font icons.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Icons {
    /// Icons when starship is loaded (it needs a Nerd Font too).
    #[default]
    Auto,
    Nerd,
    Text,
}

impl Icons {
    pub fn enabled(self, starship_shell: Option<&str>) -> bool {
        match self {
            Icons::Nerd => true,
            Icons::Text => false,
            Icons::Auto => starship_shell.is_some_and(|s| !s.is_empty()),
        }
    }
}

impl Config {
    pub fn load() -> Result<Self> {
        Self::load_from(&config_path())
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                toml::from_str(&text).with_context(|| format!("invalid config {}", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e).with_context(|| format!("read config {}", path.display())),
        }
    }

    /// The tmux socket: `$CC_MOSS_TMUX_SOCKET` wins over the config file.
    pub fn tmux_socket(&self) -> Option<String> {
        std::env::var("CC_MOSS_TMUX_SOCKET")
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| self.tmux.socket.clone())
    }
}

fn string_entries<'de, D>(d: D) -> Result<BTreeMap<String, String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = BTreeMap::<String, toml::Value>::deserialize(d)?;
    Ok(raw
        .into_iter()
        .filter_map(|(k, v)| match v {
            toml::Value::String(s) => Some((k, s)),
            _ => None,
        })
        .collect())
}

fn opt_non_empty_string<'de, D>(d: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Option::<String>::deserialize(d)?;
    Ok(raw.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
}

fn string_list_or_csv<'de, D>(d: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum ListOrCsv {
        List(Vec<String>),
        Csv(String),
    }
    let raw = Option::<ListOrCsv>::deserialize(d)?;
    let items = match raw {
        None => Vec::new(),
        Some(ListOrCsv::List(list)) => dedup_trimmed(list),
        Some(ListOrCsv::Csv(csv)) => parse_id_list(&csv),
    };
    Ok(items)
}

fn path_list_or_csv<'de, D>(d: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum ListOrCsv {
        List(Vec<String>),
        Csv(String),
    }
    let raw = Option::<ListOrCsv>::deserialize(d)?;
    let items = match raw {
        None => Vec::new(),
        // Preserve raw entries from TOML arrays so malformed paths fail closed at runtime.
        Some(ListOrCsv::List(list)) => dedup_exact(list),
        Some(ListOrCsv::Csv(csv)) => parse_path_list(&csv),
    };
    Ok(items)
}

fn flag_list_or_csv<'de, D>(d: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum ListOrCsv {
        List(Vec<String>),
        Csv(String),
    }
    let raw = Option::<ListOrCsv>::deserialize(d)?;
    let items = match raw {
        None => Vec::new(),
        Some(ListOrCsv::List(list)) => dedup_exact(list),
        Some(ListOrCsv::Csv(csv)) => parse_flag_list(&csv),
    };
    Ok(items)
}

fn debug_module_list_or_csv<'de, D>(d: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum ListOrCsv {
        List(Vec<String>),
        Csv(String),
    }
    let raw = Option::<ListOrCsv>::deserialize(d)?;
    let items = match raw {
        None => Vec::new(),
        Some(ListOrCsv::List(list)) => {
            dedup_trimmed(list.into_iter().map(|s| s.to_ascii_lowercase()))
        }
        Some(ListOrCsv::Csv(csv)) => parse_debug_modules(&csv),
    };
    Ok(items)
}

fn dedup_exact(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

fn dedup_trimmed(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        let clean = item.trim().to_string();
        if !clean.is_empty() && !out.contains(&clean) {
            out.push(clean);
        }
    }
    out
}

/// Split a comma/semicolon/whitespace-separated Slack ID list, trimming and deduplicating.
pub fn parse_id_list(raw: &str) -> Vec<String> {
    dedup_trimmed(
        raw.split(|c: char| c == ',' || c == ';' || c.is_whitespace())
            .map(str::to_string),
    )
}

/// Split a comma-separated directory path list WITHOUT splitting on spaces,
/// preserving paths that contain spaces (e.g. `"/Users/me/My Projects, ~/Work Space"`).
pub fn parse_path_list(raw: &str) -> Vec<String> {
    if raw.trim().is_empty() {
        return Vec::new();
    }
    dedup_trimmed(raw.split(',').map(str::to_string))
}

/// Split a comma/semicolon/whitespace-separated flag list, trimming and deduplicating.
pub fn parse_flag_list(raw: &str) -> Vec<String> {
    parse_id_list(raw)
}

/// Split a comma/semicolon/whitespace-separated debug module list, lowercasing, trimming, and deduplicating.
pub fn parse_debug_modules(raw: &str) -> Vec<String> {
    dedup_trimmed(
        raw.split(|c: char| c == ',' || c == ';' || c.is_whitespace())
            .map(|s| s.to_ascii_lowercase()),
    )
}

/// Valid `[debug] modules` entry: 1..=32 ASCII lowercase alphanumeric, `-`, or `_` chars.
pub fn is_valid_debug_module(raw: &str) -> bool {
    let s = raw.trim();
    (1..=32).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

/// Valid `[restore] allowed_dirs` / `denied_dirs` entry:
/// absolute path (`/...`) or `~` / `~/...`, without control characters or `..` components.
pub fn is_valid_restore_dir(raw: &str) -> bool {
    if raw.chars().any(char::is_control) {
        return false;
    }
    let s = raw.trim();
    if s.is_empty() {
        return false;
    }
    let ok_root = s.starts_with('/') || s == "~" || s.starts_with("~/");
    if !ok_root {
        return false;
    }
    !Path::new(s)
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
}

/// Valid `[restore] extra_keep_flags` / `drop_flags` entry:
/// starts with `-`, at least 2 chars, not `--`, no `=`, whitespace, or control chars.
pub fn is_valid_restore_flag(raw: &str) -> bool {
    if raw.chars().any(char::is_control) {
        return false;
    }
    let s = raw.trim();
    s.len() >= 2
        && s.starts_with('-')
        && s != "--"
        && !s.contains('=')
        && !s.chars().any(char::is_whitespace)
}

/// Valid Slack User ID: starts with `U` or `W`, 8–16 uppercase ASCII alphanumeric chars total.
pub fn is_valid_slack_user_id(raw: &str) -> bool {
    let s = raw.trim();
    (8..=16).contains(&s.len())
        && matches!(s.as_bytes().first(), Some(b'U' | b'W'))
        && s.as_bytes()[1..]
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// Valid Slack Channel / Conversation ID: starts with `C`, `D`, or `G`, 8–16 uppercase ASCII alphanumeric chars total.
pub fn is_valid_slack_channel_id(raw: &str) -> bool {
    let s = raw.trim();
    (8..=16).contains(&s.len())
        && matches!(s.as_bytes().first(), Some(b'C' | b'D' | b'G'))
        && s.as_bytes()[1..]
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// Valid Slack home channel / private group ID (`C...` or `G...`, reusing
/// [`is_valid_slack_channel_id`]; DMs are rejected because unset already falls back to Owner DM).
pub fn is_valid_slack_home_channel_id(raw: &str) -> bool {
    let s = raw.trim();
    is_valid_slack_channel_id(s) && matches!(s.as_bytes().first(), Some(b'C' | b'G'))
}

/// Parse a `HH:MM-HH:MM` 24-hour range into `(start_mins, end_mins)`.
/// Endpoints must satisfy `00..=23`, `00..=59`, and `start != end`.
pub fn parse_quiet_hours_hhmm(raw: &str) -> Option<(u16, u16)> {
    let s = raw.trim();
    let (start_str, end_str) = s.split_once('-')?;
    let start = parse_hhmm_token(start_str)?;
    let end = parse_hhmm_token(end_str)?;
    if start == end {
        return None;
    }
    Some((start, end))
}

fn parse_hhmm_token(raw: &str) -> Option<u16> {
    let b = raw.as_bytes();
    if b.len() != 5 || b[2] != b':' {
        return None;
    }
    if !b[0].is_ascii_digit()
        || !b[1].is_ascii_digit()
        || !b[3].is_ascii_digit()
        || !b[4].is_ascii_digit()
    {
        return None;
    }
    let hour = u16::from(b[0] - b'0') * 10 + u16::from(b[1] - b'0');
    let minute = u16::from(b[3] - b'0') * 10 + u16::from(b[4] - b'0');
    if hour > 23 || minute > 59 {
        return None;
    }
    Some(hour * 60 + minute)
}

/// Valid `slack.quiet_hours` value: `HH:MM-HH:MM` (`00..=23`, `00..=59`, `start != end`).
pub fn is_valid_quiet_hours(raw: &str) -> bool {
    parse_quiet_hours_hhmm(raw).is_some()
}

/// The keys `cc-moss config get|set` may touch. Everything else in the file
/// is the user's to edit by hand.
pub const KEYS: &[&str] = &[
    "ui.language",
    "app.welcome_force_rerun",
    "claude.permission_mode",
    "agy.permission_mode",
    "ask.enabled",
    "moss.enabled",
    "moss.backend",
    "moss.mode",
    "moss.digest",
    "moss.actions",
    "moss.daily_checkup",
    "moss.daily_brief",
    "moss.search_history",
    "moss.effort",
    "moss.model",
    "host.prevent_sleep",
    "host.auto_restore_on_boot",
    "host.auto_restore_on_tmux_loss",
    "host.auto_restore_limit",
    "sessions.default_agent",
    "sessions.default_effort",
    "sessions.archive_after_days",
    "slack.enabled",
    "slack.owner_user_id",
    "slack.allow_dm",
    "slack.allowed_user_ids",
    "slack.allowed_channel_ids",
    "slack.alert_target",
    "slack.home_channel_id",
    "slack.quiet_hours",
    "slack.presence_route",
    "slack.away_after_minutes",
    "slack.forward_ask",
    "slack.allow_host_commands",
    "slack.join_intro",
    "team.auto_enroll",
    "web.enabled",
    "web.port",
    "web.auto_open",
    "debug.enabled",
    "debug.expires_at_ms",
    "debug.modules",
    "debug.include_snippets",
    "debug.max_days",
    "debug.max_bytes",
    "restore.allowed_dirs",
    "restore.denied_dirs",
    "restore.bypass_policy",
    "restore.extra_keep_flags",
    "restore.drop_flags",
    "multiplexer.backend",
    "update.check",
];

/// Keys `config get` reads but `config set` refuses: the user's to change
/// by hand in `config.toml` (the app only reads `update.check`).
pub const READ_ONLY_KEYS: &[&str] = &["update.check"];

/// What `ui.language` may be set to.
pub const LANGUAGES: &[&str] = &["auto", "zh", "en"];

/// What `claude.permission_mode` / `agy.permission_mode` may be set to.
pub const PERMISSION_MODES: &[&str] = &["bypass", "default"];

/// What `sessions.default_agent` / `moss.backend` may be set to.
pub const AGENTS: &[&str] = &["claude", "agy"];

/// What `sessions.default_effort` may be set to.
pub const SESSION_EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// What `moss.mode` may be set to.
pub const MOSS_MODES: &[&str] = &["steward", "host"];

/// What `moss.effort` may be set to.
pub const MOSS_EFFORTS: &[&str] = &[
    "auto", "none", "low", "medium", "high", "xhigh", "max", "inherit",
];

/// What `moss.model` may be set to.
pub const MOSS_MODEL_HINT: &[&str] = &["auto (inherit default)", "<model-id>"];

/// What a true/false setting may be set to.
pub const BOOLS: &[&str] = &["true", "false"];

/// What a number of days may be: a whole number, 0 for never.
pub const DAYS: &[&str] = &["0 (never)", "1", "…", "3650"];

/// What `slack.away_after_minutes` may be.
pub const AWAY_MINUTES: &[&str] = &["1", "…", "240"];

/// What `host.auto_restore_limit` may be.
pub const AUTO_RESTORE_LIMITS: &[&str] = &["1", "…", "32"];

/// Default value for `host.auto_restore_limit`.
pub const DEFAULT_AUTO_RESTORE_LIMIT: u32 = 8;

/// Default localhost port for the embedded Web Console (`[web] port`).
pub const DEFAULT_WEB_PORT: u16 = 17420;

/// What `web.port` may be (`0` for ephemeral test binding, or `1024..=65535`).
pub const WEB_PORTS: &[&str] = &["0 (ephemeral)", "1024", "…", "65535"];

/// Default retention days for `[debug] max_days`.
pub const DEFAULT_DEBUG_MAX_DAYS: u32 = 7;
/// Minimum allowed value for `[debug] max_days`.
pub const MIN_DEBUG_MAX_DAYS: u32 = 1;
/// Maximum allowed value for `[debug] max_days`.
pub const MAX_DEBUG_MAX_DAYS: u32 = 90;

/// Default max bytes for `[debug] max_bytes` (50 MiB).
pub const DEFAULT_DEBUG_MAX_BYTES: u64 = 50 * 1024 * 1024;
/// Minimum allowed value for `[debug] max_bytes` (1 MiB).
pub const MIN_DEBUG_MAX_BYTES: u64 = 1024 * 1024;
/// Maximum allowed value for `[debug] max_bytes` (500 MiB).
pub const MAX_DEBUG_MAX_BYTES: u64 = 500 * 1024 * 1024;

/// What `debug.expires_at_ms` may be.
pub const DEBUG_EXPIRES_MS: &[&str] = &["0 (never)", "<unix-epoch-ms>"];

/// What `debug.modules` may be.
pub const DEBUG_MODULES: &[&str] = &[
    "comma-separated component names (e.g. slack,courier)",
    "empty",
];

/// What `debug.max_days` may be.
pub const DEBUG_MAX_DAYS: &[&str] = &["1", "…", "90"];

/// What `debug.max_bytes` may be.
pub const DEBUG_MAX_BYTES: &[&str] = &["1048576 (1 MiB)", "…", "524288000 (500 MiB)"];

/// What `slack.owner_user_id` may be.
pub const SLACK_USER_ID: &[&str] = &["U.../W... (8-16 uppercase alnum)", "empty"];

/// What `slack.alert_target` may be.
pub const SLACK_CHANNEL_ID: &[&str] = &["C.../D.../G... (8-16 uppercase alnum)", "empty"];

/// What `slack.home_channel_id` may be.
pub const SLACK_HOME_CHANNEL_ID: &[&str] = &["C.../G... (8-16 uppercase alnum)", "empty"];

/// What `slack.quiet_hours` may be.
pub const SLACK_QUIET_HOURS: &[&str] = &["HH:MM-HH:MM (24h, start != end)", "empty"];

/// What `slack.allowed_user_ids` may be.
pub const SLACK_USER_IDS: &[&str] = &["comma-separated U.../W... IDs", "empty"];

/// What `slack.allowed_channel_ids` may be.
pub const SLACK_CHANNEL_IDS: &[&str] = &["comma-separated C.../D.../G... IDs", "empty"];

/// What `restore.bypass_policy` may be.
pub const BYPASS_POLICIES: &[&str] = &["allow", "strip", "only_in_sandbox"];

/// What `restore.allowed_dirs` / `restore.denied_dirs` may be.
pub const RESTORE_DIRS: &[&str] = &["comma-separated absolute or ~/... paths (no ..)", "empty"];

/// What `restore.extra_keep_flags` may be.
pub const RESTORE_EXTRA_KEEP_FLAGS: &[&str] = &[
    "comma-separated -... flags (excluding hard-denied flags)",
    "empty",
];

/// What `restore.drop_flags` may be.
pub const RESTORE_DROP_FLAGS: &[&str] = &["comma-separated -... flags", "empty"];

/// What `multiplexer.backend` may be.
pub const MULTIPLEXER_BACKENDS: &[&str] = &["tmux", "rex"];

/// Keys stored as TOML integers (days).
const DAY_KEYS: &[&str] = &["sessions.archive_after_days"];

/// Keys stored as TOML integers (minutes).
const MINUTE_KEYS: &[&str] = &["slack.away_after_minutes"];

/// Keys stored as TOML integers (host auto-restore session count).
const HOST_LIMIT_KEYS: &[&str] = &["host.auto_restore_limit"];

/// Keys stored as TOML integers (TCP port).
const PORT_KEYS: &[&str] = &["web.port"];

/// Keys stored as TOML integers (debug settings).
const DEBUG_INT_KEYS: &[&str] = &["debug.expires_at_ms", "debug.max_days", "debug.max_bytes"];

/// Keys stored as TOML string arrays (comma-separated on the CLI).
const LIST_KEYS: &[&str] = &["slack.allowed_user_ids", "slack.allowed_channel_ids"];

/// Keys stored as TOML string arrays of lowercase debug component names.
const DEBUG_MODULE_LIST_KEYS: &[&str] = &["debug.modules"];

/// Keys stored as TOML string arrays of filesystem paths (comma-separated ONLY, preserving spaces).
const PATH_LIST_KEYS: &[&str] = &["restore.allowed_dirs", "restore.denied_dirs"];

/// Keys stored as TOML string arrays of CLI flags (comma/whitespace-separated on the CLI).
const FLAG_LIST_KEYS: &[&str] = &["restore.extra_keep_flags", "restore.drop_flags"];

/// The longest a number of days may be (ten years).
const MAX_DAYS: u32 = 3650;

/// Valid range for `slack.away_after_minutes`.
const MIN_AWAY_MINUTES: u32 = 1;
const MAX_AWAY_MINUTES: u32 = 240;

/// Valid range for `host.auto_restore_limit`.
const MIN_AUTO_RESTORE_LIMIT: u32 = 1;
const MAX_AUTO_RESTORE_LIMIT: u32 = 32;

/// Keys stored as TOML booleans rather than strings.
const BOOL_KEYS: &[&str] = &[
    "app.welcome_force_rerun",
    "ask.enabled",
    "moss.enabled",
    "moss.digest",
    "moss.actions",
    "moss.daily_checkup",
    "moss.daily_brief",
    "moss.search_history",
    "moss.effort",
    "moss.model",
    "host.prevent_sleep",
    "host.auto_restore_on_boot",
    "host.auto_restore_on_tmux_loss",
    "slack.enabled",
    "slack.allow_dm",
    "slack.presence_route",
    "slack.forward_ask",
    "slack.allow_host_commands",
    "slack.join_intro",
    "team.auto_enroll",
    "web.enabled",
    "web.auto_open",
    "debug.enabled",
    "debug.include_snippets",
];

/// Why a key or value is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingError {
    /// Not one of [`KEYS`].
    UnknownKey,
    /// Not one of these values.
    BadValue(&'static [&'static str]),
    /// One of [`READ_ONLY_KEYS`]: `get` only.
    ReadOnly,
}

/// The value as it is stored, if `key` may hold it.
pub fn check_setting(key: &str, value: &str) -> Result<String, SettingError> {
    if READ_ONLY_KEYS.contains(&key) {
        return Err(SettingError::ReadOnly);
    }
    if DAY_KEYS.contains(&key) {
        return match value.trim().parse::<u32>() {
            Ok(n) if n <= MAX_DAYS => Ok(n.to_string()),
            _ => Err(SettingError::BadValue(DAYS)),
        };
    }
    if MINUTE_KEYS.contains(&key) {
        return match value.trim().parse::<u32>() {
            Ok(n) if (MIN_AWAY_MINUTES..=MAX_AWAY_MINUTES).contains(&n) => Ok(n.to_string()),
            _ => Err(SettingError::BadValue(AWAY_MINUTES)),
        };
    }
    if HOST_LIMIT_KEYS.contains(&key) {
        return match value.trim().parse::<u32>() {
            Ok(n) if (MIN_AUTO_RESTORE_LIMIT..=MAX_AUTO_RESTORE_LIMIT).contains(&n) => {
                Ok(n.to_string())
            }
            _ => Err(SettingError::BadValue(AUTO_RESTORE_LIMITS)),
        };
    }
    if PORT_KEYS.contains(&key) {
        return match value.trim().parse::<u16>() {
            Ok(n) if n == 0 || n >= 1024 => Ok(n.to_string()),
            _ => Err(SettingError::BadValue(WEB_PORTS)),
        };
    }
    match key {
        "debug.expires_at_ms" => {
            return match value.trim().parse::<i64>() {
                Ok(n) if n >= 0 => Ok(n.to_string()),
                _ => Err(SettingError::BadValue(DEBUG_EXPIRES_MS)),
            };
        }
        "debug.max_days" => {
            return match value.trim().parse::<u32>() {
                Ok(n) if (MIN_DEBUG_MAX_DAYS..=MAX_DEBUG_MAX_DAYS).contains(&n) => {
                    Ok(n.to_string())
                }
                _ => Err(SettingError::BadValue(DEBUG_MAX_DAYS)),
            };
        }
        "debug.max_bytes" => {
            return match value.trim().parse::<u64>() {
                Ok(n) if (MIN_DEBUG_MAX_BYTES..=MAX_DEBUG_MAX_BYTES).contains(&n) => {
                    Ok(n.to_string())
                }
                _ => Err(SettingError::BadValue(DEBUG_MAX_BYTES)),
            };
        }
        "debug.modules" => {
            let mods = parse_debug_modules(value);
            if mods.iter().all(|m| is_valid_debug_module(m)) {
                return Ok(mods.join(","));
            }
            return Err(SettingError::BadValue(DEBUG_MODULES));
        }
        "slack.owner_user_id" => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Ok(String::new());
            }
            if is_valid_slack_user_id(trimmed) {
                return Ok(trimmed.to_string());
            }
            return Err(SettingError::BadValue(SLACK_USER_ID));
        }
        "slack.alert_target" => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Ok(String::new());
            }
            if is_valid_slack_channel_id(trimmed) {
                return Ok(trimmed.to_string());
            }
            return Err(SettingError::BadValue(SLACK_CHANNEL_ID));
        }
        "slack.home_channel_id" => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Ok(String::new());
            }
            if is_valid_slack_home_channel_id(trimmed) {
                return Ok(trimmed.to_string());
            }
            return Err(SettingError::BadValue(SLACK_HOME_CHANNEL_ID));
        }
        "slack.quiet_hours" => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Ok(String::new());
            }
            if is_valid_quiet_hours(trimmed) {
                return Ok(trimmed.to_string());
            }
            return Err(SettingError::BadValue(SLACK_QUIET_HOURS));
        }
        "slack.allowed_user_ids" => {
            let ids = parse_id_list(value);
            if ids.iter().all(|id| is_valid_slack_user_id(id)) {
                return Ok(ids.join(","));
            }
            return Err(SettingError::BadValue(SLACK_USER_IDS));
        }
        "slack.allowed_channel_ids" => {
            let ids = parse_id_list(value);
            if ids.iter().all(|id| is_valid_slack_channel_id(id)) {
                return Ok(ids.join(","));
            }
            return Err(SettingError::BadValue(SLACK_CHANNEL_IDS));
        }
        "restore.allowed_dirs" | "restore.denied_dirs" => {
            if value.chars().any(char::is_control) {
                return Err(SettingError::BadValue(RESTORE_DIRS));
            }
            let dirs = parse_path_list(value);
            if dirs.iter().all(|d| is_valid_restore_dir(d)) {
                return Ok(dirs.join(","));
            }
            return Err(SettingError::BadValue(RESTORE_DIRS));
        }
        "restore.extra_keep_flags" => {
            if value.chars().any(char::is_control) {
                return Err(SettingError::BadValue(RESTORE_EXTRA_KEEP_FLAGS));
            }
            let flags = parse_flag_list(value);
            if flags.iter().all(|f| {
                is_valid_restore_flag(f) && !crate::launch_args::is_hard_denied_extra_flag(f)
            }) {
                return Ok(flags.join(","));
            }
            return Err(SettingError::BadValue(RESTORE_EXTRA_KEEP_FLAGS));
        }
        "restore.drop_flags" => {
            if value.chars().any(char::is_control) {
                return Err(SettingError::BadValue(RESTORE_DROP_FLAGS));
            }
            let flags = parse_flag_list(value);
            if flags.iter().all(|f| is_valid_restore_flag(f)) {
                return Ok(flags.join(","));
            }
            return Err(SettingError::BadValue(RESTORE_DROP_FLAGS));
        }
        "moss.model" => {
            let trimmed = value.trim();
            if trimmed.is_empty()
                || trimmed.eq_ignore_ascii_case("auto")
                || trimmed.eq_ignore_ascii_case("inherit")
            {
                return Ok(String::new());
            }
            if is_valid_model_id(trimmed) {
                return Ok(trimmed.to_string());
            }
            return Err(SettingError::BadValue(MOSS_MODEL_HINT));
        }
        "sessions.default_effort" => {
            let trimmed = value.trim().to_ascii_lowercase();
            if trimmed.is_empty() || trimmed == "auto" {
                return Ok("medium".into());
            }
            if SESSION_EFFORTS.contains(&trimmed.as_str()) {
                return Ok(trimmed);
            }
            return Err(SettingError::BadValue(SESSION_EFFORTS));
        }
        _ => {}
    }
    let allowed = match key {
        "ui.language" => LANGUAGES,
        "claude.permission_mode" | "agy.permission_mode" => PERMISSION_MODES,
        "sessions.default_agent" | "moss.backend" => AGENTS,
        "moss.mode" => MOSS_MODES,
        "moss.effort" => MOSS_EFFORTS,
        "restore.bypass_policy" => BYPASS_POLICIES,
        "multiplexer.backend" => MULTIPLEXER_BACKENDS,
        "app.welcome_force_rerun"
        | "ask.enabled"
        | "moss.enabled"
        | "moss.digest"
        | "moss.actions"
        | "moss.daily_checkup"
        | "moss.daily_brief"
        | "moss.search_history"
        | "host.prevent_sleep"
        | "host.auto_restore_on_boot"
        | "host.auto_restore_on_tmux_loss"
        | "slack.enabled"
        | "slack.allow_dm"
        | "slack.presence_route"
        | "slack.forward_ask"
        | "slack.allow_host_commands"
        | "slack.join_intro"
        | "team.auto_enroll"
        | "web.enabled"
        | "web.auto_open"
        | "debug.enabled"
        | "debug.include_snippets" => BOOLS,
        _ => return Err(SettingError::UnknownKey),
    };
    let value = value.trim().to_ascii_lowercase();
    if allowed.contains(&value.as_str()) {
        Ok(value)
    } else {
        Err(SettingError::BadValue(allowed))
    }
}

/// A key's value in `config`, with its default when unset.
pub fn get_setting(config: &Config, key: &str) -> Result<String, SettingError> {
    match key {
        "ui.language" => Ok(config
            .ui
            .language
            .as_deref()
            .map(|v| v.trim().to_ascii_lowercase())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "auto".into())),
        "app.welcome_force_rerun" => Ok(config.app.welcome_force_rerun.to_string()),
        "claude.permission_mode" => Ok(config.claude.permission_mode.as_str().into()),
        "agy.permission_mode" => Ok(config.agy.permission_mode.as_str().into()),
        "ask.enabled" => Ok(config.ask.enabled.to_string()),
        "moss.enabled" => Ok(config.moss.enabled.to_string()),
        "moss.backend" => Ok(config.moss.backend.as_str().into()),
        "moss.mode" => Ok(config.moss.mode.as_str().into()),
        "moss.digest" => Ok(config.moss.digest.to_string()),
        "moss.actions" => Ok(config.moss.actions.to_string()),
        "moss.daily_checkup" => Ok(config.moss.daily_checkup.to_string()),
        "moss.daily_brief" => Ok(config.moss.daily_brief.to_string()),
        "moss.search_history" => Ok(config.moss.search_history.to_string()),
        "moss.effort" => Ok(config
            .moss
            .effort
            .as_deref()
            .map(|v| v.trim().to_ascii_lowercase())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "auto".into())),
        "moss.model" => Ok(config.moss.model.clone().unwrap_or_default()),
        "host.prevent_sleep" => Ok(config.host.prevent_sleep.to_string()),
        "host.auto_restore_on_boot" => Ok(config.host.auto_restore_on_boot.to_string()),
        "host.auto_restore_on_tmux_loss" => Ok(config.host.auto_restore_on_tmux_loss.to_string()),
        "host.auto_restore_limit" => Ok(config.host.auto_restore_limit.to_string()),
        "sessions.default_agent" => Ok(config.sessions.default_agent.as_str().into()),
        "sessions.default_effort" => Ok(config
            .sessions
            .resolved_default_effort()
            .unwrap_or("medium")
            .into()),
        "sessions.archive_after_days" => Ok(config.sessions.archive_after_days.to_string()),
        "slack.enabled" => Ok(config.slack.enabled.to_string()),
        "slack.owner_user_id" => Ok(config.slack.owner_user_id.clone().unwrap_or_default()),
        "slack.allow_dm" => Ok(config.slack.allow_dm.to_string()),
        "slack.allowed_user_ids" => Ok(config.slack.allowed_user_ids.join(",")),
        "slack.allowed_channel_ids" => Ok(config.slack.allowed_channel_ids.join(",")),
        "slack.alert_target" => Ok(config.slack.alert_target.clone().unwrap_or_default()),
        "slack.home_channel_id" => Ok(config.slack.home_channel_id.clone().unwrap_or_default()),
        "slack.quiet_hours" => Ok(config.slack.quiet_hours.clone().unwrap_or_default()),
        "slack.presence_route" => Ok(config.slack.presence_route.to_string()),
        "slack.away_after_minutes" => Ok(config.slack.away_after_minutes.to_string()),
        "slack.forward_ask" => Ok(config.slack.forward_ask.to_string()),
        "slack.allow_host_commands" => Ok(config.slack.allow_host_commands.to_string()),
        "slack.join_intro" => Ok(config.slack.join_intro.to_string()),
        "team.auto_enroll" => Ok(config.team.auto_enroll.to_string()),
        "web.enabled" => Ok(config.web.enabled.to_string()),
        "web.port" => Ok(config.web.port.to_string()),
        "web.auto_open" => Ok(config.web.auto_open.to_string()),
        "debug.enabled" => Ok(config.debug.enabled.to_string()),
        "debug.expires_at_ms" => Ok(config.debug.expires_at_ms.to_string()),
        "debug.modules" => Ok(config.debug.modules.join(",")),
        "debug.include_snippets" => Ok(config.debug.include_snippets.to_string()),
        "debug.max_days" => Ok(config.debug.clamped_max_days().to_string()),
        "debug.max_bytes" => Ok(config.debug.clamped_max_bytes().to_string()),
        "restore.allowed_dirs" => Ok(config.restore.allowed_dirs.join(",")),
        "restore.denied_dirs" => Ok(config.restore.denied_dirs.join(",")),
        "restore.bypass_policy" => Ok(config.restore.bypass_policy.as_str().into()),
        "restore.extra_keep_flags" => Ok(config.restore.extra_keep_flags.join(",")),
        "restore.drop_flags" => Ok(config.restore.drop_flags.join(",")),
        "multiplexer.backend" => Ok(config.multiplexer.backend.as_str().into()),
        "update.check" => Ok(config.update.check.to_string()),
        _ => Err(SettingError::UnknownKey),
    }
}

/// `text` with `key` (`table.name`) set to `value` (a string, boolean, integer,
/// or array of strings). Comments,
/// order and every other table and key stay as they are; a missing table is
/// added at the end. Check the key and value with [`check_setting`] first.
pub fn set_in_text(text: &str, key: &str, value: &str) -> Result<String> {
    let (table_name, name) = key
        .split_once('.')
        .with_context(|| format!("`{key}` is not `table.key`"))?;
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml is not valid TOML")?;
    let table = doc
        .entry(table_name)
        .or_insert_with(toml_edit::table)
        .as_table_like_mut()
        .with_context(|| format!("`{table_name}` in config.toml is not a table"))?;
    let mut new = if LIST_KEYS.contains(&key) {
        let mut arr = toml_edit::Array::new();
        for item in parse_id_list(value) {
            arr.push(item);
        }
        toml_edit::Value::Array(arr)
    } else if PATH_LIST_KEYS.contains(&key) {
        let mut arr = toml_edit::Array::new();
        for item in parse_path_list(value) {
            arr.push(item);
        }
        toml_edit::Value::Array(arr)
    } else if FLAG_LIST_KEYS.contains(&key) {
        let mut arr = toml_edit::Array::new();
        for item in parse_flag_list(value) {
            arr.push(item);
        }
        toml_edit::Value::Array(arr)
    } else if DEBUG_MODULE_LIST_KEYS.contains(&key) {
        let mut arr = toml_edit::Array::new();
        for item in parse_debug_modules(value) {
            arr.push(item);
        }
        toml_edit::Value::Array(arr)
    } else {
        match (BOOL_KEYS.contains(&key), value) {
            (true, "true") => toml_edit::Value::from(true),
            (true, "false") => toml_edit::Value::from(false),
            _ => match value.parse::<i64>() {
                Ok(n)
                    if DAY_KEYS.contains(&key)
                        || MINUTE_KEYS.contains(&key)
                        || HOST_LIMIT_KEYS.contains(&key)
                        || PORT_KEYS.contains(&key)
                        || DEBUG_INT_KEYS.contains(&key) =>
                {
                    toml_edit::Value::from(n)
                }
                _ => toml_edit::Value::from(value),
            },
        }
    };
    if let Some(old) = table.get(name).and_then(toml_edit::Item::as_value) {
        *new.decor_mut() = old.decor().clone();
    }
    table.insert(name, toml_edit::Item::Value(new));
    Ok(doc.to_string())
}

/// Update `[moss.persona]` in TOML text without disturbing unrelated tables or comments.
pub fn set_persona_dials_in_text(text: &str, dials: PersonaDials) -> Result<String> {
    let d = dials.clamped();
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml is not valid TOML")?;
    let moss_table = doc
        .entry("moss")
        .or_insert_with(toml_edit::table)
        .as_table_like_mut()
        .context("`moss` in config.toml is not a table")?;
    let persona_table = moss_table
        .entry("persona")
        .or_insert_with(toml_edit::table)
        .as_table_like_mut()
        .context("`moss.persona` in config.toml is not a table")?;
    for (k, v) in [
        ("honesty", i64::from(d.honesty)),
        ("humor", i64::from(d.humor)),
        ("warmth", i64::from(d.warmth)),
        ("brevity", i64::from(d.brevity)),
    ] {
        let mut val = toml_edit::Value::from(v);
        if let Some(old) = persona_table.get(k).and_then(toml_edit::Item::as_value) {
            *val.decor_mut() = old.decor().clone();
        }
        persona_table.insert(k, toml_edit::Item::Value(val));
    }
    Ok(doc.to_string())
}

/// Atomically persist `[moss.persona]` dials to `path` (creating `config.toml` if absent).
pub fn save_persona_dials_to_path(path: &Path, dials: PersonaDials) -> Result<PersonaDials> {
    let clamped = dials.clamped();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let updated = set_persona_dials_in_text(&existing, clamped)?;
    crate::fs_atomic::write_atomic_private(path, updated.as_bytes())?;
    Ok(clamped)
}

/// Update `[moss.dream]` (and `[moss.dream.modules]`) in TOML text without disturbing
/// unrelated tables or comments.
pub fn set_dream_config_in_text(text: &str, dream: DreamConfig) -> Result<String> {
    let d = dream.clamped();
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml is not valid TOML")?;
    let moss_table = doc
        .entry("moss")
        .or_insert_with(toml_edit::table)
        .as_table_like_mut()
        .context("`moss` in config.toml is not a table")?;
    let dream_table = moss_table
        .entry("dream")
        .or_insert_with(toml_edit::table)
        .as_table_like_mut()
        .context("`moss.dream` in config.toml is not a table")?;

    let insert_preserving =
        |tbl: &mut dyn toml_edit::TableLike, k: &str, mut val: toml_edit::Value| {
            if let Some(old) = tbl.get(k).and_then(toml_edit::Item::as_value) {
                *val.decor_mut() = old.decor().clone();
            }
            tbl.insert(k, toml_edit::Item::Value(val));
        };

    insert_preserving(dream_table, "enabled", toml_edit::Value::from(d.enabled));
    insert_preserving(
        dream_table,
        "window_start_hour",
        toml_edit::Value::from(i64::from(d.window_start_hour)),
    );
    insert_preserving(
        dream_table,
        "window_end_hour",
        toml_edit::Value::from(i64::from(d.window_end_hour)),
    );
    insert_preserving(
        dream_table,
        "min_idle_mins",
        toml_edit::Value::from(i64::from(d.min_idle_mins)),
    );
    insert_preserving(
        dream_table,
        "min_interval_hours",
        toml_edit::Value::from(i64::from(d.min_interval_hours)),
    );
    insert_preserving(
        dream_table,
        "deliver_digest",
        toml_edit::Value::from(d.deliver_digest),
    );

    let modules_table = dream_table
        .entry("modules")
        .or_insert_with(toml_edit::table)
        .as_table_like_mut()
        .context("`moss.dream.modules` in config.toml is not a table")?;
    insert_preserving(
        modules_table,
        "memory_space",
        toml_edit::Value::from(d.modules.memory_space),
    );
    insert_preserving(
        modules_table,
        "slack_voice",
        toml_edit::Value::from(d.modules.slack_voice),
    );
    insert_preserving(
        modules_table,
        "colleagues",
        toml_edit::Value::from(d.modules.colleagues),
    );
    insert_preserving(
        modules_table,
        "fleet_ops",
        toml_edit::Value::from(d.modules.fleet_ops),
    );

    Ok(doc.to_string())
}

/// Atomically persist `[moss.dream]` to `path` (creating `config.toml` if absent).
pub fn save_dream_config_to_path(path: &Path, dream: DreamConfig) -> Result<DreamConfig> {
    let clamped = dream.clamped();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let updated = set_dream_config_in_text(&existing, clamped)?;
    crate::fs_atomic::write_atomic_private(path, updated.as_bytes())?;
    Ok(clamped)
}

/// `$CC_MOSS_CONFIG`, else `$XDG_CONFIG_HOME/cc-moss/config.toml`, else `~/.config/cc-moss/config.toml`.
pub fn config_path() -> PathBuf {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    if let Some(p) = env("CC_MOSS_CONFIG") {
        return PathBuf::from(p);
    }
    let base = env("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env("HOME").unwrap_or_else(|| ".".into())).join(".config")
        });
    base.join("cc-moss/config.toml")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_config_defaults_and_parsing() {
        let def = Config::default();
        assert_eq!(
            def.host,
            HostConfig {
                prevent_sleep: false,
                auto_restore_on_boot: false,
                auto_restore_on_tmux_loss: false,
                auto_restore_limit: 8,
            }
        );
        assert_eq!(get_setting(&def, "host.prevent_sleep"), Ok("false".into()));
        assert_eq!(
            get_setting(&def, "host.auto_restore_on_boot"),
            Ok("false".into())
        );
        assert_eq!(
            get_setting(&def, "host.auto_restore_on_tmux_loss"),
            Ok("false".into())
        );
        assert_eq!(get_setting(&def, "host.auto_restore_limit"), Ok("8".into()));

        let partial: Config = toml::from_str("[host]\nprevent_sleep = true\n").unwrap();
        assert!(partial.host.prevent_sleep);
        assert!(!partial.host.auto_restore_on_boot);
        assert!(!partial.host.auto_restore_on_tmux_loss);
        assert_eq!(partial.host.auto_restore_limit, 8);
    }

    #[test]
    fn host_config_validation_and_roundtrip() {
        assert_eq!(
            check_setting("host.prevent_sleep", " TRUE "),
            Ok("true".into())
        );
        assert_eq!(
            check_setting("host.auto_restore_on_boot", "false"),
            Ok("false".into())
        );
        assert_eq!(
            check_setting("host.auto_restore_on_tmux_loss", " TRUE "),
            Ok("true".into())
        );
        assert_eq!(
            check_setting("host.auto_restore_on_tmux_loss", "yes"),
            Err(SettingError::BadValue(BOOLS))
        );
        assert_eq!(
            check_setting("host.prevent_sleep", "yes"),
            Err(SettingError::BadValue(BOOLS))
        );

        for good in ["1", "8", "32", " 16 "] {
            assert_eq!(
                check_setting("host.auto_restore_limit", good),
                Ok(good.trim().to_string())
            );
        }
        for bad in ["0", "33", "-1", "abc", ""] {
            assert_eq!(
                check_setting("host.auto_restore_limit", bad),
                Err(SettingError::BadValue(AUTO_RESTORE_LIMITS))
            );
        }

        let mut text = String::new();
        for (k, v) in [
            ("host.prevent_sleep", "true"),
            ("host.auto_restore_on_boot", "true"),
            ("host.auto_restore_on_tmux_loss", "true"),
            ("host.auto_restore_limit", "12"),
        ] {
            let checked = check_setting(k, v).unwrap();
            text = set_in_text(&text, k, &checked).unwrap();
        }
        assert!(text.contains("prevent_sleep = true"), "{text}");
        assert!(text.contains("auto_restore_on_boot = true"), "{text}");
        assert!(text.contains("auto_restore_on_tmux_loss = true"), "{text}");
        assert!(text.contains("auto_restore_limit = 12"), "{text}");

        let parsed: Config = toml::from_str(&text).unwrap();
        assert!(parsed.host.prevent_sleep);
        assert!(parsed.host.auto_restore_on_boot);
        assert!(parsed.host.auto_restore_on_tmux_loss);
        assert_eq!(parsed.host.auto_restore_limit, 12);
        assert_eq!(
            get_setting(&parsed, "host.prevent_sleep"),
            Ok("true".into())
        );
        assert_eq!(
            get_setting(&parsed, "host.auto_restore_on_boot"),
            Ok("true".into())
        );
        assert_eq!(
            get_setting(&parsed, "host.auto_restore_on_tmux_loss"),
            Ok("true".into())
        );
        assert_eq!(
            get_setting(&parsed, "host.auto_restore_limit"),
            Ok("12".into())
        );
    }

    #[test]
    fn slack_proactive_and_join_intro_settings_roundtrip() {
        let def = Config::default();
        assert_eq!(def.slack.home_channel_id, None);
        assert_eq!(def.slack.quiet_hours, None);
        assert!(!def.slack.join_intro);
        assert_eq!(
            get_setting(&def, "slack.home_channel_id"),
            Ok(String::new())
        );
        assert_eq!(get_setting(&def, "slack.quiet_hours"), Ok(String::new()));
        assert_eq!(get_setting(&def, "slack.join_intro"), Ok("false".into()));

        // `slack.home_channel_id`: accepts C.../G..., empty clears, rejects D.../U.../short/lowercase.
        assert_eq!(
            check_setting("slack.home_channel_id", " C0123456789 "),
            Ok("C0123456789".into())
        );
        assert_eq!(
            check_setting("slack.home_channel_id", "G0987654321"),
            Ok("G0987654321".into())
        );
        assert_eq!(
            check_setting("slack.home_channel_id", ""),
            Ok(String::new())
        );
        for bad in ["D0123456789", "U0123456789", "C123", "c0123456789", "#ops"] {
            assert_eq!(
                check_setting("slack.home_channel_id", bad),
                Err(SettingError::BadValue(SLACK_HOME_CHANNEL_ID)),
                "expected bad home_channel_id for `{bad}`"
            );
        }

        // `slack.quiet_hours`: accepts normal & overnight ranges, empty clears, rejects malformed / equal endpoints.
        assert_eq!(
            check_setting("slack.quiet_hours", " 23:00-08:00 "),
            Ok("23:00-08:00".into())
        );
        assert_eq!(
            check_setting("slack.quiet_hours", "01:30-06:45"),
            Ok("01:30-06:45".into())
        );
        assert_eq!(check_setting("slack.quiet_hours", ""), Ok(String::new()));
        for bad in [
            "08:00-08:00",
            "24:00-08:00",
            "23:60-08:00",
            "9:00-18:00",
            "23:00",
            "23:00-08:00-10:00",
            "night",
        ] {
            assert_eq!(
                check_setting("slack.quiet_hours", bad),
                Err(SettingError::BadValue(SLACK_QUIET_HOURS)),
                "expected bad quiet_hours for `{bad}`"
            );
        }

        // `slack.join_intro`: boolean validation.
        assert_eq!(
            check_setting("slack.join_intro", " TRUE "),
            Ok("true".into())
        );
        assert_eq!(
            check_setting("slack.join_intro", "yes"),
            Err(SettingError::BadValue(BOOLS))
        );

        // Full round-trip via check_setting -> set_in_text -> TOML parse -> get_setting.
        let mut text = String::new();
        for (k, v) in [
            ("slack.home_channel_id", "C0123456789"),
            ("slack.quiet_hours", "23:00-08:00"),
            ("slack.join_intro", "true"),
        ] {
            let checked = check_setting(k, v).unwrap();
            text = set_in_text(&text, k, &checked).unwrap();
        }
        assert!(text.contains("home_channel_id = \"C0123456789\""), "{text}");
        assert!(text.contains("quiet_hours = \"23:00-08:00\""), "{text}");
        assert!(text.contains("join_intro = true"), "{text}");

        let parsed: Config = toml::from_str(&text).unwrap();
        assert_eq!(parsed.slack.home_channel_id.as_deref(), Some("C0123456789"));
        assert_eq!(parsed.slack.quiet_hours.as_deref(), Some("23:00-08:00"));
        assert!(parsed.slack.join_intro);
        assert_eq!(
            get_setting(&parsed, "slack.home_channel_id"),
            Ok("C0123456789".into())
        );
        assert_eq!(
            get_setting(&parsed, "slack.quiet_hours"),
            Ok("23:00-08:00".into())
        );
        assert_eq!(get_setting(&parsed, "slack.join_intro"), Ok("true".into()));

        // Clearing home_channel_id & quiet_hours deserializes back to None.
        let cleared = set_in_text(&text, "slack.home_channel_id", "").unwrap();
        let cleared = set_in_text(&cleared, "slack.quiet_hours", "").unwrap();
        let parsed_cleared: Config = toml::from_str(&cleared).unwrap();
        assert_eq!(parsed_cleared.slack.home_channel_id, None);
        assert_eq!(parsed_cleared.slack.quiet_hours, None);
        assert_eq!(
            get_setting(&parsed_cleared, "slack.home_channel_id"),
            Ok(String::new())
        );
        assert_eq!(
            get_setting(&parsed_cleared, "slack.quiet_hours"),
            Ok(String::new())
        );
    }

    #[test]
    fn web_config_defaults_validation_and_roundtrip() {
        let def = Config::default();
        assert_eq!(
            def.web,
            WebConfig {
                enabled: true,
                port: DEFAULT_WEB_PORT,
                auto_open: false,
            }
        );
        assert_eq!(get_setting(&def, "web.enabled"), Ok("true".into()));
        assert_eq!(get_setting(&def, "web.port"), Ok("17420".into()));
        assert_eq!(get_setting(&def, "web.auto_open"), Ok("false".into()));

        assert_eq!(check_setting("web.enabled", " FALSE "), Ok("false".into()));
        assert_eq!(check_setting("web.auto_open", "true"), Ok("true".into()));
        assert_eq!(
            check_setting("web.enabled", "yes"),
            Err(SettingError::BadValue(BOOLS))
        );

        for good in ["0", "1024", "17420", "65535", " 18080 "] {
            assert_eq!(
                check_setting("web.port", good),
                Ok(good.trim().to_string()),
                "expected valid web.port `{good}`"
            );
        }
        for bad in ["1", "80", "443", "1023", "65536", "-1", "abc", ""] {
            assert_eq!(
                check_setting("web.port", bad),
                Err(SettingError::BadValue(WEB_PORTS)),
                "expected invalid web.port `{bad}`"
            );
        }

        let mut text = String::new();
        for (k, v) in [
            ("web.enabled", "false"),
            ("web.port", "18420"),
            ("web.auto_open", "true"),
        ] {
            let checked = check_setting(k, v).unwrap();
            text = set_in_text(&text, k, &checked).unwrap();
        }
        assert!(text.contains("enabled = false"), "{text}");
        assert!(text.contains("port = 18420"), "{text}");
        assert!(text.contains("auto_open = true"), "{text}");

        let parsed: Config = toml::from_str(&text).unwrap();
        assert!(!parsed.web.enabled);
        assert_eq!(parsed.web.port, 18420);
        assert!(parsed.web.auto_open);
        assert_eq!(get_setting(&parsed, "web.enabled"), Ok("false".into()));
        assert_eq!(get_setting(&parsed, "web.port"), Ok("18420".into()));
        assert_eq!(get_setting(&parsed, "web.auto_open"), Ok("true".into()));
    }

    #[test]
    fn moss_kube_and_web_console_gating_requires_enabled_and_host_mode() {
        let mut cfg = Config::default();
        // Default: moss.enabled = true, moss.mode = steward, web.enabled = true -> moss-kube off, web on
        assert!(!cfg.is_moss_kube_enabled());
        assert!(cfg.is_web_console_enabled());

        // Moss disabled in steward mode -> moss-kube off, web still on when web.enabled = true
        cfg.moss.enabled = false;
        assert!(!cfg.is_moss_kube_enabled());
        assert!(cfg.is_web_console_enabled());

        // Moss disabled in host mode -> moss-kube off, web still on when web.enabled = true
        cfg.moss.mode = MossMode::Host;
        assert!(!cfg.is_moss_kube_enabled());
        assert!(cfg.is_web_console_enabled());

        // Moss enabled in host mode, web disabled -> moss-kube on, web off
        cfg.moss.enabled = true;
        cfg.web.enabled = false;
        assert!(cfg.is_moss_kube_enabled());
        assert!(!cfg.is_web_console_enabled());

        // Moss enabled in steward mode, web disabled -> BOTH off
        cfg.moss.mode = MossMode::Steward;
        assert!(!cfg.is_moss_kube_enabled());
        assert!(!cfg.is_web_console_enabled());

        // Moss enabled in host mode, web enabled -> BOTH on
        cfg.moss.mode = MossMode::Host;
        cfg.web.enabled = true;
        assert!(cfg.is_moss_kube_enabled());
        assert!(cfg.is_web_console_enabled());
    }

    #[test]
    fn moss_effort_and_model_defaults_validation_and_resolution() {
        let def = Config::default();
        assert_eq!(get_setting(&def, "moss.effort"), Ok("auto".into()));
        assert_eq!(get_setting(&def, "moss.model"), Ok("".into()));
        assert_eq!(def.moss.resolved_agy_effort(), Some("medium"));
        assert_eq!(def.moss.resolved_agy_worker_effort(), Some("low"));
        assert_eq!(def.moss.resolved_model(), None);

        assert_eq!(check_setting("moss.effort", "LOW"), Ok("low".into()));
        assert_eq!(
            check_setting("moss.effort", "inherit"),
            Ok("inherit".into())
        );
        assert!(check_setting("moss.effort", "turbo").is_err());

        assert_eq!(
            check_setting("moss.model", "gemini-4-neon-medium"),
            Ok("gemini-4-neon-medium".into())
        );
        assert_eq!(check_setting("moss.model", "auto"), Ok("".into()));
        assert!(check_setting("moss.model", "--evil").is_err());
        assert!(check_setting("moss.model", "bad model").is_err());

        let mut text = set_in_text("", "moss.effort", "low").unwrap();
        text = set_in_text(&text, "moss.model", "gemini-4-neon-medium").unwrap();
        let parsed: Config = toml::from_str(&text).unwrap();
        assert_eq!(parsed.moss.resolved_agy_effort(), Some("low"));
        assert_eq!(parsed.moss.resolved_agy_worker_effort(), Some("low"));
        assert_eq!(parsed.moss.resolved_model(), Some("gemini-4-neon-medium"));

        let inherit_toml = "[moss]\neffort = \"inherit\"\nmodel = \"inherit\"\n";
        let inherit_cfg: Config = toml::from_str(inherit_toml).unwrap();
        assert_eq!(inherit_cfg.moss.resolved_agy_effort(), None);
        assert_eq!(inherit_cfg.moss.resolved_agy_worker_effort(), None);
        assert_eq!(inherit_cfg.moss.resolved_model(), None);
    }

    #[test]
    fn sessions_default_effort_validation_and_roundtrip() {
        let def = Config::default();
        assert_eq!(
            get_setting(&def, "sessions.default_effort"),
            Ok("medium".into())
        );
        assert_eq!(def.sessions.resolved_default_effort(), Some("medium"));

        // Legacy "auto" and empty values resolve and normalize gracefully to "medium".
        let legacy_auto: Config =
            toml::from_str("[sessions]\ndefault_effort = \"auto\"\n").unwrap();
        assert_eq!(
            legacy_auto.sessions.resolved_default_effort(),
            Some("medium")
        );
        assert_eq!(
            get_setting(&legacy_auto, "sessions.default_effort"),
            Ok("medium".into())
        );
        let legacy_empty: Config = toml::from_str("[sessions]\ndefault_effort = \"\"\n").unwrap();
        assert_eq!(
            legacy_empty.sessions.resolved_default_effort(),
            Some("medium")
        );
        assert_eq!(
            check_setting("sessions.default_effort", "auto"),
            Ok("medium".into())
        );
        assert_eq!(
            check_setting("sessions.default_effort", ""),
            Ok("medium".into())
        );

        assert_eq!(
            check_setting("sessions.default_effort", "HIGH"),
            Ok("high".into())
        );
        assert_eq!(
            check_setting("sessions.default_effort", "turbo"),
            Err(SettingError::BadValue(SESSION_EFFORTS))
        );

        let text = set_in_text("", "sessions.default_effort", "xhigh").unwrap();
        let parsed: Config = toml::from_str(&text).unwrap();
        assert_eq!(parsed.sessions.resolved_default_effort(), Some("xhigh"));
        assert_eq!(
            get_setting(&parsed, "sessions.default_effort"),
            Ok("xhigh".into())
        );
    }

    #[test]
    fn debug_config_defaults_ttl_and_roundtrip() {
        let def = Config::default();
        assert_eq!(
            def.debug,
            DebugConfig {
                enabled: false,
                expires_at_ms: 0,
                modules: Vec::new(),
                include_snippets: false,
                max_days: DEFAULT_DEBUG_MAX_DAYS,
                max_bytes: DEFAULT_DEBUG_MAX_BYTES,
            }
        );
        assert!(!def.debug.is_effectively_enabled(1_000_000));
        assert_eq!(def.debug.remaining_secs(1_000_000), None);
        assert!(def.debug.allows_component("slack"));
        assert_eq!(get_setting(&def, "debug.enabled"), Ok("false".into()));
        assert_eq!(get_setting(&def, "debug.expires_at_ms"), Ok("0".into()));
        assert_eq!(get_setting(&def, "debug.modules"), Ok(String::new()));
        assert_eq!(
            get_setting(&def, "debug.include_snippets"),
            Ok("false".into())
        );
        assert_eq!(get_setting(&def, "debug.max_days"), Ok("7".into()));
        assert_eq!(
            get_setting(&def, "debug.max_bytes"),
            Ok((50 * 1024 * 1024).to_string())
        );

        // TTL expiry behavior.
        let timed = DebugConfig {
            enabled: true,
            expires_at_ms: 10_000,
            modules: vec!["slack".into(), "courier".into()],
            include_snippets: true,
            max_days: 200,
            max_bytes: 128,
        };
        assert!(timed.is_effectively_enabled(9_500));
        assert_eq!(timed.remaining_secs(9_500), Some(1));
        assert!(!timed.is_effectively_enabled(10_000));
        assert_eq!(timed.remaining_secs(10_000), None);
        assert!(!timed.is_effectively_enabled(12_000));
        assert!(timed.allows_component("SLACK"));
        assert!(timed.allows_component("courier"));
        assert!(!timed.allows_component("org"));
        assert_eq!(timed.clamped_max_days(), MAX_DEBUG_MAX_DAYS);
        assert_eq!(timed.clamped_max_bytes(), MIN_DEBUG_MAX_BYTES);

        // Validation checks.
        assert_eq!(check_setting("debug.enabled", " TRUE "), Ok("true".into()));
        assert_eq!(
            check_setting("debug.expires_at_ms", "-1"),
            Err(SettingError::BadValue(DEBUG_EXPIRES_MS))
        );
        assert_eq!(
            check_setting("debug.max_days", "0"),
            Err(SettingError::BadValue(DEBUG_MAX_DAYS))
        );
        assert_eq!(
            check_setting("debug.max_days", "91"),
            Err(SettingError::BadValue(DEBUG_MAX_DAYS))
        );
        assert_eq!(
            check_setting("debug.max_bytes", "1024"),
            Err(SettingError::BadValue(DEBUG_MAX_BYTES))
        );
        assert_eq!(
            check_setting("debug.modules", "Slack, courier, slack"),
            Ok("slack,courier".into())
        );
        assert_eq!(
            check_setting("debug.modules", "bad/mod"),
            Err(SettingError::BadValue(DEBUG_MODULES))
        );

        // Roundtrip through check_setting -> set_in_text -> TOML parse -> get_setting.
        let mut text = String::new();
        for (k, v) in [
            ("debug.enabled", "true"),
            ("debug.expires_at_ms", "1799999999000"),
            ("debug.modules", "slack, courier"),
            ("debug.include_snippets", "true"),
            ("debug.max_days", "14"),
            ("debug.max_bytes", "10485760"),
        ] {
            let checked = check_setting(k, v).unwrap();
            text = set_in_text(&text, k, &checked).unwrap();
        }
        let parsed: Config = toml::from_str(&text).unwrap();
        assert!(parsed.debug.enabled);
        assert_eq!(parsed.debug.expires_at_ms, 1_799_999_999_000);
        assert_eq!(
            parsed.debug.modules,
            vec!["slack".to_string(), "courier".to_string()]
        );
        assert!(parsed.debug.include_snippets);
        assert_eq!(parsed.debug.max_days, 14);
        assert_eq!(parsed.debug.max_bytes, 10_485_760);
        assert_eq!(
            get_setting(&parsed, "debug.modules"),
            Ok("slack,courier".into())
        );
    }

    #[test]
    fn runtime_auto_upgrade_defaults_to_autonomous_and_preserves_legacy_modes() {
        assert_eq!(
            RuntimeAutoUpgradeMode::default(),
            RuntimeAutoUpgradeMode::Autonomous
        );
        assert_eq!(RuntimeAutoUpgradeMode::Autonomous.as_str(), "autonomous");
        let def: Config = toml::from_str("").unwrap();
        assert_eq!(def.runtime.auto_upgrade, RuntimeAutoUpgradeMode::Autonomous);

        for (raw, expected) in [
            ("autonomous", RuntimeAutoUpgradeMode::Autonomous),
            ("notify", RuntimeAutoUpgradeMode::Notify),
            ("window", RuntimeAutoUpgradeMode::Window),
            ("off", RuntimeAutoUpgradeMode::Off),
        ] {
            let parsed: Config =
                toml::from_str(&format!("[runtime]\nauto_upgrade = \"{raw}\"\n")).unwrap();
            assert_eq!(parsed.runtime.auto_upgrade, expected);
            assert_eq!(parsed.runtime.auto_upgrade.as_str(), raw);
        }
    }

    #[test]
    fn runtime_disable_agy_autoupdater_defaults_true_and_allows_override() {
        let def: Config = toml::from_str("").unwrap();
        assert!(def.runtime.disable_agy_autoupdater);
        assert!(!def.runtime.disable_claude_autoupdater);

        let custom: Config = toml::from_str(
            "[runtime]\ndisable_agy_autoupdater = false\ndisable_claude_autoupdater = true\n",
        )
        .unwrap();
        assert!(!custom.runtime.disable_agy_autoupdater);
        assert!(custom.runtime.disable_claude_autoupdater);
    }

    #[test]
    fn app_welcome_force_rerun_defaults_false_and_roundtrips() {
        let def = Config::default();
        assert!(!def.app.welcome_force_rerun);
        assert_eq!(
            get_setting(&def, "app.welcome_force_rerun"),
            Ok("false".into())
        );

        assert_eq!(
            check_setting("app.welcome_force_rerun", " TRUE "),
            Ok("true".into())
        );
        assert_eq!(
            check_setting("app.welcome_force_rerun", "false"),
            Ok("false".into())
        );
        assert_eq!(
            check_setting("app.welcome_force_rerun", "yes"),
            Err(SettingError::BadValue(BOOLS))
        );

        let text = set_in_text("", "app.welcome_force_rerun", "true").unwrap();
        assert!(text.contains("[app]\nwelcome_force_rerun = true"), "{text}");
        let parsed: Config = toml::from_str(&text).unwrap();
        assert!(parsed.app.welcome_force_rerun);
        assert_eq!(
            get_setting(&parsed, "app.welcome_force_rerun"),
            Ok("true".into())
        );
    }

    #[test]
    fn persona_dials_defaults_presets_toml_roundtrip_and_rendering() {
        // 1. Default INFJ-A calibration: 80 / 35 / 75 / 70.
        let def = Config::default();
        assert_eq!(
            def.moss.persona,
            PersonaDials {
                honesty: 80,
                humor: 35,
                warmth: 75,
                brevity: 70,
            }
        );
        assert_eq!(def.moss.persona, PersonaDials::INFJ_A);
        assert_eq!(def.moss.persona.matched_preset(), Some("infj_a"));

        // 2. Preset resolution (IDs + MBTI archetypes, case/separator insensitive).
        assert_eq!(
            PersonaDials::from_preset("infj_a"),
            Some(PersonaDials::INFJ_A)
        );
        assert_eq!(
            PersonaDials::from_preset("INFJ-A"),
            Some(PersonaDials::INFJ_A)
        );
        assert_eq!(PersonaDials::from_preset("tars"), Some(PersonaDials::TARS));
        assert_eq!(
            PersonaDials::from_preset("INTJ-A"),
            Some(PersonaDials::TARS)
        );
        assert_eq!(
            PersonaDials::from_preset("oncall"),
            Some(PersonaDials::ONCALL)
        );
        assert_eq!(
            PersonaDials::from_preset("ISTJ-A"),
            Some(PersonaDials::ONCALL)
        );
        assert_eq!(
            PersonaDials::from_preset("enfp_a"),
            Some(PersonaDials::ENFP_A)
        );
        assert_eq!(
            PersonaDials::from_preset("ENFP-A"),
            Some(PersonaDials::ENFP_A)
        );
        assert_eq!(PersonaDials::from_preset("unknown"), None);

        // Clamping > 100.
        let over = PersonaDials {
            honesty: 120,
            humor: 255,
            warmth: 101,
            brevity: 50,
        };
        assert_eq!(
            over.clamped(),
            PersonaDials {
                honesty: 100,
                humor: 100,
                warmth: 100,
                brevity: 50,
            }
        );
        assert_eq!(over.matched_preset(), None);

        // 3. TOML roundtrip preserves unrelated tables & comments.
        let seed = "# user comment\n[moss]\nmode = \"host\"\n\n[slack]\nenabled = true\n";
        let custom = PersonaDials {
            honesty: 85,
            humor: 50,
            warmth: 80,
            brevity: 65,
        };
        let updated = set_persona_dials_in_text(seed, custom).unwrap();
        assert!(updated.contains("# user comment"), "{updated}");
        assert!(updated.contains("mode = \"host\""), "{updated}");
        assert!(updated.contains("[slack]\nenabled = true"), "{updated}");
        let parsed: Config = toml::from_str(&updated).unwrap();
        assert_eq!(parsed.moss.mode, MossMode::Host);
        assert!(parsed.slack.enabled);
        assert_eq!(parsed.moss.persona, custom);

        // 4. Atomic disk persistence via save_persona_dials_to_path.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, seed).unwrap();
        let saved = save_persona_dials_to_path(&path, PersonaDials::TARS).unwrap();
        assert_eq!(saved, PersonaDials::TARS);
        let reloaded = Config::load_from(&path).unwrap();
        assert_eq!(reloaded.moss.persona, PersonaDials::TARS);
        assert_eq!(reloaded.moss.mode, MossMode::Host);
        assert!(reloaded.slack.enabled);

        // 5. render_markdown includes profile, all 4 dials, plain-language redline, incident safety valve, and mode-aware sovereignty.
        let md = PersonaDials::INFJ_A.render_markdown();
        assert_eq!(
            md,
            PersonaDials::INFJ_A.render_markdown_for_mode(MossMode::Host)
        );
        assert!(md.contains("INFJ-A"));
        assert!(md.contains("Honesty (80%)"));
        assert!(md.contains("Humor (35%)"));
        assert!(md.contains("Warmth (75%)"));
        assert!(md.contains("Brevity (70%)"));
        assert!(md.contains("大白话"));
        assert!(md.contains("禁止复述"));
        assert!(md.contains("短问短答"));
        assert!(md.contains("it is closed now"));
        assert!(md.contains("Tight Companion Copy"));
        assert!(md.contains("Executive Pyramid"));
        assert!(md.contains("≤450 chars"));
        assert!(md.contains("archify"));
        assert!(md.contains("visual card"));
        assert!(md.contains("single-topic"));
        assert!(md.contains("Slack Emoji Reactions"));
        assert!(md.contains("[[react:<emoji>]]"));
        assert!(md.contains("saluting_face"));
        assert!(md.contains("ZERO text bubble"));
        assert!(md.contains("Strictly forbidden after reacting"));
        assert!(md.contains("Emoji + text ONLY when text brings real new value"));
        assert!(!md.contains("alongside a brief reply"));
        assert!(md.contains("Dream Privacy"));
        assert!(md.contains("0%"));
        assert!(md.contains("Never mention this filename to users"));
        assert!(md.contains("## Role & First-Person Sovereignty"));
        assert!(md.contains("`chief`"));
        assert!(md.contains("我的 Mac"));
        assert!(md.contains("chief ↔ chief"));

        // 5b. compact_voice_cue renders concise one-line calibration metadata.
        assert_eq!(
            PersonaDials::INFJ_A.compact_voice_cue(),
            "INFJ-A (80/35/75/70) · plain & brief, match length, never echo/leak errors, use [[react:<emoji>]] naturally ([[silent]]+react for acks & quick dispatches, zero filler)"
        );
        assert_eq!(
            PersonaDials::ONCALL.compact_voice_cue(),
            "ISTJ-A (95/5/35/90) · ultra-terse, match length, never echo/leak errors, use [[silent]]+[[react:ok_hand]] for acks & quick dispatches"
        );
        assert!(PersonaDials::ONCALL
            .render_markdown()
            .contains("Keep reactions restrained"));
        assert!(PersonaDials {
            honesty: 82,
            humor: 40,
            warmth: 75,
            brevity: 70,
        }
        .compact_voice_cue()
        .starts_with("Custom (82/40/75/70) · plain & brief"));

        // 6. Steward mode renders guest posture without claiming machine ownership.
        let steward_md = PersonaDials::INFJ_A.render_markdown_for_mode(MossMode::Steward);
        assert!(steward_md.contains("## Role & First-Person Sovereignty"));
        assert!(steward_md.contains("`steward`"));
        assert!(steward_md.contains("你这台电脑"));
        assert!(steward_md.contains("your Mac"));
        assert!(!steward_md.contains("`chief`"));
    }

    #[test]
    fn mesh_peers_and_instances_defaults_helpers_and_toml_roundtrip() {
        // 1. Backwards-compatible defaults on empty config.
        let def: Config = toml::from_str("").unwrap();
        assert_eq!(def.mesh, MeshConfig::default());
        assert_eq!(def.mesh.device_id, None);
        assert_eq!(def.mesh.instance_id, "default");
        assert_eq!(def.mesh.ssh_timeout_secs, 3);
        assert_eq!(def.mesh.effective_ssh_timeout_secs(), 3);
        assert!(!def.mesh.allow_unknown_peers);
        assert_eq!(def.mesh.auto_sync_interval_secs, 60);
        assert!(def.peers.is_empty());
        assert!(def.instances.is_empty());
        assert_eq!(
            def.mesh.effective_device_id_with_fallback("workstation-a"),
            "workstation-a"
        );

        // 2. Full TOML parsing of [mesh], [peers.*], and [instances.*].
        let toml_src = r#"
[mesh]
device_id = "workstation-a"
instance_id = "primary"
ssh_timeout_secs = 120
allow_unknown_peers = false
auto_sync_interval_secs = 45

[peers.studio-b]
ssh_host = "studio-b-ssh"

[peers.lab-node]
ssh_host = "100.64.0.2"
cli_path = "/usr/local/bin/cc-moss"
default_instance = "sandbox"
allow_inbound = false
allow_outbound = true
ssh_timeout_secs = 0

[instances.sandbox]
state_dir = "~/.local/state/cc-moss-sandbox"

[instances.readonly-local]
state_dir = "~/.local/state/cc-moss-ro"
allow_inbound = false
allow_outbound = false
"#;

        let parsed: Config = toml::from_str(toml_src).unwrap();
        assert_eq!(parsed.mesh.device_id.as_deref(), Some("workstation-a"));
        assert_eq!(parsed.mesh.instance_id, "primary");
        assert_eq!(parsed.mesh.effective_instance_id(), "primary");
        // Clamped from 120 down to 60.
        assert_eq!(parsed.mesh.effective_ssh_timeout_secs(), 60);
        assert!(!parsed.mesh.allow_unknown_peers);
        assert_eq!(parsed.mesh.auto_sync_interval_secs, 45);
        assert_eq!(
            parsed.mesh.effective_device_id_with_fallback("fallback"),
            "workstation-a"
        );

        // Peer with defaults applied for omitted fields.
        let studio_b = parsed.peers.get("studio-b").expect("studio-b peer");
        assert_eq!(studio_b.ssh_host, "studio-b-ssh");
        assert_eq!(studio_b.cli_path, None);
        assert_eq!(studio_b.effective_cli_path(), DEFAULT_PEER_CLI_PATH);
        assert_eq!(studio_b.default_instance, "default");
        assert_eq!(studio_b.effective_default_instance(), "default");
        assert!(studio_b.allow_inbound);
        assert!(studio_b.allow_outbound);
        assert_eq!(studio_b.ssh_timeout_secs, None);
        assert_eq!(studio_b.effective_ssh_timeout_secs(&parsed.mesh), 60);

        // Peer with explicit overrides and timeout clamping (0 -> 1).
        let lab = parsed.peers.get("lab-node").expect("lab-node peer");
        assert_eq!(lab.ssh_host, "100.64.0.2");
        assert_eq!(lab.effective_cli_path(), "/usr/local/bin/cc-moss");
        assert_eq!(lab.effective_default_instance(), "sandbox");
        assert!(!lab.allow_inbound);
        assert!(lab.allow_outbound);
        assert_eq!(lab.effective_ssh_timeout_secs(&parsed.mesh), 1);

        // Local instances with defaults and explicit overrides.
        let sandbox = parsed.instances.get("sandbox").expect("sandbox instance");
        assert_eq!(sandbox.state_dir, "~/.local/state/cc-moss-sandbox");
        assert!(sandbox.allow_inbound);
        assert!(sandbox.allow_outbound);

        let ro = parsed
            .instances
            .get("readonly-local")
            .expect("readonly-local instance");
        assert_eq!(ro.state_dir, "~/.local/state/cc-moss-ro");
        assert!(!ro.allow_inbound);
        assert!(!ro.allow_outbound);

        // Round-trip serialization of mesh/peer/instance structs through TOML.
        let mesh_toml = toml::to_string(&parsed.mesh).unwrap();
        let mesh_rt: MeshConfig = toml::from_str(&mesh_toml).unwrap();
        assert_eq!(mesh_rt, parsed.mesh);

        let peer_toml = toml::to_string(lab).unwrap();
        let peer_rt: PeerConfig = toml::from_str(&peer_toml).unwrap();
        assert_eq!(peer_rt, *lab);

        let inst_toml = toml::to_string(sandbox).unwrap();
        let inst_rt: LocalInstanceConfig = toml::from_str(&inst_toml).unwrap();
        assert_eq!(inst_rt, *sandbox);

        // Slug validation helpers on MeshConfig & PeerConfig.
        assert_eq!(
            MeshConfig::validate_slug("workstation-a").unwrap(),
            "workstation-a"
        );
        assert_eq!(
            PeerConfig::validate_slug("studio_b.1").unwrap(),
            "studio_b.1"
        );
        assert!(MeshConfig::validate_slug("-oProxyCommand=id").is_err());
        assert!(PeerConfig::validate_slug("a..b").is_err());
        assert!(PeerConfig::validate_slug("").is_err());
    }
}
