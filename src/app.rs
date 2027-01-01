//! Router composition: every route module registers full paths on an
//! [`utoipa_axum::OpenApiRouter`]; `openapi_router` (no state) feeds the
//! OpenAPI document, `router` (with state) serves traffic locally and on Vercel.
//!
//! Every `/api` route is protected by Clerk (`ClerkLayer`, Bearer only) and the
//! per-user request limiter; handlers read the caller via the
//! [`crate::auth::AuthUser`] extractor.

use crate::state::AppState;
use crate::utils::config::EnvConfig;
use crate::utils::db::DbPool;
use crate::utils::rate_limit::{self, RateLimiter};
use axum::Router;
use axum::http::StatusCode;
use axum::http::Uri;
use axum::middleware::from_fn_with_state;
use axum::response::IntoResponse;
use clerk_rs::Clerk;
use clerk_rs::validators::axum::ClerkLayer;
use clerk_rs::validators::jwks::MemoryCacheJwksProvider;
use std::sync::Arc;
use utoipa::OpenApi;
use utoipa_axum::router::OpenApiRouter;

/// Load the Clerk secret key (used to build the `Clerk` client for `ClerkLayer`).
fn load_clerk_secret() -> Result<String, String> {
  std::env::var("CLERK_SECRET_KEY")
    .map_err(|_| "CLERK_SECRET_KEY must be set: missing environment variable".to_string())
}

/// Build shared state: validated env config + R2 client + Clerk client.
pub async fn build_state(db: DbPool) -> Result<AppState, String> {
  let config = EnvConfig::from_env()?;
  // Accept both `AWS_*` (standard SDK names, see `.env.example`) and `S3_*`
  // (the names already set on Vercel / `.env.local`). `AWS_*` wins when both
  // are present.
  let access_key = std::env::var("AWS_ACCESS_KEY_ID")
    .or_else(|_| std::env::var("S3_ACCESS_KEY_ID"))
    .map_err(|_| {
      "AWS_ACCESS_KEY_ID (or S3_ACCESS_KEY_ID) must be set: missing environment variable"
        .to_string()
    })?;
  let secret_key = std::env::var("AWS_SECRET_ACCESS_KEY")
    .or_else(|_| std::env::var("S3_SECRET_ACCESS_KEY"))
    .map_err(|_| {
      "AWS_SECRET_ACCESS_KEY (or S3_SECRET_ACCESS_KEY) must be set: missing environment variable"
        .to_string()
    })?;
  if access_key.trim().is_empty() || secret_key.trim().is_empty() {
    return Err(
      "AWS_ACCESS_KEY_ID (or S3_ACCESS_KEY_ID) must be set: missing environment variable"
        .to_string(),
    );
  }
  let s3 = crate::utils::s3::create_client(
    &config.s3_endpoint,
    &config.aws_region,
    access_key.trim(),
    secret_key.trim(),
  )
  .await;
  let (file_events, _) = tokio::sync::broadcast::channel(256);
  Ok(AppState {
    db,
    clerk: Clerk::from_secret_key(load_clerk_secret()?),
    s3,
    config: Arc::new(config),
    file_events,
  })
}

async fn fallback(uri: Uri) -> impl IntoResponse {
  (
    StatusCode::NOT_FOUND,
    axum::Json(serde_json::json!({ "error": format!("Not found: {}", uri.path()) })),
  )
}

/// Attach the Clerk JWT layer to a sub-router (Bearer token only, no cookies).
fn require_clerk(router: OpenApiRouter<AppState>, clerk: &Clerk) -> OpenApiRouter<AppState> {
  router.route_layer(ClerkLayer::new(
    MemoryCacheJwksProvider::new(clerk.clone()),
    None,
    false,
  ))
}

fn compose_openapi_router(guards: Option<(&Clerk, &RateLimiter)>) -> OpenApiRouter<AppState> {
  let protected = OpenApiRouter::new()
    .merge(crate::routes::folders::openapi_router())
    .merge(crate::routes::files::openapi_router())
    .merge(crate::routes::search::openapi_router())
    .merge(crate::routes::chat::openapi_router())
    .merge(crate::routes::voice::openapi_router())
    .merge(crate::routes::usage::openapi_router());
  // Layers added later run first: Clerk identifies the user, then the
  // limiter counts them.
  let protected = match guards {
    Some((clerk, limiter)) => require_clerk(
      protected.route_layer(from_fn_with_state(limiter.clone(), rate_limit::enforce)),
      clerk,
    ),
    None => protected,
  };
  let router = if cfg!(debug_assertions) {
    OpenApiRouter::with_openapi(crate::openapi::ApiDoc::openapi())
  } else {
    OpenApiRouter::new()
  };

  router.merge(protected).fallback(fallback)
}

/// Composed OpenAPI-aware router (used for the OpenAPI document only).
pub fn openapi_router() -> OpenApiRouter<AppState> {
  compose_openapi_router(None)
}

/// Axum router (no Vercel-specific layers).
pub fn router(state: AppState) -> Router {
  let limiter = RateLimiter::new(state.config.limits.clone());
  // Streaming SSE routes (chat turns + live file indexing events) — kept out
  // of OpenAPI so the TS client never mistypes event streams; same Clerk
  // protection as the rest.
  let stream = crate::routes::chat::stream_router(state.clone())
    .merge(crate::routes::files::stream_router(state.clone()))
    .route_layer(from_fn_with_state(limiter.clone(), rate_limit::enforce))
    .route_layer(ClerkLayer::new(
      MemoryCacheJwksProvider::new(state.clerk.clone()),
      None,
      false,
    ));
  let base: Router = compose_openapi_router(Some((&state.clerk, &limiter)))
    .with_state(state)
    .into();
  let app = base.merge(stream);
  // Built with SERVE_STATIC=true: also serve the static frontend (see build.rs).
  #[cfg(serve_static)]
  let app = crate::static_files::attach(app);
  app
}
