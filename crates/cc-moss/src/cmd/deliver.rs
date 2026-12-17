//! `cc-moss moss deliver <file> --channel <id> ...` smart Slack artifact delivery CLI (T2.2).
//!
//! Security invariants:
//! - Validates `--channel` (`C...`/`G...`/`D...`) and optional `--thread` (`thread_ts`).
//! - Enforces the unforgeable Plane B channel worker ceiling (`cmd::brain::effective_ceiling`):
//!   a channel worker for `<cid>` may ONLY deliver to `<cid>` (NEVER to Owner DM or another
//!   channel), MUST source `<file>` (and optional `--preview`) strictly inside its isolated
//!   `<state>/moss/workers/<cid>/` directory, and stages exclusively into `<worker_home>/outbox/`.
//! - Enforces the Steward-mode OwnerMain boundary: when invoked as OwnerMain (`CC_MOSS_ROLE=moss`
//!   or `cwd` inside `<state>/moss/`) under Steward mode (or unreadable config, fail-closed),
//!   sources MUST stay strictly inside `<state>/moss/` with no ancestor symlinks and no access to
//!   internal Moss files (`.claude`, `.agents`, `outbox`, `inbox`, `brain.db*`, `chat.jsonl*`,
//!   `.snapshots`, `workers`).
//! - Refuses symlink source/preview files (`O_NOFOLLOW` + `symlink_metadata`), ancestor symlinks,
//!   empty files, files exceeding `OUTBOX_MAX_UPLOAD_BYTES` (25 MiB), raw/obfuscated `.svg`/`.svgz`
//!   staging, and non-raster `--preview` inputs.
//! - Uses [`DeliveryPlanner::plan_file`] with [`SystemSvgRasterizer`] so `.svg` inputs are
//!   rasterized to `.png` inside verified non-symlink `<target_home>/outbox/.staging/` before
//!   staging, or fail cleanly with zero staged outbox items if no rasterizer is available.

