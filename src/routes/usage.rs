//! `GET /api/usage` — what the signed-in user has used, and their limits.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::auth::{AuthUser, ErrorBody, error_response};
use crate::state::AppState;
use crate::utils::limits::Metric;
use crate::utils::usage::{self, UsageError};

/// One metered feature.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct UsageMeterDto {
  /// `chat_messages`, `chat_tokens`, `web_searches`, `python_runs`,
  /// `index_pages`, `searches` or `voice_clips`.
  pub metric: String,
  pub used: i64,
  /// `null` when unlimited.
  pub limit: Option<i64>,
  /// `day` or `month` (UTC).
  pub window: String,
  /// RFC 3339 time the counter starts over.
  pub resets_at: String,
}

/// `GET /api/usage` response.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct UsageDto {
  pub storage_used: i64,
  /// Bytes; `null` when unlimited.
  pub storage_limit: Option<i64>,
  /// Largest single file, in bytes.
  pub max_file_bytes: u64,
  pub meters: Vec<UsageMeterDto>,
  /// AI is paused for everyone until midnight UTC (server budget spent).
  pub ai_paused: bool,
}

pub fn openapi_router() -> OpenApiRouter<AppState> {
  OpenApiRouter::new().routes(routes!(get_usage))
}

/// Current usage and limits of the signed-in user.
#[utoipa::path(
    get,
    path = "/api/usage",
    operation_id = "usage.get",
    tag = "usage",
    security(("session" = [])),
    responses(
        (status = 200, description = "Usage and limits", body = UsageDto),
        (status = 401, description = "Not authenticated", body = ErrorBody),
    )
)]
pub async fn get_usage(State(state): State<AppState>, auth: AuthUser) -> Response {
  let user_id = auth.user_id();
  let limits = &state.config.limits;
  let (storage, counters, budget) = tokio::join!(
    usage::storage_used(&state.db, user_id),
    usage::current(&state.db, user_id),
    usage::require_ai_budget(&state),
  );
  let (storage_used, counters) = match (storage, counters) {
    (Ok(s), Ok(c)) => (s, c),
    (Err(e), _) | (_, Err(e)) => {
      eprintln!("reading usage failed: {e}");
      return error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error");
    }
  };
  let now = Utc::now();
  let meters = Metric::VISIBLE
    .iter()
    .map(|&metric| UsageMeterDto {
      metric: metric.key().to_string(),
      used: counters.get(metric.key()).copied().unwrap_or(0),
      limit: limits.for_user(user_id, metric),
      window: metric.window().as_str().to_string(),
      resets_at: metric.window().resets_at(now).to_rfc3339(),
    })
    .collect();
  Json(UsageDto {
    storage_used,
    storage_limit: limits.storage_for(user_id),
    max_file_bytes: state.config.max_upload_bytes,
    meters,
    ai_paused: matches!(budget, Err(UsageError::AiPaused)),
  })
  .into_response()
}
