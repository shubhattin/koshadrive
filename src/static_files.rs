//! Static frontend serving, compiled in only with `SERVE_STATIC=true` (see
//! `build.rs`). Serves the SvelteKit adapter-static bundle from `STATIC_DIR`
//! (runtime env, default `./public`).
//!
//! - Existing files are served as-is; `/_app/immutable/*` gets a 1-year
//!   immutable `Cache-Control` (content-hashed names).
//! - `/login` → `login.html` (prerendered pages, no trailing slash).
//! - Any other miss falls back to the SPA shell `200.html` (status 200), so
//!   client-side routing works on deep links.
//! - `/api/*` misses keep the JSON 404 from the API router.

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderValue, Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use std::path::PathBuf;
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};

const DEFAULT_STATIC_DIR: &str = "public";
const SPA_FALLBACK: &str = "200.html";

pub fn static_dir() -> PathBuf {
  std::env::var("STATIC_DIR")
    .ok()
    .filter(|s| !s.trim().is_empty())
    .unwrap_or_else(|| DEFAULT_STATIC_DIR.into())
    .into()
}

/// Replace the router's fallback: `/api/*` → JSON 404, everything else →
/// static bundle with SPA fallback.
pub fn attach(router: Router) -> Router {
  let dir = static_dir();
  if !dir.join(SPA_FALLBACK).is_file() {
    eprintln!(
      "warning: SERVE_STATIC build but {} not found; frontend requests will 404",
      dir.join(SPA_FALLBACK).display()
    );
  } else {
    eprintln!("serving static frontend from {}", dir.display());
  }
  let serve = ServeDir::new(&dir)
    .append_index_html_on_directories(true)
    .fallback(ServeFile::new(dir.join(SPA_FALLBACK)));

  router.fallback(move |req: Request<Body>| {
    let serve = serve.clone();
    let dir = dir.clone();
    async move {
      let path = req.uri().path().to_owned();
      if path == "/api" || path.starts_with("/api/") {
        return (
          StatusCode::NOT_FOUND,
          axum::Json(serde_json::json!({ "error": format!("Not found: {path}") })),
        )
          .into_response();
      }

      // Prerendered pages are emitted as `<route>.html`; map `/login` to it.
      let mut req = req;
      let trimmed = path.trim_end_matches('/');
      if !trimmed.is_empty()
        && !trimmed.rsplit('/').next().unwrap_or("").contains('.')
        && dir
          .join(format!("{}.html", trimmed.trim_start_matches('/')))
          .is_file()
      {
        let mut uri = format!("{trimmed}.html");
        if let Some(q) = req.uri().query() {
          uri = format!("{uri}?{q}");
        }
        if let Ok(u) = uri.parse() {
          *req.uri_mut() = u;
        }
      }

      let mut res: Response = match serve.oneshot(req).await {
        Ok(r) => r.map(Body::new),
        Err(never) => match never {},
      };
      let cache = if path.starts_with("/_app/immutable/") {
        "public, max-age=31536000, immutable"
      } else {
        "no-cache"
      };
      if res.status().is_success() {
        res
          .headers_mut()
          .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
      }
      res
    }
  })
}
