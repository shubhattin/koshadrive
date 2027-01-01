use tower::ServiceBuilder;
use vercel_runtime::Error;
use vercel_runtime::axum::VercelLayer;

fn io_error(msg: impl Into<String>) -> Error {
  Box::new(std::io::Error::other(msg.into()))
}

#[tokio::main]
async fn main() -> Result<(), Error> {
  let _ = dotenvy::dotenv();
  let _ = dotenvy::from_filename(".env.local");

  let database_url =
    std::env::var("PG_DATABASE_URL").map_err(|_| io_error("PG_DATABASE_URL must be set"))?;
  let db = koshadrive::utils::db::connect(&database_url)
    .await
    .map_err(|e| io_error(format!("failed to connect to database: {e}")))?;

  let state = koshadrive::app::build_state(db).await.map_err(io_error)?;
  let router = koshadrive::app::router(state);

  let app = ServiceBuilder::new()
    .layer(VercelLayer::new())
    .service(router);
  vercel_runtime::run(app).await
}
