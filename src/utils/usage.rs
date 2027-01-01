//! Atomic usage counters in Postgres.
//!
//! Counters live in the database, not in memory, so limits hold across
//! restarts and across several server instances. A limited action calls
//! [`try_consume`] *before* doing the work; the check and the increment are one
//! statement, so parallel requests cannot slip past the limit. Work that fails
//! through no fault of the user gives the charge back with [`refund`].
//!
//! Model tokens are only known afterwards, so they are added with
//! [`add_tokens`] and checked before the next request. One reply can therefore
//! overshoot the token limit, but only by that reply.

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use sea_orm::{
  ColumnTrait, ConnectionTrait, DbBackend, DbErr, EntityTrait, QueryFilter, Statement,
};

use crate::auth::{ErrorBody, error_response};
use crate::entities::usage_counters;
use crate::state::AppState;
use crate::utils::db::DbPool;
use crate::utils::limits::{Limits, Metric, Window};

/// `userId` of the server-wide total.
const EVERYONE: &str = "*";
const GLOBAL_TOKENS: &str = "ai_tokens";

/// Paid extras that are not billed in tokens, as rough token equivalents for
/// the server-wide budget.
pub const WEB_SEARCH_TOKENS: i64 = 50_000;
pub const PYTHON_TOKENS: i64 = 150_000;
pub const VOICE_CLIP_TOKENS: i64 = 20_000;

/// Counters older than this are of no use to anyone.
const KEEP_DAYS: i64 = 62;

/// A successful [`try_consume`]; pass it to [`refund`] to undo it. Remembers
/// its period, so a refund after midnight still hits the right day.
#[derive(Debug)]
pub struct Charge {
  user_id: String,
  metric: Metric,
  period: String,
  amount: i64,
}

#[derive(Debug)]
pub enum UsageError {
  Exceeded {
    metric: Metric,
    limit: i64,
    resets_at: DateTime<Utc>,
  },
  /// The server-wide AI budget for today is spent.
  AiPaused,
  Db(DbErr),
}

impl From<DbErr> for UsageError {
  fn from(e: DbErr) -> Self {
    UsageError::Db(e)
  }
}

impl std::fmt::Display for UsageError {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      UsageError::Exceeded {
        metric,
        limit,
        resets_at,
      } => f.write_str(&metric.exceeded_message(*limit, *resets_at)),
      UsageError::AiPaused => f.write_str(
        "AI features are paused until midnight UTC: this server has used its AI budget for today.",
      ),
      UsageError::Db(_) => f.write_str("database error"),
    }
  }
}

impl IntoResponse for UsageError {
  fn into_response(self) -> Response {
    let message = self.to_string();
    let (status, resets_at) = match self {
      UsageError::Exceeded { resets_at, .. } => (StatusCode::TOO_MANY_REQUESTS, resets_at),
      UsageError::AiPaused => (
        StatusCode::SERVICE_UNAVAILABLE,
        Window::Day.resets_at(Utc::now()),
      ),
      UsageError::Db(e) => {
        eprintln!("usage counter failed: {e}");
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, message);
      }
    };
    let wait = (resets_at - Utc::now()).num_seconds().max(1);
    let mut res = (status, Json(ErrorBody { error: message })).into_response();
    if let Ok(v) = HeaderValue::from_str(&wait.to_string()) {
      res.headers_mut().insert(header::RETRY_AFTER, v);
    }
    res
  }
}

