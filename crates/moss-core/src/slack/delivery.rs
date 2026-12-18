//! Smart Slack deliverable router (`DeliveryPlanner`: chat / Block Kit / Canvas /
//! `.md` / `.html`+`.png` preview / `.svg` hard intercept) (T2.2).
//!
//! Routes agent outputs to the Slack surface that renders best for humans:
//! 1. Short replies (`< 800` chars, no pipe tables / multi-sections) → `ShortChat`.
//! 2. Medium structured status (`800..=2500` chars, or `< 800` with table/sections) → `RichBlockKit`.
//! 3. Long documents (`> 2000` chars or `.md`/`.markdown`/`.txt` files) → 3-line teaser +
//!    Slack Canvas (AST-sanitized) with automatic `.md` upload fallback, or chunked text +
//!    reinstall hint when `files:write` is unavailable.
//! 4. Interactive `.html`/`.htm` artifacts → 3-line teaser + optional `.png` preview +
//!    `.html` download attachment + browser-open hint.
//! 5. Visual files (`.png`/`.jpg`/`.jpeg`/`.webp`/`.pdf`) → 1–2 line summary + file upload;
//!    **NEVER uploads raw `.svg`/`.svgz`** (always rasterizes to `.png` via [`SvgRasterizer`]
//!    or fails cleanly).

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::slack::canvas::{
    detect_fence_open, is_delimiter_row, is_fence_close, parse_pipe_row, sanitize_canvas_markdown,
    CanvasSanitized,
};
use crate::slack::format::{split_markdown_chunks, SLACK_MARKDOWN_BLOCK_CHAR_LIMIT};
use crate::slack::policy::sanitize_outbound;

/// Maximum character length for a plain short chat reply (without tables or multi-sections).
pub const SHORT_CHAT_MAX_CHARS: usize = 800;

/// Upper character bound for structured Block Kit status/table replies without multi-section headings.
pub const RICH_BLOCKKIT_MAX_CHARS: usize = 2500;

/// Character threshold above which prose / multi-section reports promote to Canvas / `.md`.
pub const LONG_DOC_THRESHOLD_CHARS: usize = 2000;

/// Maximum lines allowed in an outbound human teaser posted into the thread.
pub const MAX_TEASER_LINES: usize = 3;

/// Maximum characters per line in an outbound human teaser.
pub const MAX_TEASER_LINE_CHARS: usize = 160;

/// Maximum HTML bytes inspected when synthesizing a fallback teaser or title.
const MAX_HTML_SNIFF_BYTES: usize = 512 * 1024;

/// Hint shown when a deliverable requires Slack file/canvas scopes that are not granted.
const MISSING_FILES_SCOPE_HINT_EN: &str = "File uploads aren't enabled yet for this Slack app — reinstall it once in Slack App settings so reports and files can be attached directly.";
const MISSING_FILES_SCOPE_HINT_ZH: &str = "这个 Slack 应用还没开通文件上传权限，在 Slack App 设置页点一次重新安装后就能直接发报告和附件了。";

fn missing_files_scope_hint(zh: bool) -> &'static str {
    if zh {
        MISSING_FILES_SCOPE_HINT_ZH
    } else {
        MISSING_FILES_SCOPE_HINT_EN
    }
}

/// Workspace/token delivery capabilities available to the Slack bridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeliveryCapabilities {
    pub can_canvas: bool,
    pub can_upload_files: bool,
}

impl Default for DeliveryCapabilities {
    fn default() -> Self {
        Self {
            can_canvas: true,
            can_upload_files: true,
        }
    }
}

/// Explicit caller routing flags for [`DeliveryPlanner`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DeliveryOptions {
    /// Opt into native Slack Canvas (`canvases.create`, with `.md` fallback) instead of
    /// the default Plan A Visual Brief PNG for `.md`/`.markdown` inputs.
    pub canvas: bool,
    /// Skip both Visual Brief PNG and Slack Canvas and upload directly as a regular Slack file.
    pub as_file: bool,
}

/// High-level classification of a deliverable shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryKind {
    ShortChat,
    RichBlockKit,
    LongDocument,
    InteractiveHtml,
    VisualFile,
    SvgVector,
}

/// Concrete execution plan returned by [`DeliveryPlanner`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeliveryPlan {
    ShortChat {
        text: String,
    },
    RichBlockKit {
        markdown: String,
    },
    VisualBrief {
        title: String,
        teaser: String,
        raw_markdown: String,
        fallback_filename: String,
    },
    CanvasWithMdFallback {
        title: String,
        teaser: String,
        sanitized_canvas: CanvasSanitized,
        raw_markdown: String,
        fallback_filename: String,
    },
    UploadMarkdown {
        title: String,
        teaser: String,
        filename: String,
        content: String,
    },
    UploadHtmlWithPreview {
        title: String,
        teaser: String,
        html_path: PathBuf,
        preview_png_path: Option<PathBuf>,
        browser_hint: String,
    },
    UploadVisual {
        title: String,
        teaser: String,
        file_path: PathBuf,
        converted_from_svg: bool,
    },
    ChunkedTextFallback {
        teaser: String,
        chunks: Vec<String>,
        missing_scope_hint: Option<String>,
    },
}

impl DeliveryPlan {
    /// Return the high-level [`DeliveryKind`] corresponding to this plan.
    pub fn kind(&self) -> DeliveryKind {
        match self {
            DeliveryPlan::ShortChat { .. } => DeliveryKind::ShortChat,
            DeliveryPlan::RichBlockKit { .. } => DeliveryKind::RichBlockKit,
            DeliveryPlan::VisualBrief { .. }
            | DeliveryPlan::CanvasWithMdFallback { .. }
            | DeliveryPlan::UploadMarkdown { .. }
            | DeliveryPlan::ChunkedTextFallback { .. } => DeliveryKind::LongDocument,
            DeliveryPlan::UploadHtmlWithPreview { .. } => DeliveryKind::InteractiveHtml,
            DeliveryPlan::UploadVisual { .. } => DeliveryKind::VisualFile,
        }
    }
}

/// Pluggable `.svg` → `.png` rasterizer so Slack never receives raw `.svg` files.
pub trait SvgRasterizer {
    fn rasterize_svg_to_png(&self, svg_path: &Path, out_png_path: &Path) -> Result<()>;
}

/// System `.svg` → `.png` rasterizer probing `rsvg-convert` and then ImageMagick `magick`
/// with explicit argv (never invoking a shell).
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemSvgRasterizer;

impl SvgRasterizer for SystemSvgRasterizer {
    fn rasterize_svg_to_png(&self, svg_path: &Path, out_png_path: &Path) -> Result<()> {
        let meta = std::fs::metadata(svg_path)
            .with_context(|| format!("SVG source not found: {}", svg_path.display()))?;
        if !meta.is_file() || meta.len() == 0 {
            bail!("SVG source is missing or empty: {}", svg_path.display());
        }
        if !out_png_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("png"))
        {
            bail!(
                "rasterized SVG target must have a .png extension: {}",
                out_png_path.display()
            );
        }