use std::fs::{DirBuilder, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use moss_core::brain::CallerScope;
use moss_core::config::{Config, MossMode};
use moss_core::moss;
use moss_core::slack::delivery::{
    DeliveryCapabilities, DeliveryOptions, DeliveryPlan, DeliveryPlanner, SystemSvgRasterizer,
};
use moss_core::slack::files::{
    self, OutboxDeliveryMode, OutboxResult, OutboxStageRequest, OutboxStatus,
};
use moss_core::slack::routing;
use moss_core::slack::visual_brief::{self, RenderOptions};
use serde_json::json;

/// Default maximum time `--wait` polls `outbox/results.jsonl` for settlement (30s).
const DEFAULT_WAIT_TIMEOUT: Duration = Duration::from_secs(30);
/// Debug-only environment override for `--wait` timeout in milliseconds.
const TEST_WAIT_MS_ENV: &str = "CC_MOSS_DELIVER_WAIT_MS";
/// Poll interval while waiting for the daemon Slack bridge to settle an outbox item.
const WAIT_POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Arguments for `cc-moss moss deliver`.
pub struct DeliverArgs {
    pub file: PathBuf,
    pub channel: String,
    pub thread: Option<String>,
    pub teaser: Option<String>,
    pub title: Option<String>,
    pub preview: Option<PathBuf>,
    pub canvas: bool,
    pub as_file: bool,
    pub wait: bool,
    pub json: bool,
}

/// Execute `cc-moss moss deliver`.
pub fn run(args: DeliverArgs) -> Result<()> {
    if moss_core::moss::orchestrator::is_subtask_env() {
        bail!("read-only subtasks cannot deliver files to Slack");
    }
    if args.canvas && args.as_file {
        bail!("--canvas and --as-file cannot be used together");
    }
    let channel = args.channel.trim().to_string();
    routing::validate_channel_id(&channel)
        .map_err(|e| anyhow::anyhow!("invalid --channel `{channel}`: {e}"))?;

    let thread_ts = args
        .thread
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(ref ts) = thread_ts {
        routing::validate_thread_ts(ts)
            .map_err(|e| anyhow::anyhow!("invalid --thread `{ts}`: {e}"))?;
    }

    let (target_home, source_boundary) = resolve_delivery_plane(&channel)?;

    let source_path = validate_source_file(&args.file, source_boundary.as_deref(), "deliverable")?;
    let preview_path = match args.preview.as_deref() {
        Some(p) => {
            let validated = validate_source_file(p, source_boundary.as_deref(), "preview image")?;
            if !is_allowed_preview_path(&validated) {
                bail!(
                    "preview image `{}` must have a raster extension (.png, .jpg, .jpeg, or .webp); raw .svg is blocked",
                    p.display()
                );
            }
            Some(validated)
        }
        None => None,
    };

    // Refuse obfuscated `.svg`/`.svgz` filenames (e.g. trailing whitespace or post-sanitize
    // truncation to `.svg`) that would evade raw extension classification before rasterization.
    let source_is_svg = is_svg_path(&source_path);
    if source_is_svg && !has_raw_svg_extension(&source_path) {
        bail!(
            "refusing obfuscated .svg/.svgz deliverable filename: {}",
            source_path.display()
        );
    }

    // Verify `<target_home>`, `<target_home>/outbox`, and `<target_home>/outbox/.staging`
    // are real non-symlink directories BEFORE any `create_dir_all` runs during SVG rasterization.
    verify_no_symlink_in_dir_chain(&target_home, &[files::OUTBOX_DIR, ".staging"])?;
    if source_is_svg {
        ensure_real_dir_chain(&target_home, &[files::OUTBOX_DIR, ".staging"])?;
    }

    // Temporary rasterization workspace inside `<target_home>/outbox/.staging/` for `.svg` inputs.
    // `DeliveryPlanner::plan_file` only creates this directory when converting `.svg`/`.svgz`.
    let raster_out_dir = files::outbox_staging_dir(&target_home)
        .join(format!("svg-{}", uuid::Uuid::new_v4().simple()));
    let _raster_cleanup = CleanupDir {
        dir: raster_out_dir.clone(),
        outbox_root: files::outbox_dir(&target_home),
    };

    let caps = DeliveryCapabilities::default();
    let options = DeliveryOptions {
        canvas: args.canvas,
        as_file: args.as_file,
    };
    let plan = DeliveryPlanner::plan_file_with_options(
        &source_path,
        args.teaser.as_deref(),
        args.title.as_deref(),
        preview_path.as_deref(),
        caps,
        options,
        &SystemSvgRasterizer,
        &raster_out_dir,
    )?;

    let (staged, converted_from_svg) = match plan {
        DeliveryPlan::VisualBrief {
            title,
            teaser,
            raw_markdown,
            fallback_filename,
        } => {
            if is_svg_any_form(&fallback_filename) {
                bail!("refusing to stage raw .svg/.svgz file into outbox");
            }
            let sanitized_md = sanitize_deliverable_text(&raw_markdown);
            let sanitized_teaser = sanitize_deliverable_text(&teaser);
            let item = files::stage_outbox_bytes(
                &target_home,
                &fallback_filename,
                sanitized_md.as_bytes(),
                OutboxStageRequest {
                    channel_id: channel.clone(),
                    thread_ts: thread_ts.clone(),
                    title,
                    initial_comment: None,
                    teaser: Some(sanitized_teaser),
                    snippet_type: Some("markdown".into()),
                    mode: OutboxDeliveryMode::VisualBrief,
                    preview_rel_path: None,
                },
            )?;
            (item, false)
        }
        DeliveryPlan::CanvasWithMdFallback {
            title,
            teaser,
            raw_markdown,
            fallback_filename,
            ..
        } => {
            if is_svg_any_form(&fallback_filename) {
                bail!("refusing to stage raw .svg/.svgz file into outbox");
            }
            let snippet_type = source_path
                .extension()
                .and_then(|e| e.to_str())
                .filter(|e| e.eq_ignore_ascii_case("txt"))
                .map(|_| "text".to_string())
                .or_else(|| Some("markdown".to_string()));
            let sanitized_md = sanitize_deliverable_text(&raw_markdown);
            let sanitized_teaser = sanitize_deliverable_text(&teaser);
            let item = files::stage_outbox_bytes(
                &target_home,
                &fallback_filename,
                sanitized_md.as_bytes(),
                OutboxStageRequest {
                    channel_id: channel.clone(),
                    thread_ts: thread_ts.clone(),
                    title,
                    initial_comment: None,
                    teaser: Some(sanitized_teaser),
                    snippet_type,
                    mode: OutboxDeliveryMode::CanvasOrMd,
                    preview_rel_path: None,
                },
            )?;
            (item, false)
        }
        DeliveryPlan::UploadHtmlWithPreview {
            title,
            teaser,
            html_path,
            preview_png_path,
            browser_hint,
        } => {
            if is_svg_path(&html_path) {
                bail!("refusing to stage raw .svg/.svgz file into outbox");
            }
            let raw_html = std::fs::read_to_string(&html_path).with_context(|| {
                format!("failed to read html deliverable {}", html_path.display())
            })?;
            let sanitized_html = sanitize_deliverable_text(&raw_html);
            let sanitized_teaser = sanitize_deliverable_text(&teaser);
            let html_filename = html_path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("report.html");

            let mut staged_preview: Option<(String, PathBuf)> = None;
            if let Some(ref prev) = preview_png_path {
                staged_preview = Some(stage_companion_preview_file(&target_home, prev)?);
            } else if let Some(png_bytes) =
                try_auto_render_html_preview(&target_home, &raster_out_dir, &sanitized_html)
            {
                let stem = html_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("preview");
                let preview_name = format!("{stem}-preview.png");
                if let Ok(pair) =
                    stage_companion_preview_bytes(&target_home, &png_bytes, &preview_name)
                {
                    staged_preview = Some(pair);
                }
            }
            let preview_rel = staged_preview.as_ref().map(|(rel, _)| rel.clone());
            match files::stage_outbox_bytes(
                &target_home,
                html_filename,
                sanitized_html.as_bytes(),
                OutboxStageRequest {
                    channel_id: channel.clone(),
                    thread_ts: thread_ts.clone(),
                    title,
                    initial_comment: Some(browser_hint),
                    teaser: Some(sanitized_teaser),
                    snippet_type: Some("html".into()),
                    mode: OutboxDeliveryMode::HtmlWithPreview,
                    preview_rel_path: preview_rel,
                },
            ) {
                Ok(item) => (item, false),
                Err(e) => {
                    if let Some((_, staged_path)) = staged_preview {
                        let _ = std::fs::remove_file(staged_path);
                    }
                    return Err(e);
                }
            }
        }
        DeliveryPlan::UploadVisual {
            title,
            teaser,
            file_path,
            converted_from_svg,
        } => {
            if is_svg_path(&file_path) {
                bail!("refusing to stage raw .svg/.svgz file into outbox");
            }
            let sanitized_teaser = sanitize_deliverable_text(&teaser);
            let item = files::stage_outbox_file(
                &target_home,
                &file_path,
                None,
                OutboxStageRequest {
                    channel_id: channel.clone(),
                    thread_ts: thread_ts.clone(),
                    title,
                    initial_comment: Some(sanitized_teaser.clone()),
                    teaser: Some(sanitized_teaser),
                    snippet_type: None,
                    mode: OutboxDeliveryMode::FileUpload,
                    preview_rel_path: None,
                },
            )?;
            (item, converted_from_svg)
        }
        DeliveryPlan::UploadMarkdown {
            title,
            teaser,
            filename,
            content,
        } => {
            if is_svg_any_form(&filename) {
                bail!("refusing to stage raw .svg/.svgz file into outbox");
            }
            let snippet_type = source_path
                .extension()
                .and_then(|e| e.to_str())
                .filter(|e| e.eq_ignore_ascii_case("txt"))
                .map(|_| "text".to_string())
                .or_else(|| Some("markdown".to_string()));
            let sanitized_md = sanitize_deliverable_text(&content);
            let sanitized_teaser = sanitize_deliverable_text(&teaser);
            let item = files::stage_outbox_bytes(
                &target_home,
                &filename,
                sanitized_md.as_bytes(),
                OutboxStageRequest {
                    channel_id: channel.clone(),
                    thread_ts: thread_ts.clone(),
                    title,
                    initial_comment: Some(sanitized_teaser.clone()),
                    teaser: Some(sanitized_teaser),
                    snippet_type,
                    mode: OutboxDeliveryMode::FileUpload,
                    preview_rel_path: None,
                },
            )?;
            (item, false)
        }
        DeliveryPlan::ShortChat { .. }
        | DeliveryPlan::RichBlockKit { .. }
        | DeliveryPlan::ChunkedTextFallback { .. } => {
            bail!(
                "unsupported file delivery plan for {}",
                source_path.display()
            );
        }
    };

    // Ensure any temporary SVG rasterization artifact is deleted immediately after staging.
    drop(_raster_cleanup);

    if !args.wait {
        if args.json {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "schema": 1,
                    "id": staged.id,
                    "status": "queued",
                    "mode": staged.mode,
                    "channel_id": staged.channel_id,
                    "thread_ts": staged.thread_ts,
                    "title": staged.title,
                    "filename": staged.filename,
                    "converted_from_svg": converted_from_svg,
                    "has_preview": staged.preview_rel_path.is_some(),
                }))?
            );
        } else {
            println!(
                "{}",
                tr!(
                    format!(
                        "Queued delivery {} ({}) for Slack {}.",
                        staged.id, staged.filename, staged.channel_id
                    ),
                    format!(
                        "已入队交付 {}（{}）到 Slack {}。",
                        staged.id, staged.filename, staged.channel_id
                    )
                )
            );
        }
        return Ok(());
    }

    let timeout = effective_wait_timeout();
    match wait_for_receipt(&target_home, &staged.id, timeout) {
        Some(res) => {
            if args.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "id": staged.id,
                        "status": res.status,
                        "mode": staged.mode,
                        "channel_id": staged.channel_id,
                        "thread_ts": staged.thread_ts,
                        "title": staged.title,
                        "filename": staged.filename,
                        "slack_file_id": res.slack_file_id,
                        "canvas_id": res.canvas_id,
                        "error": res.error,
                        "converted_from_svg": converted_from_svg,
                        "has_preview": staged.preview_rel_path.is_some(),
                    }))?
                );
            } else {
                match res.status {
                    OutboxStatus::Sent => {
                        let ref_id = res
                            .canvas_id
                            .as_deref()
                            .or(res.slack_file_id.as_deref())
                            .unwrap_or("ok");
                        println!(
                            "{}",
                            tr!(
                                format!(
                                    "Delivered {} ({}) to {} ({ref_id}).",
                                    staged.id, staged.filename, staged.channel_id
                                ),
                                format!(
                                    "已交付 {}（{}）到 {}（{ref_id}）。",
                                    staged.id, staged.filename, staged.channel_id
                                )
                            )
                        );
                    }
                    OutboxStatus::MissingScope => {
                        println!(
                            "{}",
                            tr!(
                                format!(
                                    "Delivery {} degraded (missing_scope): {}",
                                    staged.id,
                                    res.error.as_deref().unwrap_or("reinstall Slack app")
                                ),
                                format!(
                                    "交付 {} 降级（missing_scope）：{}",
                                    staged.id,
                                    res.error.as_deref().unwrap_or("请重新安装 Slack App")
                                )
                            )
                        );
                    }
                    OutboxStatus::Failed | OutboxStatus::Rejected => {}
                }
            }
            if matches!(res.status, OutboxStatus::Failed | OutboxStatus::Rejected) {
                let status_label = match res.status {
                    OutboxStatus::Failed => "failed",
                    OutboxStatus::Rejected => "rejected",
                    _ => "error",
                };
                bail!(
                    "delivery {} {status_label}: {}",
                    staged.id,
                    res.error.as_deref().unwrap_or("unknown error")
                );
            }
            Ok(())
        }
        None => {
            if args.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "schema": 1,
                        "id": staged.id,
                        "status": "timeout",
                        "mode": staged.mode,
                        "channel_id": staged.channel_id,
                        "thread_ts": staged.thread_ts,
                        "title": staged.title,
                        "filename": staged.filename,
                        "converted_from_svg": converted_from_svg,
                        "has_preview": staged.preview_rel_path.is_some(),
                    }))?
                );
            }
            bail!(
                "timed out after {}ms waiting for Slack delivery receipt for {}",
                timeout.as_millis(),
                staged.id
            )
        }
    }
}

