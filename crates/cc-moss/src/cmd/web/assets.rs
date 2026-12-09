//! Static frontend asset serving for the embedded Web Console.
//!
//! Resolution order:
//! 1. `CC_MOSS_WEB_DEV_DIR` (when set and pointing to an existing directory — local hot-dev override),
//!    served from inside a strict `canonicalize` + `O_NOFOLLOW` jail with SPA fallback to `index.html`.
//! 2. Compile-time embedded `apps/console/dist/` bundle via `rust-embed` (zero runtime Node dependency,
//!    works 100% offline inside the single `cc-moss` binary).
//! 3. Clean Warm Moss placeholder HTML if neither dev dir nor embedded bundle is present (e.g. bare
//!    Rust-only checkout without `pnpm --dir apps/console build`).

use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};

use rust_embed::RustEmbed;

use super::WebResponse;

/// Environment variable pointing to a local built console `dist/` directory for dev/E2E serving.
pub const WEB_DEV_DIR_ENV: &str = "CC_MOSS_WEB_DEV_DIR";

const MAX_STATIC_ASSET_BYTES: u64 = 16 * 1024 * 1024;

/// Strict CSP applied to all HTML responses served by the console.
pub const CONSOLE_HTML_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self'; frame-ancestors 'none'; base-uri 'self'";

#[derive(RustEmbed)]
#[folder = "$CC_MOSS_CONSOLE_DIST"]
struct EmbeddedConsoleAssets;

/// Serve a non-`/api/` GET path from `CC_MOSS_WEB_DEV_DIR`, compile-time embedded bundle,
/// or fallback Warm Moss HTML.
pub fn serve_static_or_placeholder(path: &str, port: u16) -> WebResponse {
    if normalize_embedded_rel_path(path).is_none() {
        return WebResponse::text(404, "Not Found\n");
    }
    if let Some(dev_dir) = dev_dir_from_env() {
        if let Some(resp) = serve_from_dev_dir(&dev_dir, path) {
            return resp;
        }
    }
    if let Some(resp) = serve_from_embedded(path) {
        return resp;
    }
    placeholder_html(port)
}

fn dev_dir_from_env() -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let raw = std::env::var_os(WEB_DEV_DIR_ENV)?;
    if raw.is_empty() {
        return None;
    }
    let dir = PathBuf::from(raw);
    let meta = std::fs::metadata(&dir).ok()?;
    meta.is_dir().then_some(dir)
}

fn serve_from_embedded(req_path: &str) -> Option<WebResponse> {
    // Only engage embedded SPA serving if an actual `index.html` was compiled in.
    EmbeddedConsoleAssets::get("index.html")?;

    let Some(rel) = normalize_embedded_rel_path(req_path) else {
        return Some(WebResponse::text(404, "Not Found\n"));
    };
    if let Some(file) = EmbeddedConsoleAssets::get(&rel) {
        return Some(build_asset_response(&rel, file.data.into_owned()));
    }

    // SPA fallback: extensionless client routes (`/todos`, `/audit`, `/skills`, etc.) serve `index.html`.
    let has_ext = Path::new(&rel).extension().is_some();
    if !has_ext {
        if let Some(index) = EmbeddedConsoleAssets::get("index.html") {
            return Some(build_asset_response("index.html", index.data.into_owned()));
        }
    }

    Some(WebResponse::text(404, "Not Found\n"))
}

fn normalize_embedded_rel_path(req_path: &str) -> Option<String> {
    let trimmed = req_path.trim_start_matches('/');
    if trimmed.is_empty() {
        return Some("index.html".to_string());
    }
    if trimmed.contains('\0') || trimmed.contains('\\') || trimmed.chars().any(char::is_control) {
        return None;
    }
    let mut parts = Vec::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_str()?;
                if s.is_empty() || s == "." || s == ".." {
                    return None;
                }
                parts.push(s);
            }
            _ => return None,
        }
    }
    if parts.is_empty() {
        Some("index.html".to_string())
    } else {
        Some(parts.join("/"))
    }
}

fn serve_from_dev_dir(dev_dir: &Path, req_path: &str) -> Option<WebResponse> {
    let canon_root = std::fs::canonicalize(dev_dir).ok()?;
    let rel = normalize_embedded_rel_path(req_path)?;

    if let Some(file_path) = resolve_jailed_asset(&canon_root, &rel) {
        if let Some(resp) = read_asset_response(&file_path, &rel) {
            return Some(resp);
        }
    }

    // SPA fallback: routes without a file extension serve `index.html`.
    let has_ext = Path::new(&rel).extension().is_some();
    if !has_ext {
        if let Some(index_path) = resolve_jailed_asset(&canon_root, "index.html") {
            return read_asset_response(&index_path, "index.html");
        }
    }

    Some(WebResponse::text(404, "Not Found\n"))
}