        // Resolve absolute paths so leading `-` filenames can never be parsed as tool flags.
        let abs_in = std::fs::canonicalize(svg_path)
            .with_context(|| format!("canonicalize SVG path: {}", svg_path.display()))?;
        let out_parent = out_png_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(out_parent)
            .with_context(|| format!("create raster output dir: {}", out_parent.display()))?;
        let abs_parent = std::fs::canonicalize(out_parent)
            .with_context(|| format!("canonicalize raster output dir: {}", out_parent.display()))?;
        let out_name = out_png_path
            .file_name()
            .context("rasterized PNG output path must include a filename")?;
        let abs_out = abs_parent.join(out_name);

        let mut errors: Vec<String> = Vec::new();

        // 1. Prefer `rsvg-convert -o <out> <in>`.
        match Command::new("rsvg-convert")
            .arg("-o")
            .arg(&abs_out)
            .arg(&abs_in)
            .output()
        {
            Ok(out) if out.status.success() && is_non_empty_file(&abs_out) => return Ok(()),
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr);
                errors.push(format!(
                    "rsvg-convert exited {}: {}",
                    out.status,
                    stderr.trim()
                ));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                errors.push("rsvg-convert not found".to_string());
            }
            Err(e) => {
                errors.push(format!("rsvg-convert failed to spawn: {e}"));
            }
        }

        // 2. Fallback to ImageMagick `magick <in> <out>`.
        match Command::new("magick").arg(&abs_in).arg(&abs_out).output() {
            Ok(out) if out.status.success() && is_non_empty_file(&abs_out) => return Ok(()),
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr);
                errors.push(format!("magick exited {}: {}", out.status, stderr.trim()));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                errors.push("magick not found".to_string());
            }
            Err(e) => {
                errors.push(format!("magick failed to spawn: {e}"));
            }
        }

        bail!(
            "cannot convert SVG `{}` to PNG (raw .svg uploads are blocked on Slack). \
             Install `rsvg-convert` (`brew install librsvg`) or `magick` (`brew install imagemagick`), \
             or export a `.png` first. Details: {}",
            svg_path.display(),
            errors.join("; ")
        )
    }
}

/// Build a crisp, plain-language <= 3-line teaser for Slack thread delivery.
///
/// - When `explicit_teaser` is non-empty, normalizes it to at most [`MAX_TEASER_LINES`]
///   non-empty lines (each <= [`MAX_TEASER_LINE_CHARS`]) and runs [`sanitize_outbound`].
/// - Otherwise extracts up to 3 concise takeaway lines from `source`, skipping YAML
///   frontmatter, fenced code blocks, horizontal rules, and blank lines, while stripping
///   leading `#` heading hashes, blockquote markers, and raw table pipes.
pub fn build_three_line_teaser(source: &str, explicit_teaser: Option<&str>) -> String {
    if let Some(raw) = explicit_teaser {
        if !raw.trim().is_empty() {
            let safe = sanitize_outbound(raw).replace("\r\n", "\n");
            let lines: Vec<String> = safe
                .split('\n')
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .take(MAX_TEASER_LINES)
                .map(|line| clip_teaser_line(line, MAX_TEASER_LINE_CHARS))
                .collect();
            if !lines.is_empty() {
                return sanitize_outbound(&lines.join("\n"));
            }
        }
    }

    // Sanitize BEFORE extracting/clipping so secrets are redacted intact before truncation.
    let safe = sanitize_outbound(source).replace("\r\n", "\n");
    let raw_lines: Vec<&str> = safe.split('\n').collect();
    let start_idx = skip_yaml_frontmatter(&raw_lines);

    let mut picked: Vec<String> = Vec::with_capacity(MAX_TEASER_LINES);
    let mut in_fence: Option<(char, usize)> = None;

    for &line in &raw_lines[start_idx..] {
        if let Some((ch, min_len)) = in_fence {
            if is_fence_close(line, ch, min_len) {
                in_fence = None;
            }
            continue;
        }
        if let Some((ch, len, _)) = detect_fence_open(line) {
            in_fence = Some((ch, len));
            continue;
        }

        let trimmed = line.trim();
        if trimmed.is_empty() || is_horizontal_rule(trimmed) || is_any_table_delimiter(trimmed) {
            continue;
        }

        let cleaned = clean_teaser_line(trimmed);
        if cleaned.is_empty() {
            continue;
        }
        picked.push(clip_teaser_line(&cleaned, MAX_TEASER_LINE_CHARS));
        if picked.len() >= MAX_TEASER_LINES {
            break;
        }
    }

    sanitize_outbound(&picked.join("\n"))
}

/// Stateless router deciding the optimal Slack delivery channel for text or files.
pub struct DeliveryPlanner;

impl DeliveryPlanner {
    /// Classify a file path by its filename and lowercase extension.
    ///
    /// Checks [`crate::slack::files::is_svg_filename`] first so raw `.svg`/`.svgz` names
    /// with trailing whitespace/slashes or long-name truncation can never slip through as
    /// [`DeliveryKind::VisualFile`].
    pub fn classify_path(path: &Path) -> DeliveryKind {
        let filename = path
            .file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_else(|| path.to_string_lossy());
        if crate::slack::files::is_svg_filename(&filename) {
            return DeliveryKind::SvgVector;
        }
        match lowercase_ext(path).as_deref() {
            Some("md" | "markdown" | "txt") => DeliveryKind::LongDocument,
            Some("html" | "htm") => DeliveryKind::InteractiveHtml,
            Some("svg" | "svgz") => DeliveryKind::SvgVector,
            _ => DeliveryKind::VisualFile,
        }
    }

    /// Plan delivery for a local deliverable file using default Plan A routing options.
    ///
    /// Enforces:
    /// - Rejects missing, non-file, or empty inputs cleanly.
    /// - `.md`/`.markdown` → Plan A default `VisualBrief` (or `CanvasWithMdFallback` with
    ///   `options.canvas`, `UploadMarkdown` with `options.as_file`, or `ChunkedTextFallback`).
    /// - `.txt` → direct file upload (`UploadMarkdown`).
    /// - `.html`/`.htm` → `UploadHtmlWithPreview` with 3-line teaser, optional `.png` preview,
    ///   and browser-open hint.
    /// - `.png`/`.jpg`/`.jpeg`/`.webp`/`.pdf` (and other non-SVG binaries) → `UploadVisual`.
    /// - `.svg`/`.svgz` → **HARD INTERCEPT**: always rasterizes to `.png` inside `raster_out_dir`
    ///   and returns `UploadVisual { converted_from_svg: true, .. }`; fails cleanly if rasterization fails.
    pub fn plan_file(
        path: &Path,
        explicit_teaser: Option<&str>,
        title: Option<&str>,
        preview_png: Option<&Path>,
        caps: DeliveryCapabilities,
        rasterizer: &dyn SvgRasterizer,
        raster_out_dir: &Path,
    ) -> Result<DeliveryPlan> {
        Self::plan_file_lang_with_options(
            path,
            explicit_teaser,
            title,
            preview_png,
            caps,
            DeliveryOptions::default(),
            rasterizer,
            raster_out_dir,
            false,
        )
    }