/// Resolve the caller's execution plane (`OwnerMain` vs `ChannelWorker`) using the
/// unforgeable worker scope ceiling and OwnerMain Steward boundary.
/// Returns `(target_home, optional_source_boundary)`.
fn resolve_delivery_plane(target_channel: &str) -> Result<(PathBuf, Option<PathBuf>)> {
    let state = super::brain::effective_state_dir();
    let daemon_state = super::daemon::state();
    let cwd = std::env::current_dir().context("determine current working directory")?;
    let active_state = if super::brain::detect_worker_scope_from_cwd(&state, &cwd).is_none()
        && daemon_state != state
        && super::brain::detect_worker_scope_from_cwd(&daemon_state, &cwd).is_some()
    {
        daemon_state
    } else {
        state
    };

    let ceiling = super::brain::effective_ceiling()?;
    match ceiling {
        Some(CallerScope::Channel(worker_cid)) => {
            if target_channel != worker_cid {
                bail!(
                    "channel worker for `{worker_cid}` cannot deliver to `{target_channel}` \
                     (cross-channel and Owner DM delivery are forbidden)"
                );
            }
            let worker_home = moss::home::worker_home_dir(&active_state, &worker_cid)?;
            Ok((worker_home.clone(), Some(worker_home)))
        }
        Some(CallerScope::Shared) => {
            bail!(
                "shared worker context cannot deliver to Slack without a bound channel scope \
                 (scope ceiling `shared`)"
            );
        }
        None | Some(CallerScope::OwnerPrivate) => {
            let moss_home = moss::home_dir(&active_state);
            let role_is_moss =
                std::env::var(moss::ROLE_ENV).ok().as_deref().map(str::trim) == Some(moss::ROLE);
            let canon_cwd = canonicalize_best_effort(&cwd);
            let canon_moss_home = canonicalize_best_effort(&moss_home);
            let cwd_inside_moss = is_equal_or_inside(&canon_cwd, &canon_moss_home);
            let source_boundary = if role_is_moss || cwd_inside_moss {
                // Fail-closed to Steward mode if config cannot be loaded.
                let mode = Config::load()
                    .map(|c| c.moss.mode)
                    .unwrap_or(MossMode::Steward);
                if mode == MossMode::Steward {
                    Some(moss_home.clone())
                } else {
                    None
                }
            } else {
                None
            };
            Ok((moss_home, source_boundary))
        }
    }
}

