//! Build-time switch for serving the static frontend from the axum binary.
//!
//! `SERVE_STATIC=true cargo build --release --bin main` compiles in the
//! `serve_static` cfg, which makes the server serve the prebuilt SvelteKit
//! bundle (adapter-static output) for every non-`/api` path. Without it the
//! binary is API-only, as on Vercel.

fn main() {
  println!("cargo::rustc-check-cfg=cfg(serve_static)");
  println!("cargo::rerun-if-env-changed=SERVE_STATIC");
  let on = std::env::var("SERVE_STATIC")
    .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
    .unwrap_or(false);
  if on {
    println!("cargo::rustc-cfg=serve_static");
  }
}