    /// Plan delivery for a local deliverable file with explicit [`DeliveryOptions`].
    #[allow(clippy::too_many_arguments)]
    pub fn plan_file_with_options(
        path: &Path,
        explicit_teaser: Option<&str>,
        title: Option<&str>,
        preview_png: Option<&Path>,
        caps: DeliveryCapabilities,
        options: DeliveryOptions,
        rasterizer: &dyn SvgRasterizer,
        raster_out_dir: &Path,
    ) -> Result<DeliveryPlan> {
        Self::plan_file_lang_with_options(
            path,
            explicit_teaser,
            title,
            preview_png,
            caps,
            options,
            rasterizer,
            raster_out_dir,
            false,
        )
    }

    /// Bilingual variant of [`Self::plan_file`] localizing user-facing hints and fallbacks.
    #[allow(clippy::too_many_arguments)]
    pub fn plan_file_lang(
        path: &Path,
        explicit_teaser: Option<&str>,
        title: Option<&str>,
        preview_png: Option<&Path>,
        caps: DeliveryCapabilities,
        rasterizer: &dyn SvgRasterizer,
        raster_out_dir: &Path,
        zh: bool,
    ) -> Result<DeliveryPlan> {
        Self::plan_file_lang_with_options(
            path,
            explicit_teaser,
            title,
            preview_png,
            caps,
            DeliveryOptions::default(),
            rasterizer,
            raster_out_dir,
            zh,
        )
    }

    /// Bilingual variant of [`Self::plan_file_with_options`] localizing user-facing hints and fallbacks.
    #[allow(clippy::too_many_arguments)]
    pub fn plan_file_lang_with_options(
        path: &Path,
        explicit_teaser: Option<&str>,
        title: Option<&str>,
        preview_png: Option<&Path>,
        caps: DeliveryCapabilities,
        options: DeliveryOptions,
        rasterizer: &dyn SvgRasterizer,
        raster_out_dir: &Path,
        zh: bool,
    ) -> Result<DeliveryPlan> {
        if options.canvas && options.as_file {
            bail!("--canvas and --as-file are mutually exclusive");
        }
        let meta = std::fs::metadata(path)
            .with_context(|| format!("deliverable file not found: {}", path.display()))?;
        if !meta.is_file() {
            bail!("deliverable path is not a regular file: {}", path.display());
        }
        if meta.len() == 0 {
            bail!("deliverable file is empty: {}", path.display());
        }
        if meta.len() > crate::slack::files::OUTBOX_MAX_UPLOAD_BYTES as u64 {
            bail!(
                "deliverable file {} ({} bytes) exceeds {} byte limit",
                path.display(),
                meta.len(),
                crate::slack::files::OUTBOX_MAX_UPLOAD_BYTES
            );
        }

        if let Some(preview) = preview_png {
            validate_preview_image(preview)?;
        }

        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.trim().is_empty())
            .context("deliverable path has no valid UTF-8 filename")?
            .to_string();
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("deliverable");

        match Self::classify_path(path) {
            DeliveryKind::LongDocument => {
                let raw_bytes =
                    read_bounded_bytes(path, crate::slack::files::OUTBOX_MAX_UPLOAD_BYTES + 1)?;
                if raw_bytes.len() > crate::slack::files::OUTBOX_MAX_UPLOAD_BYTES {
                    bail!(
                        "deliverable file {} exceeds {} byte limit",
                        path.display(),
                        crate::slack::files::OUTBOX_MAX_UPLOAD_BYTES
                    );
                }
                let raw = String::from_utf8(raw_bytes)
                    .with_context(|| format!("read UTF-8 text deliverable `{}`", path.display()))?;
                if raw.trim().is_empty() {
                    bail!(
                        "deliverable file contains only whitespace: {}",
                        path.display()
                    );
                }
                let sanitized = sanitize_outbound(&raw);
                let is_plain_text = lowercase_ext(path).as_deref() == Some("txt");
                let effective_options = if is_plain_text {
                    DeliveryOptions {
                        canvas: false,
                        as_file: true,
                    }
                } else {
                    options
                };
                Ok(plan_long_markdown(
                    &sanitized,
                    title,
                    explicit_teaser,
                    Some(&filename),
                    caps,
                    effective_options,
                    zh,
                ))
            }
            DeliveryKind::InteractiveHtml => {
                let bytes = read_bounded_bytes(path, MAX_HTML_SNIFF_BYTES)?;
                let html_text = String::from_utf8_lossy(&bytes);
                let (html_title, plain_text) = extract_html_title_and_text(&html_text);

                let resolved_title = resolve_title(title, html_title.as_deref(), stem);
                let mut teaser = build_three_line_teaser(&plain_text, explicit_teaser);
                if teaser.is_empty() {
                    teaser = if zh {
                        sanitize_outbound(&format!("交互式 HTML 页面：{resolved_title}"))
                    } else {
                        sanitize_outbound(&format!("Interactive HTML report: {resolved_title}"))
                    };
                }

                if !caps.can_upload_files {
                    return Ok(DeliveryPlan::ChunkedTextFallback {
                        teaser,
                        chunks: Vec::new(),
                        missing_scope_hint: Some(missing_files_scope_hint(zh).to_string()),
                    });
                }

                let browser_hint = if preview_png.is_some() {
                    if zh {
                        "上面是预览图，下载 .html 附件用浏览器打开就能完整交互查看。".to_string()
                    } else {
                        "Preview attached above — download the .html file and open it in your browser for full interactivity.".to_string()
                    }
                } else if zh {
                    "Slack 没法直接打开 HTML 页面，下载 .html 附件用浏览器打开就能看。".to_string()
                } else {
                    "Slack can't open HTML inline — download the .html file and open it in your browser to view interactively.".to_string()
                };

                Ok(DeliveryPlan::UploadHtmlWithPreview {
                    title: resolved_title,
                    teaser,
                    html_path: path.to_path_buf(),
                    preview_png_path: preview_png.map(Path::to_path_buf),
                    browser_hint,
                })
            }
            DeliveryKind::SvgVector => {
                std::fs::create_dir_all(raster_out_dir).with_context(|| {
                    format!(
                        "create SVG rasterization output directory: {}",
                        raster_out_dir.display()
                    )
                })?;
                let safe_stem = slugify_stem(stem, "diagram");
                let out_png_path = raster_out_dir.join(format!("{safe_stem}.png"));

                rasterizer
                    .rasterize_svg_to_png(path, &out_png_path)
                    .with_context(|| {
                        format!(
                            "failed to rasterize SVG `{filename}` to PNG (raw .svg uploads are forbidden on Slack)"
                        )
                    })?;

                if !is_non_empty_file(&out_png_path)
                    || lowercase_ext(&out_png_path).as_deref() != Some("png")
                {
                    bail!(
                        "SVG rasterizer did not produce a non-empty .png file at {}",
                        out_png_path.display()
                    );
                }

                let resolved_title = resolve_title(title, None, stem);
                let teaser = build_visual_teaser(explicit_teaser, &format!("{safe_stem}.png"), zh);

                if !caps.can_upload_files {
                    return Ok(DeliveryPlan::ChunkedTextFallback {
                        teaser,
                        chunks: Vec::new(),
                        missing_scope_hint: Some(missing_files_scope_hint(zh).to_string()),
                    });
                }

                Ok(DeliveryPlan::UploadVisual {
                    title: resolved_title,
                    teaser,
                    file_path: out_png_path,
                    converted_from_svg: true,
                })
            }
            DeliveryKind::VisualFile | DeliveryKind::ShortChat | DeliveryKind::RichBlockKit => {
                let resolved_title = resolve_title(title, None, stem);
                let teaser = build_visual_teaser(explicit_teaser, &filename, zh);

                if !caps.can_upload_files {
                    return Ok(DeliveryPlan::ChunkedTextFallback {
                        teaser,
                        chunks: Vec::new(),
                        missing_scope_hint: Some(missing_files_scope_hint(zh).to_string()),
                    });
                }

                Ok(DeliveryPlan::UploadVisual {
                    title: resolved_title,
                    teaser,
                    file_path: path.to_path_buf(),
                    converted_from_svg: false,
                })
            }
        }
    }
}