fn canonicalize_best_effort(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }
    let mut tail = Vec::new();
    let mut cur = path;
    while let Some(name) = cur.file_name() {
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent;
        if let Ok(mut canon) = std::fs::canonicalize(cur) {
            for part in tail.into_iter().rev() {
                canon.push(part);
            }
            return canon;
        }
    }
    path.to_path_buf()
}

fn is_equal_or_inside(path: &Path, base: &Path) -> bool {
    if path.starts_with(base) {
        return true;
    }
    let p_comps: Vec<_> = path.components().collect();
    let b_comps: Vec<_> = base.components().collect();
    if p_comps.len() < b_comps.len() {
        return false;
    }
    p_comps.iter().zip(b_comps.iter()).all(|(p, b)| {
        p.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
    })
}

/// Validate a local source or preview file:
/// - Must exist as a regular non-symlink file (`symlink_metadata`).
/// - Must be non-empty and `<= OUTBOX_MAX_UPLOAD_BYTES` (25 MiB).
/// - When `source_boundary` is `Some(home)`:
///   - Canonical path MUST stay strictly inside canonical `home` (preventing `../../USER.md`
///     or arbitrary host file exfiltration).
///   - Every path component between `home` and the target file MUST be a non-symlink.
///   - Internal sensitive Moss components (`.claude`, `.agents`, `outbox`, `inbox`,
///     `brain.db*`, `chat.jsonl*`, `.snapshots`, `workers`) are strictly blocked.
fn validate_source_file(
    path: &Path,
    source_boundary: Option<&Path>,
    label: &str,
) -> Result<PathBuf> {
    let meta = std::fs::symlink_metadata(path)
        .with_context(|| format!("{label} not found: {}", path.display()))?;
    if meta.file_type().is_symlink() {
        bail!("refusing symlink {label}: {}", path.display());
    }
    if !meta.file_type().is_file() {
        bail!("{label} is not a regular file: {}", path.display());
    }
    if meta.len() == 0 {
        bail!("{label} is empty: {}", path.display());
    }
    if meta.len() > files::OUTBOX_MAX_UPLOAD_BYTES as u64 {
        bail!(
            "{label} {} ({} bytes) exceeds {} byte limit",
            path.display(),
            meta.len(),
            files::OUTBOX_MAX_UPLOAD_BYTES
        );
    }

    let canon_file = std::fs::canonicalize(path)
        .with_context(|| format!("canonicalize {label}: {}", path.display()))?;

    if let Some(boundary) = source_boundary {
        let bmeta = std::fs::symlink_metadata(boundary).with_context(|| {
            format!(
                "cannot deliver {label} outside isolated home (boundary missing: {}): {}",
                boundary.display(),
                path.display()
            )
        })?;
        if bmeta.file_type().is_symlink() || !bmeta.file_type().is_dir() {
            bail!(
                "refusing symlink or non-directory delivery boundary: {}",
                boundary.display()
            );
        }
        let canon_boundary = std::fs::canonicalize(boundary)
            .with_context(|| format!("canonicalize delivery boundary: {}", boundary.display()))?;
        if !canon_file.starts_with(&canon_boundary) || canon_file == canon_boundary {
            bail!(
                "cannot deliver {label} outside isolated home ({}): {}",
                boundary.display(),
                path.display()
            );
        }

        // Reject any symlink ancestor between `boundary` and the requested path.
        let abs_input = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .context("determine current working directory")?
                .join(path)
        };
        reject_symlinks_under_boundary(&abs_input, &canon_boundary, label)?;

        let rel = canon_file
            .strip_prefix(&canon_boundary)
            .with_context(|| format!("{label} path escaped boundary: {}", path.display()))?;
        let mut walk = canon_boundary.clone();
        for comp in rel.components() {
            let Component::Normal(part) = comp else {
                bail!("disallowed path component in {label}: {}", path.display());
            };
            walk.push(part);
            let cmeta = std::fs::symlink_metadata(&walk)
                .with_context(|| format!("stat component of {label}: {}", walk.display()))?;
            if cmeta.file_type().is_symlink() {
                bail!(
                    "refusing symlink component in {label} path: {}",
                    walk.display()
                );
            }
        }

        if let Some(Component::Normal(first)) = rel.components().next() {
            let top = first.to_string_lossy().to_ascii_lowercase();
            if is_blocked_internal_component(&top) {
                bail!(
                    "refusing to deliver internal Moss file `{}` ({})",
                    rel.display(),
                    label
                );
            }
        }
    }

    Ok(canon_file)
}

