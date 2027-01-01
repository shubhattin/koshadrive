//! Does your storage refuse uploads of the wrong size? Run this before turning
//! on `SIGN_UPLOAD_SIZE=true`.
//!
//! ```bash
//! cargo run --example presign_size_check
//! ```
//!
//! Writes one 64-byte object under `_presign_size_check/` in `S3_BUCKET`
//! through a signed URL, tries a larger body on the same URL, then deletes it.

use koshadrive::utils::s3;

const SIZE: usize = 64;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
  let _ = dotenvy::dotenv();
  let _ = dotenvy::from_filename(".env.local");
  let var = |names: &[&str]| {
    names
      .iter()
      .find_map(|n| std::env::var(n).ok().filter(|v| !v.trim().is_empty()))
      .ok_or_else(|| format!("{} must be set", names.join(" or ")))
  };
  let bucket = var(&["S3_BUCKET"])?;
  let client = s3::create_client(
    &var(&["S3_ENDPOINT_URL"])?,
    &var(&["AWS_REGION", "S3_REGION"]).unwrap_or_else(|_| "auto".into()),
    &var(&["AWS_ACCESS_KEY_ID", "S3_ACCESS_KEY_ID"])?,
    &var(&["AWS_SECRET_ACCESS_KEY", "S3_SECRET_ACCESS_KEY"])?,
  )
  .await;

  let key = format!("_presign_size_check/{}", koshadrive::utils::id::new_id());
  let url = s3::presign_put(&client, &bucket, &key, Some(SIZE as i64), 300).await?;
  let http = reqwest::Client::new();
  let put = |len: usize| {
    http
      .put(&url)
      .header("content-type", "text/plain")
      .body(vec![b'x'; len])
      .send()
  };
  let right = put(SIZE).await?.status();
  let wrong = put(SIZE * 2).await?.status();
  client
    .delete_object()
    .bucket(&bucket)
    .key(&key)
    .send()
    .await?;

  println!("declared size:  HTTP {right}");
  println!("twice the size: HTTP {wrong}");
  if right.is_success() && !wrong.is_success() {
    println!("OK: set SIGN_UPLOAD_SIZE=true");
    Ok(())
  } else if right.is_success() {
    Err("storage ignores the signed size; leave SIGN_UPLOAD_SIZE off".into())
  } else {
    Err("signed-size uploads fail on this storage; leave SIGN_UPLOAD_SIZE off".into())
  }
}