fn plan_long_markdown(
    sanitized_md: &str,
    title: Option<&str>,
    explicit_teaser: Option<&str>,
    original_filename: Option<&str>,
    caps: DeliveryCapabilities,
    options: DeliveryOptions,
    zh: bool,
) -> DeliveryPlan {
    let first_heading = extract_first_heading(sanitized_md);
    let fallback_stem = original_filename
        .and_then(|name| Path::new(name).file_stem().and_then(|s| s.to_str()))
        .unwrap_or("Moss Report");
    let resolved_title = resolve_title(title, first_heading.as_deref(), fallback_stem);
    let mut teaser = build_three_line_teaser(sanitized_md, explicit_teaser);
    if teaser.is_empty() {
        teaser = resolved_title.clone();
    }
    let filename = original_filename
        .map(str::to_string)
        .unwrap_or_else(|| format!("{}.md", slugify_stem(&resolved_title, "report")));

    if options.as_file {
        if caps.can_upload_files {
            return DeliveryPlan::UploadMarkdown {
                title: resolved_title,
                teaser,
                filename,
                content: sanitized_md.to_string(),
            };
        }
    } else if options.canvas {
        if caps.can_canvas {
            let sanitized_canvas = sanitize_canvas_markdown(sanitized_md);
            return DeliveryPlan::CanvasWithMdFallback {
                title: resolved_title,
                teaser,
                sanitized_canvas,
                raw_markdown: sanitized_md.to_string(),
                fallback_filename: filename,
            };
        } else if caps.can_upload_files {
            return DeliveryPlan::UploadMarkdown {
                title: resolved_title,
                teaser,
                filename,
                content: sanitized_md.to_string(),
            };
        }
    } else if caps.can_upload_files {
        return DeliveryPlan::VisualBrief {
            title: resolved_title,
            teaser,
            raw_markdown: sanitized_md.to_string(),
            fallback_filename: filename,
        };
    } else if caps.can_canvas {
        let sanitized_canvas = sanitize_canvas_markdown(sanitized_md);
        return DeliveryPlan::CanvasWithMdFallback {
            title: resolved_title,
            teaser,
            sanitized_canvas,
            raw_markdown: sanitized_md.to_string(),
            fallback_filename: filename,
        };
    }

    let chunks = split_markdown_chunks(sanitized_md, SLACK_MARKDOWN_BLOCK_CHAR_LIMIT);
    DeliveryPlan::ChunkedTextFallback {
        teaser,
        chunks,
        missing_scope_hint: Some(missing_files_scope_hint(zh).to_string()),
    }
}

fn validate_preview_image(preview: &Path) -> Result<()> {
    let meta = std::fs::metadata(preview)
        .with_context(|| format!("preview image not found: {}", preview.display()))?;
    if !meta.is_file() || meta.len() == 0 {
        bail!(
            "preview image is not a non-empty regular file: {}",
            preview.display()
        );
    }
    if meta.len() > crate::slack::files::OUTBOX_MAX_UPLOAD_BYTES as u64 {
        bail!(
            "preview image {} ({} bytes) exceeds {} byte limit",
            preview.display(),
            meta.len(),
            crate::slack::files::OUTBOX_MAX_UPLOAD_BYTES
        );
    }
    let filename = preview
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_else(|| preview.to_string_lossy());
    if crate::slack::files::is_svg_filename(&filename) {
        bail!(
            "preview image cannot be raw SVG (must be .png/.jpg/.webp): {}",
            preview.display()
        );
    }
    match lowercase_ext(preview).as_deref() {
        Some("png" | "jpg" | "jpeg" | "webp") => Ok(()),
        _ => bail!(
            "preview image must be a raster image (.png/.jpg/.webp): {}",
            preview.display()
        ),
    }
}

fn build_visual_teaser(explicit_teaser: Option<&str>, filename: &str, zh: bool) -> String {
    let explicit = build_three_line_teaser("", explicit_teaser);
    if !explicit.is_empty() {
        explicit
    } else if zh {
        sanitize_outbound(&format!("已附上 {filename}"))
    } else {
        sanitize_outbound(&format!("Attached {filename}"))
    }
}

fn resolve_title(explicit: Option<&str>, inferred: Option<&str>, fallback: &str) -> String {
    let chosen = explicit
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| inferred.map(str::trim).filter(|s| !s.is_empty()))
        .unwrap_or(fallback);
    clip_teaser_line(&sanitize_outbound(chosen), 120)
}

fn extract_first_heading(markdown: &str) -> Option<String> {
    let normalized = markdown.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let start_idx = skip_yaml_frontmatter(&lines);
    let mut in_fence: Option<(char, usize)> = None;

    for &line in &lines[start_idx..] {
        if let Some((ch, min_len)) = in_fence {
            if is_fence_close(line, ch, min_len) {
                in_fence = None;
            }
            continue;
        }
        if let Some((ch, len, _)) = detect_fence_open(line) {
            in_fence = Some((ch, len));
            continue;
        }
        let trimmed = line.trim_start();
        let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&hashes) {
            let rest = &trimmed[hashes..];
            if rest.starts_with(' ') || rest.starts_with('\t') {
                let heading = rest.trim().trim_end_matches('#').trim();
                if !heading.is_empty() {
                    return Some(heading.to_string());
                }
            }
        }
    }
    None
}

fn skip_yaml_frontmatter(lines: &[&str]) -> usize {
    if lines.first().map(|l| l.trim()) != Some("---") {
        return 0;
    }
    for (idx, line) in lines.iter().enumerate().skip(1) {
        let trimmed = line.trim();
        if trimmed == "---" || trimmed == "..." {
            return idx + 1;
        }
    }
    0
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let no_ws: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    if no_ws.len() < 3 {
        return false;
    }
    let first = no_ws.as_bytes()[0];
    matches!(first, b'-' | b'*' | b'_') && no_ws.bytes().all(|b| b == first)
}

fn is_any_table_delimiter(trimmed: &str) -> bool {
    if !trimmed.contains('|') {
        return false;
    }
    let Some(cells) = parse_pipe_row(trimmed) else {
        return false;
    };
    is_delimiter_row(trimmed, cells.len())
}