fn reject_symlinks_under_boundary(
    abs_input: &Path,
    canon_boundary: &Path,
    label: &str,
) -> Result<()> {
    let mut cur = PathBuf::new();
    let mut inside = false;
    for comp in abs_input.components() {
        cur.push(comp.as_os_str());
        match comp {
            Component::Normal(_) => {
                if inside {
                    let meta = std::fs::symlink_metadata(&cur)
                        .with_context(|| format!("stat ancestor of {label}: {}", cur.display()))?;
                    if meta.file_type().is_symlink() {
                        bail!(
                            "refusing symlink ancestor in {label} path: {}",
                            cur.display()
                        );
                    }
                } else if let Ok(canon_cur) = std::fs::canonicalize(&cur) {
                    if canon_cur == canon_boundary {
                        inside = true;
                    } else if canon_cur.starts_with(canon_boundary) {
                        let meta = std::fs::symlink_metadata(&cur).with_context(|| {
                            format!("stat ancestor of {label}: {}", cur.display())
                        })?;
                        if meta.file_type().is_symlink() {
                            bail!(
                                "refusing symlink ancestor in {label} path: {}",
                                cur.display()
                            );
                        }
                        inside = true;
                    }
                }
            }
            Component::ParentDir => {
                if inside {
                    inside = std::fs::canonicalize(&cur)
                        .ok()
                        .is_some_and(|c| c.starts_with(canon_boundary));
                }
            }
            Component::RootDir | Component::Prefix(_) | Component::CurDir => {}
        }
    }
    Ok(())
}

