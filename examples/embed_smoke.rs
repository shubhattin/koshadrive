//! Smoke-test the embedding path end to end (one tiny request).
//!
//! ```bash
//! cargo run --example embed_smoke
//! ```
//!
//! Reads `OPENROUTER_API_KEY` / `EMBEDDING_MODEL` from the environment
//! (`.env.local` supported). Prints the returned vector dimensions.

use koshadrive::utils::embeddings::embed_query;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
  let _ = dotenvy::dotenv();
  let _ = dotenvy::from_filename(".env.local");

  let api_key = std::env::var("OPENROUTER_API_KEY")
    .map_err(|_| "OPENROUTER_API_KEY must be set: missing environment variable".to_string())?;
  let model = std::env::var("EMBEDDING_MODEL")
    .unwrap_or_else(|_| "openai/text-embedding-3-large".to_string());

  println!("model: {model}");
  let vec = embed_query(&api_key, &model, "hello world")
    .await
    .map_err(|e| format!("smoke failed: {e}"))?;
  println!(
    "ok: got {} dims, first 4 = {:?}",
    vec.len(),
    &vec[..4.min(vec.len())]
  );
  if vec.len() != koshadrive::entities::file_chunks::EMBEDDING_DIMENSIONS as usize {
    return Err(
      format!(
        "dimension mismatch: expected {}, got {}",
        koshadrive::entities::file_chunks::EMBEDDING_DIMENSIONS,
        vec.len()
      )
      .into(),
    );
  }
  Ok(())
}