fn clean_teaser_line(trimmed: &str) -> String {
    let mut s = trimmed;

    // Strip leading blockquote markers (`> `).
    while let Some(after_gt) = s.strip_prefix('>') {
        s = after_gt.trim_start();
    }

    // Strip leading ATX heading hashes (`### Title` -> `Title`).
    let hashes = s.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &s[hashes..];
        if rest.starts_with(' ') || rest.starts_with('\t') {
            s = rest.trim().trim_end_matches('#').trim();
        }
    }

    // Convert pipe-table rows into plain dot-separated summaries.
    if s.contains('|') {
        if let Some(cells) = parse_pipe_row(s) {
            let joined: Vec<&str> = cells
                .iter()
                .map(|c| c.trim())
                .filter(|c| !c.is_empty())
                .collect();
            return collapse_whitespace(&joined.join(" · "));
        }
    }

    collapse_whitespace(s)
}

fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clip_teaser_line(line: &str, max_chars: usize) -> String {
    let limit = max_chars.max(1);
    if line.chars().count() <= limit {
        return line.to_string();
    }
    if limit == 1 {
        return "…".to_string();
    }
    let take_chars = limit - 1;
    let mut end_byte = line
        .char_indices()
        .nth(take_chars)
        .map_or(line.len(), |(idx, _)| idx);
    while end_byte > 0 && !line.is_char_boundary(end_byte) {
        end_byte -= 1;
    }
    let head = balance_truncated_inline_markers(line[..end_byte].trim_end());
    format!("{head}…")
}

/// Remove unclosed trailing Markdown inline delimiters (`**`, `~~`, `` ` ``) caused by
/// mid-span truncation so clipped Slack teasers never emit raw unmatched markers.
fn balance_truncated_inline_markers(s: &str) -> String {
    let mut out = s.trim_end_matches(['*', '~', '`']).trim_end().to_string();
    // If an odd number of backticks remain, drop the last unclosed one.
    if out.bytes().filter(|&b| b == b'`').count() % 2 == 1 {
        if let Some(pos) = out.rfind('`') {
            out.remove(pos);
        }
    }
    // If an odd number of `**` markers remain outside backticks, drop the last unclosed `**`.
    if out.matches("**").count() % 2 == 1 {
        if let Some(pos) = out.rfind("**") {
            out.replace_range(pos..pos + 2, "");
        }
    }
    if out.matches("~~").count() % 2 == 1 {
        if let Some(pos) = out.rfind("~~") {
            out.replace_range(pos..pos + 2, "");
        }
    }
    out.trim_end().to_string()
}

fn lowercase_ext(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
}

fn is_non_empty_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0)
}

fn slugify_stem(raw: &str, default_stem: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if (ch == '-' || ch == '_' || ch.is_whitespace()) && !slug.is_empty() && !last_dash {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= 48 {
            break;
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        default_stem.to_string()
    } else {
        trimmed.to_string()
    }
}

fn read_bounded_bytes(path: &Path, max_bytes: usize) -> Result<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path)
        .with_context(|| format!("open deliverable: {}", path.display()))?;
    let mut buf = Vec::new();
    file.take(max_bytes as u64)
        .read_to_end(&mut buf)
        .with_context(|| format!("read deliverable: {}", path.display()))?;
    Ok(buf)
}

/// Extract `<title>` (if present) and stripped plain text from HTML without external crates.
fn extract_html_title_and_text(html: &str) -> (Option<String>, String) {
    let title = find_html_tag(html, "<title").and_then(|start| {
        let after_prefix = &html[start + "<title".len()..];
        let open_gt = after_prefix.find('>')?;
        if after_prefix[..open_gt].trim_end().ends_with('/') {
            return None;
        }
        let body = &after_prefix[open_gt + 1..];
        let close_pos = find_html_tag(body, "</title")?;
        let after_close_prefix = &body[close_pos + "</title".len()..];
        after_close_prefix.find('>')?;
        let raw_title = body[..close_pos].trim();
        let decoded = decode_basic_html_entities(raw_title);
        let collapsed = collapse_whitespace(&decoded);
        if collapsed.is_empty() {
            None
        } else {
            Some(collapsed)
        }
    });

    // Strip `<script>...</script>`, `<style>...</style>`, and `<head>...</head>` blocks
    // with strict tag-boundary checks so HTML5 `<header>` is never confused with `<head>`.
    let without_scripts = strip_html_block(html, "script");
    let without_styles = strip_html_block(&without_scripts, "style");
    let without_head = strip_html_block(&without_styles, "head");

    let mut plain = String::with_capacity(without_head.len().min(4096));
    let mut in_tag = false;
    let mut tag_buf = String::new();
    for ch in without_head.chars() {
        if in_tag {
            if ch == '>' {
                in_tag = false;
                let tag_name = tag_buf
                    .trim()
                    .trim_start_matches('/')
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim_end_matches('/')
                    .to_ascii_lowercase();
                if matches!(
                    tag_name.as_str(),
                    "p" | "div"
                        | "br"
                        | "li"
                        | "tr"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                        | "section"
                        | "article"
                        | "header"
                        | "main"
                        | "footer"
                        | "nav"
                ) {
                    plain.push('\n');
                }
                tag_buf.clear();
            } else if tag_buf.len() < 32 {
                tag_buf.push(ch);
            }
        } else if ch == '<' {
            in_tag = true;
            tag_buf.clear();
        } else {
            plain.push(ch);
        }
    }

    let decoded = decode_basic_html_entities(&plain);
    (title, decoded)
}