fn is_blocked_internal_component(top_lower: &str) -> bool {
    matches!(
        top_lower,
        ".claude" | ".agents" | "outbox" | "inbox" | ".snapshots" | "workers"
    ) || top_lower == "brain.db"
        || top_lower.starts_with("brain.db-")
        || top_lower.starts_with("brain.db.")
        || top_lower == "chat.jsonl"
        || top_lower.starts_with("chat.jsonl.")
}

/// Best-effort automatic 2× Retina PNG preview capture for `.html` deliverables when the
/// caller did not provide `--preview`. Renders from the already-sanitized HTML copy inside
/// the verified private staging directory so redacted secrets/paths never leak into the PNG.
fn try_auto_render_html_preview(
    target_home: &Path,
    staging_work_dir: &Path,
    sanitized_html: &str,
) -> Option<Vec<u8>> {
    // Fast-path skip when Chrome/Chromium is not available on this host.
    if visual_brief::find_chrome_binary().is_err() {
        return None;
    }
    ensure_real_dir_chain(target_home, &[files::OUTBOX_DIR, ".staging"]).ok()?;
    if !staging_work_dir.exists() {
        DirBuilder::new()
            .mode(0o700)
            .create(staging_work_dir)
            .ok()?;
    }
    let tmp_html = staging_work_dir.join("auto-preview.html");
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&tmp_html)
        .ok()?;
    f.write_all(sanitized_html.as_bytes()).ok()?;
    drop(f);

    let pages =
        visual_brief::render_html_to_png_pages(&tmp_html, RenderOptions::html_preview()).ok()?;
    pages.into_iter().next().filter(|b| !b.is_empty())
}

/// Atomically copy a companion preview raster image into `<home>/outbox/files/`
/// without adding a separate `manifest.jsonl` entry. Returns `(rel_path, final_path)`.
fn stage_companion_preview_file(home: &Path, preview_path: &Path) -> Result<(String, PathBuf)> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(preview_path)
        .with_context(|| format!("open preview image {}", preview_path.display()))?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() || meta.len() == 0 {
        bail!(
            "preview image is not a non-empty regular file: {}",
            preview_path.display()
        );
    }
    if meta.len() > files::OUTBOX_MAX_UPLOAD_BYTES as u64 {
        bail!(
            "preview image exceeds {} byte limit",
            files::OUTBOX_MAX_UPLOAD_BYTES
        );
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take((files::OUTBOX_MAX_UPLOAD_BYTES as u64) + 1)
        .read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() > files::OUTBOX_MAX_UPLOAD_BYTES {
        bail!("preview image size out of bounds");
    }

    let raw_name = preview_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow::anyhow!("preview image path has invalid UTF-8 filename"))?;
    stage_companion_preview_bytes(home, &bytes, raw_name)
}

