use sea_orm::{ConnectOptions, Database, DatabaseConnection, DbErr, RuntimeErr};
use std::env;
use std::time::Duration;

pub type DbPool = DatabaseConnection;

/// Default pool size (`DB_MAX_CONNECTIONS` overrides). Matches sqlx's
/// default, made explicit so ingest fan-out has a known ceiling.
const DEFAULT_MAX_CONNECTIONS: u32 = 10;

/// Connect to Postgres (Rustls-backed when using `postgresql://…` URLs, e.g. Neon).
///
/// Pool tuning: explicit size, short connect timeout (a cold Neon compute
/// wakes in well under this), bounded acquire wait so a saturated pool
/// surfaces as an error instead of an indefinite hang, and idle/lifetime
/// limits so long-lived Vercel instances recycle connections that a
/// proxy may have silently dropped.
pub async fn connect(database_url: &str) -> Result<DbPool, DbErr> {
  let max_connections = env::var("DB_MAX_CONNECTIONS")
    .ok()
    .and_then(|v| v.trim().parse::<u32>().ok())
    .filter(|n| *n > 0)
    .unwrap_or(DEFAULT_MAX_CONNECTIONS);
  let mut opts = ConnectOptions::new(database_url);
  opts
    .max_connections(max_connections)
    .min_connections(0)
    .connect_timeout(Duration::from_secs(15))
    .acquire_timeout(Duration::from_secs(30))
    .idle_timeout(Duration::from_secs(240))
    .max_lifetime(Duration::from_secs(30 * 60))
    .sqlx_logging(false);
  if let Some(schema) = env::var("DATABASE_SCHEMA")
    .ok()
    .filter(|s| !s.trim().is_empty())
  {
    opts.set_schema_search_path(schema);
  }
  Database::connect(opts).await
}

/// Whether a database error is worth retrying (connection-level trouble),
/// as opposed to a query / constraint / type error that will fail again.
pub fn is_transient_db_err(err: &DbErr) -> bool {
  match err {
    DbErr::ConnectionAcquire(_) | DbErr::Conn(_) => true,
    DbErr::Exec(RuntimeErr::SqlxError(e)) | DbErr::Query(RuntimeErr::SqlxError(e)) => {
      is_transient_sqlx_err(e)
    }
    _ => false,
  }
}

/// Connection-level sqlx failures (I/O, TLS, pool exhaustion, protocol
/// desync, server shutting down / restarting).
pub fn is_transient_sqlx_err(err: &sea_orm::sqlx::Error) -> bool {
  use sea_orm::sqlx::Error as E;
  match err {
    E::Io(_) | E::Tls(_) | E::PoolTimedOut | E::Protocol(_) | E::WorkerCrashed => true,
    E::Database(db) => matches!(
      db.code().as_deref(),
      // admin_shutdown, crash_shutdown, cannot_connect_now,
      // serialization_failure, deadlock_detected
      Some("57P01" | "57P02" | "57P03" | "40001" | "40P01")
    ),
    _ => false,
  }
}