fn is_html_tag_boundary(byte: u8) -> bool {
    matches!(byte, b'>' | b'/' | b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
}

/// Find the first ASCII case-insensitive occurrence of `tag_prefix_lower` (e.g. `"<head"`,
/// `"</head"`, `"<title"`, `"</title"`) whose immediately following byte is a valid HTML
/// tag boundary (`>`, `/`, or ASCII whitespace).
fn find_html_tag(haystack: &str, tag_prefix_lower: &str) -> Option<usize> {
    let h_bytes = haystack.as_bytes();
    let n_bytes = tag_prefix_lower.as_bytes();
    if n_bytes.is_empty() || n_bytes.len() >= h_bytes.len() {
        return None;
    }
    for idx in 0..=(h_bytes.len() - n_bytes.len() - 1) {
        if h_bytes[idx..idx + n_bytes.len()]
            .iter()
            .zip(n_bytes.iter())
            .all(|(h, n)| h.to_ascii_lowercase() == *n)
            && is_html_tag_boundary(h_bytes[idx + n_bytes.len()])
        {
            return Some(idx);
        }
    }
    None
}

fn strip_html_block(input: &str, tag: &str) -> String {
    let open_pat = format!("<{}", tag.to_ascii_lowercase());
    let close_pat = format!("</{}", tag.to_ascii_lowercase());
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(pos) = find_html_tag(rest, &open_pat) {
        out.push_str(&rest[..pos]);
        let after_prefix = &rest[pos + open_pat.len()..];
        let Some(open_gt) = after_prefix.find('>') else {
            // Unclosed opening tag: drop remainder of that block.
            return out;
        };
        if after_prefix[..open_gt].trim_end().ends_with('/') {
            // Self-closing tag (e.g. `<script src="..." />` or `<head/>`).
            rest = &after_prefix[open_gt + 1..];
            continue;
        }
        let body = &after_prefix[open_gt + 1..];
        if let Some(close_pos) = find_html_tag(body, &close_pat) {
            let after_close_prefix = &body[close_pos + close_pat.len()..];
            if let Some(close_gt) = after_close_prefix.find('>') {
                rest = &after_close_prefix[close_gt + 1..];
            } else {
                return out;
            }
        } else {
            // Unclosed block: drop remainder of that block.
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn decode_basic_html_entities(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockOkRasterizer;

    impl SvgRasterizer for MockOkRasterizer {
        fn rasterize_svg_to_png(&self, _svg_path: &Path, out_png_path: &Path) -> Result<()> {
            // Write a minimal valid PNG header signature so the output is a real non-empty file.
            let png_bytes: &[u8] = b"\x89PNG\r\n\x1a\nMOCK_RASTERIZED_PNG";
            std::fs::write(out_png_path, png_bytes)?;
            Ok(())
        }
    }

    struct MockFailingRasterizer;

    impl SvgRasterizer for MockFailingRasterizer {
        fn rasterize_svg_to_png(&self, _svg_path: &Path, _out_png_path: &Path) -> Result<()> {
            bail!("no rasterizer installed")
        }
    }

    #[test]
    fn plans_all_five_content_routes_and_capability_fallbacks() {
        let full_caps = DeliveryCapabilities::default();
        let dir = tempfile::tempdir().unwrap();
        let raster_dir = dir.path().join("raster");

        // Long report file routing & capability fallbacks:
        // (a) Plan A default -> VisualBrief (editorial 2x Retina PNG + 3-line teaser)
        let mut long_doc = String::from("# Quarterly Architecture Audit\n\n#### Deep Finding\n\n");
        long_doc.push_str(&"Concrete observation line for capacity planning.\n".repeat(55));
        assert!(long_doc.chars().count() > LONG_DOC_THRESHOLD_CHARS);
        let long_md_path = dir.path().join("quarterly-architecture-audit.md");
        std::fs::write(&long_md_path, &long_doc).unwrap();

        let visual_plan = DeliveryPlanner::plan_file(
            &long_md_path,
            None,
            None,
            None,
            full_caps,
            &MockOkRasterizer,
            &raster_dir,
        )
        .unwrap();
        match visual_plan {
            DeliveryPlan::VisualBrief {
                title,
                teaser,
                fallback_filename,
                ..
            } => {
                assert_eq!(title, "Quarterly Architecture Audit");
                assert_eq!(fallback_filename, "quarterly-architecture-audit.md");
                assert!(teaser.lines().count() <= MAX_TEASER_LINES);
            }
            other => panic!("expected VisualBrief by default, got {other:?}"),
        }

        // (a2) Explicit `--canvas` -> CanvasWithMdFallback (sanitized canvas + 3-line teaser)
        let canvas_opts = DeliveryOptions {
            canvas: true,
            as_file: false,
        };
        let canvas_plan = DeliveryPlanner::plan_file_with_options(
            &long_md_path,
            None,
            None,
            None,
            full_caps,
            canvas_opts,
            &MockOkRasterizer,
            &raster_dir,
        )
        .unwrap();
        match canvas_plan {
            DeliveryPlan::CanvasWithMdFallback {
                title,
                teaser,
                sanitized_canvas,
                fallback_filename,
                ..
            } => {
                assert_eq!(title, "Quarterly Architecture Audit");
                assert_eq!(fallback_filename, "quarterly-architecture-audit.md");
                assert!(teaser.lines().count() <= MAX_TEASER_LINES);
                assert_eq!(sanitized_canvas.downgraded_headings, 1);
                assert!(!sanitized_canvas.markdown.contains("#### "));
            }
            other => panic!("expected CanvasWithMdFallback with --canvas, got {other:?}"),
        }

        // (a3) `--canvas` + `--as-file` together -> clear error
        assert!(DeliveryPlanner::plan_file_with_options(
            &long_md_path,
            None,
            None,
            None,
            full_caps,
            DeliveryOptions {
                canvas: true,
                as_file: true,
            },
            &MockOkRasterizer,
            &raster_dir,
        )
        .is_err());

        // (b) `--as-file` (or `--canvas` with can_canvas = false) -> UploadMarkdown
        let md_only_caps = DeliveryCapabilities {
            can_canvas: false,
            can_upload_files: true,
        };
        let md_plan = DeliveryPlanner::plan_file_with_options(
            &long_md_path,
            None,
            None,
            None,
            md_only_caps,
            canvas_opts,
            &MockOkRasterizer,
            &raster_dir,
        )
        .unwrap();
        match md_plan {
            DeliveryPlan::UploadMarkdown {
                title,
                teaser,
                filename,
                content,
            } => {
                assert_eq!(title, "Quarterly Architecture Audit");
                assert_eq!(filename, "quarterly-architecture-audit.md");
                assert!(!teaser.is_empty());
                assert!(content.contains("Quarterly Architecture Audit"));
            }
            other => panic!("expected UploadMarkdown, got {other:?}"),
        }

        let as_file_plan = DeliveryPlanner::plan_file_with_options(
            &long_md_path,
            None,
            None,
            None,
            full_caps,
            DeliveryOptions {
                canvas: false,
                as_file: true,
            },
            &MockOkRasterizer,
            &raster_dir,
        )
        .unwrap();
        assert!(matches!(as_file_plan, DeliveryPlan::UploadMarkdown { .. }));

        // (c) can_canvas = false, can_upload_files = false -> ChunkedTextFallback + reinstall hint
        let no_scope_caps = DeliveryCapabilities {
            can_canvas: false,
            can_upload_files: false,
        };
        let chunk_plan = DeliveryPlanner::plan_file(
            &long_md_path,
            None,
            None,
            None,
            no_scope_caps,
            &MockOkRasterizer,
            &raster_dir,
        )
        .unwrap();
        match chunk_plan {
            DeliveryPlan::ChunkedTextFallback {
                teaser,
                chunks,
                missing_scope_hint,
            } => {
                assert!(!teaser.is_empty());
                assert!(!chunks.is_empty());
                assert!(missing_scope_hint
                    .as_deref()
                    .is_some_and(|h| h.contains("reinstall") && !h.contains("files:write")));
            }
            other => panic!("expected ChunkedTextFallback, got {other:?}"),
        }

        // File routes: .md, .png, .pdf, and empty/missing rejection.
        let md_path = dir.path().join("audit.md");
        std::fs::write(&md_path, "# Audit\nAll clear.\n").unwrap();
        let file_md_plan = DeliveryPlanner::plan_file(
            &md_path,
            None,
            None,
            None,
            full_caps,
            &MockOkRasterizer,
            &raster_dir,
        )
        .unwrap();
        assert!(matches!(file_md_plan, DeliveryPlan::VisualBrief { .. }));

        // Plain `.txt` files must bypass Canvas and upload directly as files even when Canvas is enabled.
        let txt_path = dir.path().join("notes.txt");
        std::fs::write(&txt_path, "Plain log dump\nLine 2\n").unwrap();
        let file_txt_plan = DeliveryPlanner::plan_file(
            &txt_path,
            None,
            None,
            None,
            full_caps,
            &MockOkRasterizer,
            &raster_dir,
        )
        .unwrap();
        assert!(
            matches!(file_txt_plan, DeliveryPlan::UploadMarkdown { ref filename, .. } if filename == "notes.txt"),
            "expected .txt to upload directly as file, got {file_txt_plan:?}"
        );

        let png_path = dir.path().join("chart.png");
        std::fs::write(&png_path, b"\x89PNG\r\n\x1a\nDATA").unwrap();
        let png_plan = DeliveryPlanner::plan_file(
            &png_path,
            Some("Latency dropped 42% after caching."),
            None,
            None,
            full_caps,
            &MockOkRasterizer,
            &raster_dir,
        )
        .unwrap();
        match png_plan {
            DeliveryPlan::UploadVisual {
                file_path,
                converted_from_svg,
                teaser,
                ..
            } => {
                assert_eq!(file_path, png_path);
                assert!(!converted_from_svg);
                assert_eq!(teaser, "Latency dropped 42% after caching.");
            }
            other => panic!("expected UploadVisual, got {other:?}"),
        }

        let pdf_path = dir.path().join("deck.pdf");
        std::fs::write(&pdf_path, b"%PDF-1.7\n").unwrap();
        let pdf_plan = DeliveryPlanner::plan_file(
            &pdf_path,
            None,
            None,
            None,
            full_caps,
            &MockOkRasterizer,
            &raster_dir,
        )
        .unwrap();
        assert!(matches!(
            pdf_plan,
            DeliveryPlan::UploadVisual {
                converted_from_svg: false,
                ..
            }
        ));

        // Empty and missing files fail cleanly.
        let empty_path = dir.path().join("empty.md");
        std::fs::write(&empty_path, b"").unwrap();
        assert!(DeliveryPlanner::plan_file(
            &empty_path,
            None,
            None,
            None,
            full_caps,
            &MockOkRasterizer,
            &raster_dir
        )
        .is_err());
        assert!(DeliveryPlanner::plan_file(
            &dir.path().join("missing.md"),
            None,
            None,
            None,
            full_caps,
            &MockOkRasterizer,
            &raster_dir
        )
        .is_err());
    }

    #[test]
    fn never_uploads_raw_svg_and_rasterizes_to_png() {
        let dir = tempfile::tempdir().unwrap();
        let svg_path = dir.path().join("topology.svg");
        std::fs::write(
            &svg_path,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="40"><text>Moss</text></svg>"#,
        )
        .unwrap();
        let raster_dir = dir.path().join("out");

        assert_eq!(
            DeliveryPlanner::classify_path(&svg_path),
            DeliveryKind::SvgVector
        );

        // 1. With working rasterizer: converts to `.png` inside `raster_out_dir`, never raw `.svg`.
        let ok_plan = DeliveryPlanner::plan_file(
            &svg_path,
            Some("Updated cluster routing diagram."),
            Some("Cluster Topology"),
            None,
            DeliveryCapabilities::default(),
            &MockOkRasterizer,
            &raster_dir,
        )
        .unwrap();

        match ok_plan {
            DeliveryPlan::UploadVisual {
                title,
                teaser,
                file_path,
                converted_from_svg,
            } => {
                assert!(converted_from_svg);
                assert_eq!(title, "Cluster Topology");
                assert_eq!(teaser, "Updated cluster routing diagram.");
                assert_eq!(
                    file_path.extension().and_then(|e| e.to_str()),
                    Some("png"),
                    "rasterized SVG must produce a .png path, never .svg"
                );
                assert_ne!(file_path, svg_path);
                assert!(file_path.starts_with(&raster_dir));
                assert!(file_path.exists());
            }
            other => panic!("expected UploadVisual for rasterized SVG, got {other:?}"),
        }

        // 2. When rasterizer fails: MUST return Err — raw `.svg` can NEVER slip through.
        let err = DeliveryPlanner::plan_file(
            &svg_path,
            None,
            None,
            None,
            DeliveryCapabilities::default(),
            &MockFailingRasterizer,
            &dir.path().join("out-fail"),
        )
        .expect_err("raw .svg must fail cleanly when rasterizer fails");
        let msg = format!("{err:#}");
        assert!(
            msg.contains("rasterize") || msg.contains("SVG"),
            "error should explain SVG rasterization failure: {msg}"
        );
    }

    #[test]
    fn html_artifact_pairs_three_line_teaser_preview_png_and_browser_hint() {
        let dir = tempfile::tempdir().unwrap();
        let html_path = dir.path().join("latency-dashboard.html");
        std::fs::write(
            &html_path,
            "<!DOCTYPE html><html><head><title>Latency Dashboard</title><style>body{color:red}</style></head>\
             <body><h1>P95 dropped from 420ms to 180ms</h1>\
             <p>Cache hit rate reached 94% across all regions.</p>\
             <p>Interactive breakdown covers the last 14 days.</p>\
             <p>Fourth paragraph should not overflow the 3-line teaser.</p>\
             <script>console.log('ignored');</script></body></html>",
        )
        .unwrap();
        let preview_path = dir.path().join("preview.png");
        std::fs::write(&preview_path, b"\x89PNG\r\n\x1a\nPREVIEW").unwrap();

        let plan = DeliveryPlanner::plan_file(
            &html_path,
            None,
            None,
            Some(&preview_path),
            DeliveryCapabilities::default(),
            &MockOkRasterizer,
            &dir.path().join("raster"),
        )
        .unwrap();

        match plan {
            DeliveryPlan::UploadHtmlWithPreview {
                title,
                teaser,
                html_path: got_html,
                preview_png_path,
                browser_hint,
            } => {
                assert_eq!(title, "Latency Dashboard");
                assert_eq!(got_html, html_path);
                assert_eq!(preview_png_path, Some(preview_path));
                assert_eq!(teaser.lines().count(), 3);
                assert!(teaser.contains("P95 dropped from 420ms to 180ms"));
                assert!(!teaser.contains("console.log"));
                assert!(!teaser.contains("body{color:red}"));
                assert!(!teaser.contains("Fourth paragraph"));
                assert!(browser_hint.contains("browser"));
                assert!(browser_hint.contains(".html"));
            }
            other => panic!("expected UploadHtmlWithPreview, got {other:?}"),
        }

        // Without preview image, browser hint explains inline HTML is not executed in Slack.
        let no_preview = DeliveryPlanner::plan_file(
            &html_path,
            Some("Line 1\nLine 2"),
            Some("Custom HTML Title"),
            None,
            DeliveryCapabilities::default(),
            &MockOkRasterizer,
            &dir.path().join("raster"),
        )
        .unwrap();
        match no_preview {
            DeliveryPlan::UploadHtmlWithPreview {
                title,
                teaser,
                preview_png_path,
                browser_hint,
                ..
            } => {
                assert_eq!(title, "Custom HTML Title");
                assert_eq!(teaser, "Line 1\nLine 2");
                assert_eq!(preview_png_path, None);
                assert!(browser_hint.contains("download"));
                assert!(browser_hint.contains("browser"));
            }
            other => panic!("expected UploadHtmlWithPreview, got {other:?}"),
        }

        // Rejects an SVG masquerading as a preview image.
        let svg_preview = dir.path().join("bad-preview.svg");
        std::fs::write(&svg_preview, b"<svg/>").unwrap();
        assert!(DeliveryPlanner::plan_file(
            &html_path,
            None,
            None,
            Some(&svg_preview),
            DeliveryCapabilities::default(),
            &MockOkRasterizer,
            &dir.path().join("raster"),
        )
        .is_err());
    }

    #[test]
    fn three_line_teaser_caps_lines_strips_fences_and_redacts_secrets() {
        let md = concat!(
            "\
---
title: Secret Draft
author: moss
---

```bash
echo xox",
            "b-1234567890-insidefence999
should never appear in teaser
```

### Deployment Verdict for <!here>
| Region | Token |
| --- | --- |
| us-east | xox",
            "b-1234567890-leakedsecret123 |
Fourth line must be excluded from the 3-line teaser.
"
        );

        let teaser = build_three_line_teaser(md, None);
        let lines: Vec<&str> = teaser.lines().collect();
        assert_eq!(lines.len(), 3, "teaser must cap at 3 lines: {teaser:?}");
        assert!(!teaser.contains("title: Secret Draft"));
        assert!(!teaser.contains("should never appear"));
        assert!(!teaser.contains("### "));
        assert!(!teaser.contains("xoxb-"));
        assert!(!teaser.contains("<!here>"));
        assert!(teaser.contains("`@here`"));
        assert!(teaser.contains("[REDACTED]"));
        assert!(lines[0].starts_with("Deployment Verdict"));
        assert!(lines[1].contains("Region · Token"));
        assert!(!teaser.contains("Fourth line"));

        // Explicit teaser also enforces 3-line cap, 160-char line cap, and secret redaction.
        let long_line = format!("Summary {} end", "a".repeat(220));
        let explicit = format!(
            "Line 1 with <!channel> and {}\n\n{long_line}\nLine 3\nLine 4 dropped",
            concat!("xox", "b-1234567890-explicitsecret9")
        );
        let normalized = build_three_line_teaser(md, Some(&explicit));
        let norm_lines: Vec<&str> = normalized.lines().collect();
        assert_eq!(norm_lines.len(), 3);
        assert!(!normalized.contains("xoxb-"));
        assert!(!normalized.contains("<!channel>"));
        assert!(normalized.contains("`@channel`"));
        assert!(normalized.contains("[REDACTED]"));
        assert!(!normalized.contains("Line 4 dropped"));
        for l in &norm_lines {
            assert!(
                l.chars().count() <= MAX_TEASER_LINE_CHARS,
                "teaser line exceeded 160 chars ({}): {l}",
                l.chars().count()
            );
        }
    }

    #[test]
    fn classify_path_catches_trailing_space_and_truncated_svg() {
        let truncated_svg = format!("{}.svg.{}", "a".repeat(116), "x".repeat(20));
        assert_eq!(
            DeliveryPlanner::classify_path(Path::new("diagram.svg ")),
            DeliveryKind::SvgVector
        );
        assert_eq!(
            DeliveryPlanner::classify_path(Path::new("diagram.svg/")),
            DeliveryKind::SvgVector
        );
        assert_eq!(
            DeliveryPlanner::classify_path(Path::new(&truncated_svg)),
            DeliveryKind::SvgVector
        );
        assert_eq!(
            DeliveryPlanner::classify_path(Path::new("chart.SVGZ")),
            DeliveryKind::SvgVector
        );
        assert_eq!(
            DeliveryPlanner::classify_path(Path::new("diagram.svg.png")),
            DeliveryKind::VisualFile
        );
    }

    #[test]
    fn html5_header_tag_does_not_truncate_body_teaser() {
        let dir = tempfile::tempdir().unwrap();
        let html_path = dir.path().join("q4-report.html");
        std::fs::write(
            &html_path,
            "<head><title>Q4 Report</title></head><body><header><h1>Overview</h1></header><main><p>Revenue grew 42%.</p></main></body>",
        )
        .unwrap();

        let plan = DeliveryPlanner::plan_file(
            &html_path,
            None,
            None,
            None,
            DeliveryCapabilities::default(),
            &MockOkRasterizer,
            &dir.path().join("raster"),
        )
        .unwrap();

        match plan {
            DeliveryPlan::UploadHtmlWithPreview { title, teaser, .. } => {
                assert_eq!(title, "Q4 Report");
                assert!(
                    teaser.contains("Overview"),
                    "HTML5 <header> content must be preserved in teaser: {teaser:?}"
                );
                assert!(
                    teaser.contains("Revenue grew 42%."),
                    "HTML5 <main> content after <header> must be preserved in teaser: {teaser:?}"
                );
            }
            other => panic!("expected UploadHtmlWithPreview, got {other:?}"),
        }

        // Also ensure `<titlebar>` is not mistaken for `<title>`.
        let (title, text) = extract_html_title_and_text(
            "<titlebar>Ignored</titlebar><head><title>Real Title</title ></head>\
             <body><header>Banner</header><p>Body text</p></body>",
        );
        assert_eq!(title.as_deref(), Some("Real Title"));
        assert!(text.contains("Banner"));
        assert!(text.contains("Body text"));
    }

    #[test]
    fn plan_file_enforces_25mib_upload_cap() {
        let dir = tempfile::tempdir().unwrap();
        let big_md = dir.path().join("huge.md");
        let f = std::fs::File::create(&big_md).unwrap();
        f.set_len((crate::slack::files::OUTBOX_MAX_UPLOAD_BYTES + 1) as u64)
            .unwrap();

        let err = DeliveryPlanner::plan_file(
            &big_md,
            None,
            None,
            None,
            DeliveryCapabilities::default(),
            &MockOkRasterizer,
            &dir.path().join("raster"),
        )
        .expect_err("plan_file must reject files over 25 MiB");
        assert!(
            err.to_string().contains("exceeds"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn plan_file_lang_localizes_hints_and_fallbacks_in_zh() {
        let dir = tempfile::tempdir().unwrap();
        let html_path = dir.path().join("empty.html");
        std::fs::write(
            &html_path,
            "<html><head><title>架构图</title></head><body></body></html>",
        )
        .unwrap();
        let plan = DeliveryPlanner::plan_file_lang(
            &html_path,
            None,
            None,
            None,
            DeliveryCapabilities::default(),
            &MockOkRasterizer,
            &dir.path().join("raster"),
            true,
        )
        .unwrap();
        match plan {
            DeliveryPlan::UploadHtmlWithPreview {
                teaser,
                browser_hint,
                ..
            } => {
                assert!(teaser.contains("交互式 HTML"), "{teaser}");
                assert!(browser_hint.contains("浏览器打开"), "{browser_hint}");
            }
            other => panic!("expected UploadHtmlWithPreview, got {other:?}"),
        }

        let png_path = dir.path().join("chart.png");
        std::fs::write(&png_path, b"PNGDATA").unwrap();
        let no_upload = DeliveryCapabilities {
            can_canvas: false,
            can_upload_files: false,
        };
        let fallback = DeliveryPlanner::plan_file_lang(
            &png_path,
            None,
            None,
            None,
            no_upload,
            &MockOkRasterizer,
            &dir.path().join("raster"),
            true,
        )
        .unwrap();
        match fallback {
            DeliveryPlan::ChunkedTextFallback {
                teaser,
                missing_scope_hint,
                ..
            } => {
                assert!(teaser.contains("已附上 chart.png"), "{teaser}");
                let hint = missing_scope_hint.unwrap();
                assert!(hint.contains("重新安装"), "{hint}");
                assert!(!hint.contains("files:write"), "{hint}");
            }
            other => panic!("expected ChunkedTextFallback, got {other:?}"),
        }
    }
}