/// Count `amount` against the user's limit, or refuse without counting.
pub async fn try_consume(
  db: &DbPool,
  limits: &Limits,
  user_id: &str,
  metric: Metric,
  amount: i64,
) -> Result<Charge, UsageError> {
  let now = Utc::now();
  let window = metric.window();
  let charge = Charge {
    user_id: user_id.to_string(),
    metric,
    period: window.period(now),
    amount,
  };
  let Some(limit) = limits.for_user(user_id, metric) else {
    add(db, user_id, metric.key(), &charge.period, amount).await?;
    return Ok(charge);
  };
  let exceeded = UsageError::Exceeded {
    metric,
    limit,
    resets_at: window.resets_at(now),
  };
  // A fresh row is inserted without the `WHERE`, so check that case here.
  if amount > limit {
    return Err(exceeded);
  }
  let row = db
    .query_one_raw(Statement::from_sql_and_values(
      DbBackend::Postgres,
      r#"INSERT INTO "usage_counters" AS u ("userId", "metric", "period", "used")
         VALUES ($1, $2, $3, $4)
         ON CONFLICT ("userId", "metric", "period") DO UPDATE
           SET "used" = u."used" + EXCLUDED."used", "updatedAt" = now()
           WHERE u."used" + EXCLUDED."used" <= $5
         RETURNING "used""#,
      [
        user_id.into(),
        metric.key().into(),
        charge.period.clone().into(),
        amount.into(),
        limit.into(),
      ],
    ))
    .await?;
  match row {
    Some(_) => Ok(charge),
    None => Err(exceeded),
  }
}

/// Give back (part of) a charge. Best-effort: a failure only costs the user
/// that one use, so it is logged and dropped.
pub async fn refund(db: &DbPool, charge: &Charge, amount: i64) {
  let amount = amount.min(charge.amount);
  if amount <= 0 {
    return;
  }
  let res = db
    .execute_raw(Statement::from_sql_and_values(
      DbBackend::Postgres,
      r#"UPDATE "usage_counters"
         SET "used" = GREATEST("used" - $4, 0), "updatedAt" = now()
         WHERE "userId" = $1 AND "metric" = $2 AND "period" = $3"#,
      [
        charge.user_id.clone().into(),
        charge.metric.key().into(),
        charge.period.clone().into(),
        amount.into(),
      ],
    ))
    .await;
  if let Err(e) = res {
    eprintln!("usage refund failed: {e}");
  }
}

impl Charge {
  pub fn amount(&self) -> i64 {
    self.amount
  }
}

async fn add(
  db: &DbPool,
  user_id: &str,
  metric: &str,
  period: &str,
  amount: i64,
) -> Result<(), DbErr> {
  db.execute_raw(Statement::from_sql_and_values(
    DbBackend::Postgres,
    r#"INSERT INTO "usage_counters" AS u ("userId", "metric", "period", "used")
       VALUES ($1, $2, $3, $4)
       ON CONFLICT ("userId", "metric", "period") DO UPDATE
         SET "used" = u."used" + EXCLUDED."used", "updatedAt" = now()"#,
    [user_id.into(), metric.into(), period.into(), amount.into()],
  ))
  .await
  .map(|_| ())
}

/// Count one use without checking the limit (checked when the reply started).
pub async fn record(db: &DbPool, user_id: &str, metric: Metric) {
  let period = metric.window().period(Utc::now());
  if let Err(e) = add(db, user_id, metric.key(), &period, 1).await {
    eprintln!("usage count failed for {}: {e}", metric.key());
  }
}

/// Count model tokens against the user's chat budget and the server total.
pub async fn add_chat_tokens(db: &DbPool, user_id: &str, tokens: i64) {
  if tokens <= 0 {
    return;
  }
  let day = Window::Day.period(Utc::now());
  if let Err(e) = add(db, user_id, Metric::ChatTokens.key(), &day, tokens).await {
    eprintln!("token count failed: {e}");
  }
  add_global_tokens(db, tokens).await;
}

/// Count tokens against the server total only (OCR, paid extras).
pub async fn add_global_tokens(db: &DbPool, tokens: i64) {
  if tokens <= 0 {
    return;
  }
  let day = Window::Day.period(Utc::now());
  if let Err(e) = add(db, EVERYONE, GLOBAL_TOKENS, &day, tokens).await {
    eprintln!("global token count failed: {e}");
  }
}

async fn read(db: &DbPool, user_id: &str, metric: &str, period: &str) -> Result<i64, DbErr> {
  let row = usage_counters::Entity::find_by_id((
    user_id.to_string(),
    metric.to_string(),
    period.to_string(),
  ))
  .one(db)
  .await?;
  Ok(row.map_or(0, |r| r.used))
}