/// Atomically persist companion raster preview bytes into `<home>/outbox/files/`
/// without adding a separate `manifest.jsonl` entry. Returns `(rel_path, final_path)`.
fn stage_companion_preview_bytes(
    home: &Path,
    bytes: &[u8],
    raw_name: &str,
) -> Result<(String, PathBuf)> {
    if bytes.is_empty() || bytes.len() > files::OUTBOX_MAX_UPLOAD_BYTES {
        bail!("preview image size out of bounds");
    }
    let staging_dir = ensure_real_dir_chain(home, &[files::OUTBOX_DIR, ".staging"])?;
    let files_dir = ensure_real_dir_chain(home, &[files::OUTBOX_DIR, "files"])?;

    let id = uuid::Uuid::new_v4().simple().to_string();
    if !is_allowed_preview_filename(raw_name) {
        bail!(
            "preview image `{raw_name}` must have a raster extension (.png, .jpg, .jpeg, or .webp); raw .svg is blocked"
        );
    }
    let safe_name = files::sanitize_filename(raw_name);
    if !is_allowed_preview_filename(&safe_name) {
        bail!(
            "sanitized preview filename `{safe_name}` is not an allowed raster image (.png, .jpg, .jpeg, or .webp)"
        );
    }
    let stored_name = format!("{id}-preview-{safe_name}");
    let tmp_path = staging_dir.join(format!("{id}.preview.tmp"));
    let final_path = files_dir.join(&stored_name);

    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&tmp_path)
        .with_context(|| format!("create preview staging file {}", tmp_path.display()))?;
    if let Err(e) = out.write_all(bytes).and_then(|()| out.sync_all()) {
        drop(out);
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e.into());
    }
    drop(out);
    if let Err(e) = std::fs::rename(&tmp_path, &final_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e.into());
    }

    Ok((format!("files/{stored_name}"), final_path))
}

fn verify_no_symlink_in_dir_chain(base: &Path, rel_components: &[&str]) -> Result<()> {
    match std::fs::symlink_metadata(base) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.file_type().is_dir() => {
            bail!("refusing symlink or non-directory {}", base.display());
        }
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("stat {}", base.display())),
    }

    let mut cur = base.to_path_buf();
    for part in rel_components {
        cur.push(part);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() || !meta.file_type().is_dir() => {
                bail!("refusing symlink or non-directory {}", cur.display());
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e).with_context(|| format!("stat {}", cur.display())),
        }
    }
    Ok(())
}

fn ensure_real_dir_chain(base: &Path, rel_components: &[&str]) -> io::Result<PathBuf> {
    match std::fs::symlink_metadata(base) {
        Ok(meta) if !meta.file_type().is_symlink() && meta.file_type().is_dir() => {}
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("refusing symlink or non-directory {}", base.display()),
            ));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            DirBuilder::new().recursive(true).mode(0o700).create(base)?;
        }
        Err(e) => return Err(e),
    }

    let mut cur = base.to_path_buf();
    for part in rel_components {
        cur.push(part);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) if !meta.file_type().is_symlink() && meta.file_type().is_dir() => {}
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("refusing symlink or non-directory {}", cur.display()),
                ));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                DirBuilder::new().mode(0o700).create(&cur)?;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(cur)
}

fn has_svg_extension_str(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.ends_with(".svg") || lower.ends_with(".svgz")
}

fn is_svg_any_form(name: &str) -> bool {
    if has_svg_extension_str(name) || has_svg_extension_str(&files::sanitize_filename(name)) {
        return true;
    }
    if let Some(base) = Path::new(name).file_name().and_then(|n| n.to_str()) {
        if has_svg_extension_str(base) || has_svg_extension_str(&files::sanitize_filename(base)) {
            return true;
        }
    }
    false
}

fn has_raw_svg_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg") || e.eq_ignore_ascii_case("svgz"))
}

fn is_svg_path(path: &Path) -> bool {
    has_raw_svg_extension(path)
        || path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(is_svg_any_form)
}

fn has_allowed_raster_extension(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
}

fn is_allowed_preview_filename(name: &str) -> bool {
    !is_svg_any_form(name)
        && has_allowed_raster_extension(name)
        && has_allowed_raster_extension(&files::sanitize_filename(name))
}

fn is_allowed_preview_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(is_allowed_preview_filename)
}

fn effective_wait_timeout() -> Duration {
    super::app::test_override(TEST_WAIT_MS_ENV)
        .and_then(|v| v.to_str().and_then(|s| s.trim().parse::<u64>().ok()))
        .map(Duration::from_millis)
        .unwrap_or(DEFAULT_WAIT_TIMEOUT)
}

fn wait_for_receipt(home: &Path, id: &str, timeout: Duration) -> Option<OutboxResult> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(res) = files::read_outbox_results(home)
            .into_iter()
            .find(|r| r.id == id)
        {
            return Some(res);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(WAIT_POLL_INTERVAL);
    }
}

