//! R2 object-storage client (S3-compatible) + presigned URL helpers.
//!
//! R2 sits behind the S3 API: custom endpoint (`S3_ENDPOINT_URL`), region
//! `"auto"`, standard key/secret credentials, path-style addressing.

use aws_config::{BehaviorVersion, Region};
use aws_sdk_s3::config::Credentials;
use aws_sdk_s3::presigning::PresigningConfig;
use std::time::Duration;

pub type S3Client = aws_sdk_s3::Client;

/// Build the S3 client pointed at R2.
pub async fn create_client(
  endpoint: &str,
  region: &str,
  access_key: &str,
  secret_key: &str,
) -> S3Client {
  let sdk = aws_config::defaults(BehaviorVersion::latest())
    .region(Region::new(region.to_string()))
    .credentials_provider(Credentials::new(
      access_key.to_string(),
      secret_key.to_string(),
      None,
      None,
      "env",
    ))
    .endpoint_url(endpoint.to_string())
    .load()
    .await;
  let conf = aws_sdk_s3::config::Builder::from(&sdk)
    .force_path_style(true)
    .build();
  S3Client::from_conf(conf)
}

/// Presigned `PUT` URL for a direct browser → R2 upload.
///
/// By default signs **nothing but the key** (host-only contract): signing
/// `content-type` / `content-length` forces the browser to reproduce those
/// bytes exactly, and any drift (encoding, preflight, client normalization)
/// fails the whole upload with `403 SignatureDoesNotMatch` — which R2 serves
/// *without* CORS headers, so browsers misreport it as a CORS error.
/// Size is then enforced server-side: `complete` re-reads it with `HeadObject`
/// and deletes anything that differs from the declared size.
///
/// `signed_size` (`SIGN_UPLOAD_SIZE=true`) also signs the byte count, so
/// storage itself refuses a body of any other size. Run
/// `cargo run --example presign_size_check` against the bucket before enabling.
pub async fn presign_put(
  client: &S3Client,
  bucket: &str,
  key: &str,
  signed_size: Option<i64>,
  expiry_secs: u64,
) -> Result<String, String> {
  let cfg = PresigningConfig::expires_in(Duration::from_secs(expiry_secs))
    .map_err(|e| format!("invalid presign expiry: {e}"))?;
  client
    .put_object()
    .bucket(bucket)
    .key(key)
    .set_content_length(signed_size)
    .presigned(cfg)
    .await
    .map(|req| req.uri().to_string())
    .map_err(|e| format!("failed to presign upload URL: {e}"))
}

/// Presigned `GET` URL for in-app preview / embeds (served inline).
pub async fn presign_get(
  client: &S3Client,
  bucket: &str,
  key: &str,
  expiry_secs: u64,
) -> Result<String, String> {
  presign_get_with(client, bucket, key, expiry_secs, None).await
}

/// Presigned `GET` URL that makes the browser **save** the object as
/// `file_name` instead of opening it (`response-content-disposition:
/// attachment`, honoured by R2/S3 on presigned GETs).
pub async fn presign_download(
  client: &S3Client,
  bucket: &str,
  key: &str,
  expiry_secs: u64,
  file_name: &str,
) -> Result<String, String> {
  let disposition = attachment_disposition(file_name);
  presign_get_with(client, bucket, key, expiry_secs, Some(disposition)).await
}

async fn presign_get_with(
  client: &S3Client,
  bucket: &str,
  key: &str,
  expiry_secs: u64,
  content_disposition: Option<String>,
) -> Result<String, String> {
  let cfg = PresigningConfig::expires_in(Duration::from_secs(expiry_secs))
    .map_err(|e| format!("invalid presign expiry: {e}"))?;
  client
    .get_object()
    .bucket(bucket)
    .key(key)
    .set_response_content_disposition(content_disposition)
    .presigned(cfg)
    .await
    .map(|req| req.uri().to_string())
    .map_err(|e| format!("failed to presign download URL: {e}"))
}

/// Upload a small in-memory object (e.g. a chat figure).
pub async fn put_bytes(
  client: &S3Client,
  bucket: &str,
  key: &str,
  bytes: Vec<u8>,
  content_type: &str,
) -> Result<(), String> {
  client
    .put_object()
    .bucket(bucket)
    .key(key)
    .content_type(content_type)
    .body(aws_sdk_s3::primitives::ByteStream::from(bytes))
    .send()
    .await
    .map(|_| ())
    .map_err(|e| format!("failed to upload object: {e}"))
}

/// Delete every object under `prefix` (paged list + batch delete).
pub async fn delete_prefix(client: &S3Client, bucket: &str, prefix: &str) -> Result<(), String> {
  use aws_sdk_s3::types::{Delete, ObjectIdentifier};
  let mut token: Option<String> = None;
  loop {
    let page = client
      .list_objects_v2()
      .bucket(bucket)
      .prefix(prefix)
      .set_continuation_token(token.take())
      .send()
      .await
      .map_err(|e| format!("failed to list objects: {e}"))?;
    let ids: Vec<ObjectIdentifier> = page
      .contents()
      .iter()
      .filter_map(|o| o.key())
      .filter_map(|k| ObjectIdentifier::builder().key(k).build().ok())
      .collect();
    if !ids.is_empty() {
      let delete = Delete::builder()
        .set_objects(Some(ids))
        .quiet(true)
        .build()
        .map_err(|e| format!("failed to build delete: {e}"))?;
      client
        .delete_objects()
        .bucket(bucket)
        .delete(delete)
        .send()
        .await
        .map_err(|e| format!("failed to delete objects: {e}"))?;
    }
    match page.next_continuation_token() {
      Some(next) if page.is_truncated() == Some(true) => token = Some(next.to_string()),
      _ => return Ok(()),
    }
  }
}

/// `attachment; filename="<ascii fallback>"; filename*=UTF-8''<percent-encoded>`
/// (RFC 6266): the ASCII name for old clients, the exact UTF-8 name for the rest.
pub fn attachment_disposition(file_name: &str) -> String {
  let ascii: String = file_name
    .chars()
    .map(|c| {
      if c == ' ' || (c.is_ascii_graphic() && c != '"' && c != '\\') {
        c
      } else {
        '_'
      }
    })
    .collect();
  let ascii = if ascii.trim().is_empty() {
    "file".to_string()
  } else {
    ascii
  };
  let mut encoded = String::new();
  for b in file_name.bytes() {
    if b.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&b) {
      encoded.push(b as char);
    } else {
      encoded.push_str(&format!("%{b:02X}"));
    }
  }
  format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

#[cfg(test)]
mod disposition_tests {
  use super::attachment_disposition;

  #[test]
  fn ascii_and_utf8_names() {
    assert_eq!(
      attachment_disposition("report 1.pdf"),
      "attachment; filename=\"report 1.pdf\"; filename*=UTF-8''report%201.pdf"
    );
    assert_eq!(
      attachment_disposition("नमस्ते \"x\".txt"),
      "attachment; filename=\"______ _x_.txt\"; filename*=UTF-8''%E0%A4%A8%E0%A4%AE%E0%A4%B8%E0%A5%8D%E0%A4%A4%E0%A5%87%20%22x%22.txt"
    );
  }
}