/// Whether the user has any of `metric` left. Counts nothing.
pub async fn require_left(
  db: &DbPool,
  limits: &Limits,
  user_id: &str,
  metric: Metric,
) -> Result<(), UsageError> {
  let Some(limit) = limits.for_user(user_id, metric) else {
    return Ok(());
  };
  let now = Utc::now();
  let window = metric.window();
  if read(db, user_id, metric.key(), &window.period(now)).await? < limit {
    return Ok(());
  }
  Err(UsageError::Exceeded {
    metric,
    limit,
    resets_at: window.resets_at(now),
  })
}

/// Refuse AI work once the server-wide daily budget is spent.
pub async fn require_ai_budget(state: &AppState) -> Result<(), UsageError> {
  let Some(limit) = state.config.limits.global_ai_tokens else {
    return Ok(());
  };
  let day = Window::Day.period(Utc::now());
  if read(&state.db, EVERYONE, GLOBAL_TOKENS, &day).await? < limit {
    Ok(())
  } else {
    Err(UsageError::AiPaused)
  }
}

/// Every counter of this user in the current day and month, by metric key.
pub async fn current(
  db: &DbPool,
  user_id: &str,
) -> Result<std::collections::HashMap<String, i64>, DbErr> {
  let now = Utc::now();
  let rows = usage_counters::Entity::find()
    .filter(usage_counters::Column::UserId.eq(user_id))
    .filter(
      usage_counters::Column::Period.is_in([Window::Day.period(now), Window::Month.period(now)]),
    )
    .all(db)
    .await?;
  Ok(rows.into_iter().map(|r| (r.metric, r.used)).collect())
}

/// Bytes the user's files take, unfinished uploads included.
pub async fn storage_used<C: ConnectionTrait>(db: &C, user_id: &str) -> Result<i64, DbErr> {
  // `SUM(bigint)` is numeric in Postgres; cast it back.
  let row = db
    .query_one_raw(Statement::from_sql_and_values(
      DbBackend::Postgres,
      r#"SELECT COALESCE(SUM("size"), 0)::bigint AS "total" FROM "files" WHERE "userId" = $1"#,
      [user_id.into()],
    ))
    .await?;
  row.map_or(Ok(0), |r| r.try_get("", "total"))
}

/// Delete counters nobody reads any more.
pub async fn prune(db: &DbPool) -> Result<u64, DbErr> {
  let cutoff = Utc::now() - chrono::Duration::days(KEEP_DAYS);
  usage_counters::Entity::delete_many()
    .filter(usage_counters::Column::UpdatedAt.lt(cutoff))
    .exec(db)
    .await
    .map(|r| r.rows_affected)
}

/// Total tokens reported by a Responses API `usage` object.
pub fn response_tokens(usage: Option<&serde_json::Value>) -> i64 {
  let Some(usage) = usage else { return 0 };
  let get = |key: &str| usage.get(key).and_then(|v| v.as_i64()).unwrap_or(0);
  match get("total_tokens") {
    0 => get("input_tokens") + get("output_tokens"),
    total => total,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn tokens_from_usage() {
    let v = serde_json::json!({ "input_tokens": 120, "output_tokens": 30, "total_tokens": 150 });
    assert_eq!(response_tokens(Some(&v)), 150);
    let v = serde_json::json!({ "input_tokens": 120, "output_tokens": 30 });
    assert_eq!(response_tokens(Some(&v)), 150);
    assert_eq!(response_tokens(None), 0);
    assert_eq!(response_tokens(Some(&serde_json::Value::Null)), 0);
  }

  #[test]
  fn exceeded_is_a_429_with_retry_after() {
    let res = UsageError::Exceeded {
      metric: Metric::ChatMessages,
      limit: 20,
      resets_at: Utc::now() + chrono::Duration::seconds(90),
    }
    .into_response();
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    let wait: i64 = res.headers()[header::RETRY_AFTER]
      .to_str()
      .unwrap()
      .parse()
      .unwrap();
    assert!((85..=90).contains(&wait), "{wait}");
  }
}