fn resolve_jailed_asset(canon_root: &Path, rel: &str) -> Option<PathBuf> {
    if rel.is_empty()
        || rel.contains('\0')
        || rel.contains('\\')
        || rel.chars().any(char::is_control)
    {
        return None;
    }
    let mut cur = canon_root.to_path_buf();
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_str()?;
                if s.is_empty() || s == "." || s == ".." {
                    return None;
                }
                cur.push(seg);
                let meta = std::fs::symlink_metadata(&cur).ok()?;
                if meta.file_type().is_symlink() {
                    return None;
                }
            }
            _ => return None,
        }
    }
    let meta = std::fs::symlink_metadata(&cur).ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_STATIC_ASSET_BYTES {
        return None;
    }
    let canon_file = std::fs::canonicalize(&cur).ok()?;
    if !canon_file.starts_with(canon_root) || canon_file == canon_root {
        return None;
    }
    Some(canon_file)
}

fn read_asset_response(path: &Path, rel: &str) -> Option<WebResponse> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_STATIC_ASSET_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_STATIC_ASSET_BYTES {
        return None;
    }
    Some(build_asset_response(rel, bytes))
}

fn build_asset_response(rel: &str, bytes: Vec<u8>) -> WebResponse {
    let ct = content_type_for_asset(Path::new(rel));
    let is_html = ct.starts_with("text/html");
    let mut resp = WebResponse::bytes(200, ct, bytes);
    if is_html {
        resp.add_header("Content-Security-Policy", CONSOLE_HTML_CSP);
        resp.add_header("Cache-Control", "no-store");
    } else if rel.starts_with("assets/") {
        resp.add_header("Cache-Control", "public, max-age=31536000, immutable");
    } else {
        resp.add_header("Cache-Control", "public, max-age=300");
    }
    resp
}

fn content_type_for_asset(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("txt" | "md") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn placeholder_html(port: u16) -> WebResponse {
    let html = format!(
        r#"<!doctype html>
<html lang="zh-CN">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>cc-moss 控制台</title>
  <link rel="icon" href="/favicon.svg" type="image/svg+xml" />
  <style>
    :root {{ color-scheme: light dark; }}
    body {{
      margin: 0; font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "PingFang SC", sans-serif;
      background: #FAF8F5; color: #26221E; display: grid; place-items: center; min-height: 100vh; padding: 24px;
    }}
    @media (prefers-color-scheme: dark) {{
      body {{ background: #181614; color: #F2ECE4; }}
      .card {{ background: #221F1C; border-color: #35302B; }}
      code {{ background: #2D2925; }}
    }}
    .card {{
      max-width: 520px; width: 100%; background: #FFFFFF; border: 1px solid #E8E1D7;
      border-radius: 16px; padding: 28px; box-shadow: 0 6px 24px rgba(38,34,30,0.06);
    }}
    .badge {{
      display: inline-block; padding: 4px 10px; border-radius: 999px; font-size: 12px; font-weight: 600;
      background: rgba(217,119,87,0.14); color: #C25E3C; margin-bottom: 12px;
    }}
    h1 {{ margin: 0 0 8px; font-size: 20px; letter-spacing: -0.01em; }}
    p {{ margin: 0 0 12px; line-height: 1.6; font-size: 14px; opacity: 0.85; }}
    code {{
      font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 12.5px;
      background: #F3EFE9; padding: 2px 6px; border-radius: 6px;
    }}
  </style>
</head>
<body>
  <main class="card">
    <span class="badge">127.0.0.1:{port} · Loopback Only</span>
    <h1>Moss Web Console API Ready</h1>
    <p>Embedded localhost HTTP/SSE console server is active with zero-trust cookie/CSRF isolation and zero web approval routes.</p>
    <p>Build <code>apps/console</code> or set <code>CC_MOSS_WEB_DEV_DIR</code> to serve the full Warm Moss Studio frontend.</p>
  </main>
</body>
</html>
"#
    );
    let mut resp = WebResponse::bytes(200, "text/html; charset=utf-8", html.into_bytes());
    resp.add_header("Content-Security-Policy", CONSOLE_HTML_CSP);
    resp.add_header("Cache-Control", "no-store");
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_dir_assets_get_immutable_cache_and_html_has_strict_script_csp() {
        let dir = tempfile::tempdir().unwrap();
        let assets_dir = dir.path().join("assets");
        std::fs::create_dir_all(&assets_dir).unwrap();
        std::fs::write(
            dir.path().join("index.html"),
            "<!doctype html><div id=root></div>",
        )
        .unwrap();
        std::fs::write(assets_dir.join("app-abc123.js"), "console.log('ok');").unwrap();

        let js = serve_from_dev_dir(dir.path(), "/assets/app-abc123.js").unwrap();
        assert_eq!(js.status, 200);
        let cache = js
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("Cache-Control"))
            .map(|(_, v)| v.as_str());
        assert_eq!(cache, Some("public, max-age=31536000, immutable"));

        let html = serve_from_dev_dir(dir.path(), "/todos").unwrap();
        assert_eq!(html.status, 200);
        let csp = html
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("Content-Security-Policy"))
            .map(|(_, v)| v.as_str())
            .unwrap_or("");
        assert!(csp.contains("script-src 'self';"), "{csp}");
        assert!(!csp.contains("script-src 'self' 'unsafe-inline'"), "{csp}");
    }
}
