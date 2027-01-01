//! Background work that must survive the HTTP response.
//!
//! On an always-on host (VPS / Docker / local `cargo run`), plain
//! `tokio::spawn` runs the future to completion without leaking finished
//! `JoinHandle`s in a global `Awaiter` vector.
//!
//! On Vercel serverless (`VERCEL=1`), `vercel_runtime`'s `wait_until` sends
//! the per-request `end` IPC message immediately and drains only on `SIGTERM`,
//! which lets the platform freeze the container between HTTP requests.
//! Long-running jobs like document indexing therefore check [`on_vercel`] and
//! run inline inside the active HTTP request instead; [`spawn_after_response`]
//! still uses `wait_until` on Vercel for lightweight fire-and-forget work.

use std::future::Future;

/// True when running inside Vercel's serverless runtime (`VERCEL=1`).
pub fn on_vercel() -> bool {
  std::env::var_os("VERCEL").is_some()
}

/// Fire-and-forget work that outlives the response.
pub fn spawn_after_response<F>(future: F)
where
  F: Future<Output = ()> + Send + 'static,
{
  if on_vercel() {
    vercel_runtime::AppState::new(vercel_runtime::LogContext::new(None, None, None))
      .wait_until(future);
  } else {
    tokio::spawn(future);
  }
}
