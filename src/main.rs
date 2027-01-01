use std::env;
use tokio::net::TcpListener;

type DynError = Box<dyn std::error::Error + Send + Sync>;

const PORT: u16 = 5778;

#[tokio::main]
async fn main() -> Result<(), DynError> {
  let _ = dotenvy::dotenv();
  let _ = dotenvy::from_filename(".env.local");

  let database_url = env::var("PG_DATABASE_URL")
    .map_err(|_| "PG_DATABASE_URL must be set: missing environment variable")?;
  let db = koshadrive::utils::db::connect(&database_url)
    .await
    .map_err(|e| format!("failed to connect to database: {e}"))?;

  let state = koshadrive::app::build_state(db).await?;
  // Housekeeping: unconfirmed uploads and usage counters nobody reads any more.
  let sweep = state.clone();
  tokio::spawn(async move {
    let mut hourly = tokio::time::interval(std::time::Duration::from_secs(60 * 60));
    loop {
      hourly.tick().await;
      koshadrive::routes::files::remove_abandoned_uploads(&sweep, None).await;
      if let Err(e) = koshadrive::utils::usage::prune(&sweep.db).await {
        eprintln!("pruning usage counters failed: {e}");
      }
    }
  });
  let app = koshadrive::app::router(state);

  let host = env::var("LISTEN_ADDR").unwrap_or_else(|_| "0.0.0.0".into());
  let port = env::var("PORT").unwrap_or_else(|_| PORT.to_string());
  let addr = format!("{host}:{port}");
  let listener = TcpListener::bind(&addr).await?;
  eprintln!("listening on http://{}", listener.local_addr()?);

  axum::serve(listener, app).await?;
  Ok(())
}