/// Best-effort cleanup of a temporary SVG rasterization staging subdirectory.
struct CleanupDir {
    dir: PathBuf,
    outbox_root: PathBuf,
}

impl Drop for CleanupDir {
    fn drop(&mut self) {
        if std::fs::symlink_metadata(&self.dir)
            .is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_dir())
        {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
        // If we left behind an empty real `.staging/` directory with no manifest, tidy it away.
        let staging = self.outbox_root.join(".staging");
        if std::fs::symlink_metadata(&staging)
            .is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_dir())
            && staging.read_dir().is_ok_and(|mut it| it.next().is_none())
        {
            let _ = std::fs::remove_dir(&staging);
        }
    }
}

/// Sanitize outbound text deliverables (`.md`, `.txt`, `.html`) and teasers before staging:
/// 1. Always redact credentials/secrets via `moss_core::slack::redact_text`.
/// 2. Scrub internal `cc-moss` runtime state paths (`~/.local/state/cc-moss/...`,
///    `/Users/<u|...>/.../.local/state/cc-moss/...`, `.snapshots/...`) so internal plumbing
///    never leaks into shared Slack deliverables, while preserving 100% of business content,
///    Markdown tables, code blocks, HTML/CSS/SVG charts, and product specs untouched.
pub(crate) fn sanitize_deliverable_text(raw: &str) -> String {
    let redacted = moss_core::slack::redact_text(raw);
    let mut out = scrub_internal_state_paths(&redacted);
    out = scrub_snapshot_paths(&out);
    out
}

fn is_path_terminator(b: u8) -> bool {
    matches!(
        b,
        b' ' | b'\t'
            | b'\r'
            | b'\n'
            | b'"'
            | b'\''
            | b'`'
            | b'<'
            | b'>'
            | b')'
            | b']'
            | b','
            | b';'
    )
}

fn scrub_internal_state_paths(input: &str) -> String {
    const MARKER: &str = ".local/state/cc-moss";
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find(MARKER) {
        let bytes = rest.as_bytes();
        // Walk backwards from `pos` to include leading `/Users/<name>/`, `/home/<name>/`, or `~/`.
        let mut start = pos;
        while start > 0 && !is_path_terminator(bytes[start - 1]) {
            start -= 1;
        }
        // Walk forwards past the marker to the end of the path token.
        let mut end = pos + MARKER.len();
        while end < bytes.len() && !is_path_terminator(bytes[end]) {
            end += 1;
        }
        out.push_str(&rest[..start]);
        out.push_str("[internal-path]");
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

fn scrub_snapshot_paths(input: &str) -> String {
    const MARKER: &str = ".snapshots/";
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find(MARKER) {
        let bytes = rest.as_bytes();
        let mut start = pos;
        while start > 0 && !is_path_terminator(bytes[start - 1]) {
            start -= 1;
        }
        let mut end = pos + MARKER.len();
        while end < bytes.len() && !is_path_terminator(bytes[end]) {
            end += 1;
        }
        out.push_str(&rest[..start]);
        out.push_str("[internal-snapshot]");
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_deliverable_redacts_secrets_and_internal_paths_while_keeping_business_html() {
        let fake_slack = ["xoxb", "1234567890", "1234567890", "abcdefghijklmnop"].join("-");
        let html = format!(
            r#"<!doctype html>
<html>
<head><style>.kpi {{ color: #0f172a; }}</style></head>
<body>
  <h1>Q4 Conversion Dashboard</h1>
  <p>Revenue grew 42.5% YoY; PR #2369 cut latency from 180ms to 28ms.</p>
  <p>Accidental secret: {fake_slack}</p>
  <p>Internal path: /Users/alice/.local/state/cc-moss/moss/USER.md</p>
  <p>Backup: .snapshots/USER-2026-12-16.md</p>
  <p>Normal repo path: src/api/checkout.ts</p>
</body>
</html>"#
        );
        let cleaned = sanitize_deliverable_text(&html);
        assert!(!cleaned.contains(&fake_slack), "secret must be redacted");
        assert!(
            !cleaned.contains(".local/state/cc-moss"),
            "internal state path must be scrubbed: {cleaned}"
        );
        assert!(
            !cleaned.contains(".snapshots/USER"),
            "snapshot path must be scrubbed: {cleaned}"
        );
        assert!(cleaned.contains("<h1>Q4 Conversion Dashboard</h1>"));
        assert!(cleaned.contains("Revenue grew 42.5% YoY"));
        assert!(cleaned.contains("src/api/checkout.ts"));
        assert!(cleaned.contains("<style>.kpi { color: #0f172a; }</style>"));
    }
}
