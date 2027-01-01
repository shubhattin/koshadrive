//! File endpoints: presigned upload → complete → list/detail/download/delete.
//!
//! Uploads go **browser → R2 directly** via presigned `PUT` (15 min expiry);
//! `complete` verifies the object with `HeadObject`, then fires the
//! background ingest (`tokio::spawn`, never blocks the response).
//! Downloads + in-app previews use presigned `GET` (30 min expiry).

use std::collections::HashMap;
use std::convert::Infallible;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures::{StreamExt, stream};
use sea_orm::sea_query::extension::postgres::PgExpr;
use sea_orm::{
  ActiveModelTrait, ColumnTrait, ConnectionTrait, DbBackend, DbErr, EntityTrait, FromQueryResult,
  QueryFilter, QueryOrder, QuerySelect, Set, Statement, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::auth::{AuthUser, ErrorBody, error_response};
use crate::entities::{file_chunks, files, folders};
use crate::state::{AppState, DriveEvent};
use crate::utils::usage;

/// Presigned upload URL lifetime: 15 min (enough to start the PUT).
pub const UPLOAD_PRESIGN_SECS: u64 = 900;
/// Presigned download/preview URL lifetime: 30 min.
pub const DOWNLOAD_PRESIGN_SECS: u64 = 1800;
/// An upload still unconfirmed after this long is abandoned (its URL expired
/// long ago): its row and bytes are removed so they stop taking up space.
const ABANDONED_AFTER_HOURS: i64 = 2;

/// File row for API responses (timestamps as RFC 3339 strings).
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct FileDto {
  pub id: String,
  pub name: String,
  pub mime_type: String,
  pub size: i64,
  pub folder_id: Option<String>,
  pub indexing_status: String,
  pub indexing_error: Option<String>,
  /// Opaque per-run ingest debug JSON (`debugInfo` column, `{}` when no run yet).
  pub debug_info: serde_json::Value,
  /// R2 object key (`{user_id}/{file_id}/{name}`); owner-scoped debug aid.
  pub s3_key: String,
  /// Embedding model of the stored chunk vectors, if any chunks have one.
  pub embedding_model: Option<String>,
  pub chunk_count: i64,
  pub created_at: String,
  pub updated_at: String,
}

/// `POST /api/files/presign` body.
#[derive(Debug, Deserialize, ToSchema)]
pub struct PresignUploadBody {
  /// 1–255 chars (trimmed).
  pub name: String,
  /// MIME type, e.g. `application/pdf` (1–100 chars).
  pub mime_type: String,
  /// Declared bytes; must be 1..=`MAX_UPLOAD_BYTES`.
  pub size: i64,
  /// Destination folder; omitted → root.
  pub folder_id: Option<String>,
}

/// `POST /api/files/presign` response.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PresignUploadResponse {
  pub file: FileDto,
  /// Presigned R2 `PUT` URL (PUT the file bytes to it; no header contract —
  /// size and type are verified server-side at `complete`).
  pub upload_url: String,
  /// URL lifetime in seconds.
  pub expires_in: u64,
}

/// `PATCH /api/files/:id/move` body.
#[derive(Debug, Deserialize, ToSchema)]
pub struct MoveFileBody {
  /// New folder id; `null` (or omitted) moves the file to the drive root.
  /// Empty string is treated as root.
  pub folder_id: Option<String>,
}

/// `PATCH /api/files/:id` body.
#[derive(Debug, Deserialize, ToSchema)]
pub struct RenameFileBody {
  /// New display name, 1–255 chars (trimmed), no control characters.
  pub name: String,
}

/// Validate a new name for a file currently called `current` with MIME type
/// `mime_type`.
///
/// Only the display name changes, so any characters a name can show are
/// fine. One guard: the name's extension is the fallback that decides how a
/// file is read when its stored MIME type is generic, and retry / reindex
/// classify again from the current name. A rename that would change that
/// (e.g. `scan.pdf` → `scan.txt` on an `application/octet-stream` upload) is
/// refused rather than silently breaking the next reindex.
fn valid_file_name(mime_type: &str, current: &str, raw: &str) -> Result<String, String> {
  let name = raw.trim().to_string();
  if name.is_empty() || name.chars().count() > 255 {
    return Err("name must be 1-255 characters".to_string());
  }
  if name.chars().any(char::is_control) {
    return Err("name must not contain control characters".to_string());
  }
  let before = crate::utils::ingest::classify(mime_type, current);
  let after = crate::utils::ingest::classify(mime_type, &name);
  if before != after {
    let ext = current
      .rsplit_once('.')
      .map(|(_, e)| format!(".{e}"))
      .unwrap_or_default();
    return Err(if ext.is_empty() {
      "this name would change how the file is read; keep it without an extension".to_string()
    } else {
      format!("keep the {ext} extension: changing it would change how the file is read")
    });
  }
  Ok(name)
}

/// `GET /api/files` query.
#[derive(Debug, Deserialize, IntoParams)]
pub struct ListFilesQuery {
  /// Folder id; omitted (or empty) → root files.
  pub folder_id: Option<String>,
  /// Page size (default 50, max 100).
  pub limit: Option<u64>,
  /// Rows to skip (default 0).
  pub offset: Option<u64>,
  /// Case-insensitive name search across the whole library.
  /// When set, `folder_id` is ignored.
  pub q: Option<String>,
}

fn ilike_contains(q: &str) -> String {
  let mut out = String::from('%');
  for c in q.chars() {
    if matches!(c, '\\' | '%' | '_') {
      out.push('\\');
    }
    out.push(c);
  }
  out.push('%');
  out
}

/// `GET /api/files/:id/download` response.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DownloadResponse {
  /// Presigned R2 `GET` URL; the response is `Content-Disposition: attachment`.
  pub download_url: String,
  /// URL lifetime in seconds (30 min).
  pub expires_in: u64,
  pub name: String,
  pub mime_type: String,
  pub size: i64,
}

/// `GET /api/files/status` query.
#[derive(Debug, Deserialize, IntoParams)]
pub struct FileStatusQuery {
  /// Comma-separated file IDs to inspect (max 100).
  pub ids: String,
}

/// Lightweight status item returned by `GET /api/files/status` (omits
/// `debug_info` JSON and `file_chunks` counts).
#[derive(Debug, Serialize, Deserialize, ToSchema, FromQueryResult)]
pub struct FileStatusItem {
  pub id: String,
  pub indexing_status: String,
  pub indexing_error: Option<String>,
}

/// File routes with OpenAPI path registration.
pub fn openapi_router() -> OpenApiRouter<AppState> {
  OpenApiRouter::new()
    .routes(routes!(presign_upload))
    .routes(routes!(complete_upload))
    .routes(routes!(list_files))
    .routes(routes!(get_file_statuses))
    .routes(routes!(get_file))
    .routes(routes!(get_file_bytes))
    .routes(routes!(download_file))
    .routes(routes!(rename_file))
    .routes(routes!(move_file))
    .routes(routes!(delete_file))
    .routes(routes!(retry_indexing))
    .routes(routes!(reindex_file))
}

/// Live file-indexing SSE stream (kept out of OpenAPI like `chat::stream_router`).
pub fn stream_router(state: AppState) -> axum::Router {
  axum::Router::new()
    .route("/api/files/events", axum::routing::get(file_events_sse))
    .with_state(state)
}

/// `GET /api/files/events` — Server-Sent Events stream of live indexing status
/// & stage updates for the authenticated user (single-instance hosts only).
async fn file_events_sse(State(state): State<AppState>, auth: AuthUser) -> Response {
  if crate::utils::background::on_vercel() {
    return error_response(
      StatusCode::NOT_IMPLEMENTED,
      "SSE file events are only enabled on single-instance hosts",
    );
  }
  let user_id = auth.user_id().to_string();
  let rx = state.file_events.subscribe();

  let event_stream = stream::unfold((rx, user_id), |(mut rx, user_id)| async move {
    loop {
      match rx.recv().await {
        Ok(ev) if ev.user_id() == user_id => {
          let sse_ev = match ev {
            DriveEvent::FileStatus { payload, .. } => Event::default()
              .event("file-status")
              .json_data(&payload)
              .unwrap_or_else(|_| Event::default().event("resync").data("{}")),
            DriveEvent::DriveChanged { payload, .. } => Event::default()
              .event("drive-changed")
              .json_data(&payload)
              .unwrap_or_else(|_| Event::default().event("resync").data("{}")),
          };
          return Some((Ok::<Event, Infallible>(sse_ev), (rx, user_id)));
        }
        Ok(_) => continue,
        Err(RecvError::Lagged(_)) => {
          let sse_ev = Event::default().event("resync").data("{}");
          return Some((Ok::<Event, Infallible>(sse_ev), (rx, user_id)));
        }
        Err(RecvError::Closed) => return None,
      }
    }
  });

  let mut res = Sse::new(event_stream)
    .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
    .into_response();
  res.headers_mut().insert(
    axum::http::header::CACHE_CONTROL,
    axum::http::HeaderValue::from_static("no-cache, no-transform"),
  );
  if let Ok(name) = axum::http::HeaderName::from_bytes(b"x-accel-buffering") {
    res
      .headers_mut()
      .insert(name, axum::http::HeaderValue::from_static("no"));
  }
  res
}

#[derive(Debug, FromQueryResult)]
struct ChunkSummary {
  file_id: String,
  chunk_count: i64,
  embedding_model: Option<String>,
}

fn file_to_dto(file: files::Model, chunk_count: i64, embedding_model: Option<String>) -> FileDto {
  FileDto {
    id: file.id,
    name: file.name,
    mime_type: file.mime_type,
    size: file.size,
    folder_id: file.folder_id,
    indexing_status: file.indexing_status,
    indexing_error: file.indexing_error,
    debug_info: file.debug_info,
    s3_key: file.s3_key,
    embedding_model,
    chunk_count,
    created_at: file.created_at.to_rfc3339(),
    updated_at: file.updated_at.to_rfc3339(),
  }
}

async fn to_dtos(db: &crate::utils::db::DbPool, rows: Vec<files::Model>) -> Vec<FileDto> {
  if rows.is_empty() {
    return Vec::new();
  }
  let ids: Vec<String> = rows.iter().map(|f| f.id.clone()).collect();
  let summaries: HashMap<String, (i64, Option<String>)> = file_chunks::Entity::find()
    .filter(file_chunks::Column::FileId.is_in(ids))
    .select_only()
    .column_as(file_chunks::Column::FileId, "file_id")
    .column_as(file_chunks::Column::Id.count(), "chunk_count")
    .column_as(file_chunks::Column::EmbeddingModel.max(), "embedding_model")
    .group_by(file_chunks::Column::FileId)
    .into_model::<ChunkSummary>()
    .all(db)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|s| (s.file_id, (s.chunk_count, s.embedding_model)))
    .collect();

  rows
    .into_iter()
    .map(|file| {
      let (chunk_count, embedding_model) = summaries.get(&file.id).cloned().unwrap_or((0, None));
      file_to_dto(file, chunk_count, embedding_model)
    })
    .collect()
}

async fn to_dto(db: &crate::utils::db::DbPool, file: files::Model) -> FileDto {
  to_dtos(db, vec![file])
    .await
    .into_iter()
    .next()
    .expect("to_dtos preserves length")
}

/// Start indexing for a file that has just been marked `pending`.
///
/// On an always-on host (VPS / Docker / local), spawns in the background so
/// the HTTP call returns immediately. On Vercel (`VERCEL=1`), runs inline
/// inside the active HTTP request so Lambda does not freeze the container
/// between requests (see `vercel.json` `maxDuration: 600`).
async fn dispatch_indexing(state: AppState, updated: files::Model) -> Response {
  let file_id = updated.id.clone();
  let user_id = updated.user_id.clone();
  let queued_at = chrono::Utc::now();
  if crate::utils::background::on_vercel() {
    if let Err(err) = crate::utils::ingest::run_indexing_job(&state, &file_id, queued_at).await {
      eprintln!("indexing failed for file {file_id}: {err}");
    }
    let fresh = files::Entity::find_by_id(&file_id)
      .one(&state.db)
      .await
      .ok()
      .flatten()
      .unwrap_or(updated);
    Json(to_dto(&state.db, fresh).await).into_response()
  } else {
    state.emit_drive_changed(user_id, "files");
    let dto = to_dto(&state.db, updated).await;
    crate::utils::ingest::spawn_indexing_job(state, file_id, queued_at);
    Json(dto).into_response()
  }
}

async fn owned_file(
  db: &crate::utils::db::DbPool,
  user_id: &str,
  file_id: &str,
) -> Result<files::Model, Response> {
  let file = files::Entity::find_by_id(file_id)
    .one(db)
    .await
    .map_err(|_| error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
  match file {
    Some(f) if f.user_id == user_id => Ok(f),
    _ => Err(error_response(StatusCode::NOT_FOUND, "file not found")),
  }
}

/// `1.5 GB`, `50 MB`: sizes for error messages (binary units).
fn human_bytes(bytes: i64) -> String {
  let mut value = bytes.max(0) as f64;
  let mut unit = "B";
  for next in ["KB", "MB", "GB", "TB"] {
    if value < 1024.0 {
      break;
    }
    value /= 1024.0;
    unit = next;
  }
  if unit == "B" || value.fract() < 0.05 {
    format!("{value:.0} {unit}")
  } else {
    format!("{value:.1} {unit}")
  }
}

/// Insert a file row if the user's files still fit in `limit` with it.
/// `Ok(Err(left))` = quota full, with the bytes left.
///
/// A per-user advisory lock makes the sum and the insert one step, so
/// parallel uploads can't each see the same free space.
async fn insert_within_quota(
  db: &crate::utils::db::DbPool,
  user_id: &str,
  row: files::ActiveModel,
  size: i64,
  limit: Option<i64>,
) -> Result<Result<files::Model, i64>, DbErr> {
  let Some(limit) = limit else {
    return row.insert(db).await.map(Ok);
  };
  let tx = db.begin().await?;
  tx.execute_raw(Statement::from_sql_and_values(
    DbBackend::Postgres,
    "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
    [user_id.into()],
  ))
  .await?;
  let left = (limit - usage::storage_used(&tx, user_id).await?).max(0);
  if size > left {
    tx.rollback().await?;
    return Ok(Err(left));
  }
  let model = row.insert(&tx).await?;
  tx.commit().await?;
  Ok(Ok(model))
}

/// Delete a file's object, then its row (chunks cascade). The row stays when
/// storage refuses, so the bytes never become invisible.
async fn discard_file(state: &AppState, file: files::Model) -> Result<(), String> {
  state
    .s3
    .delete_object()
    .bucket(&state.config.s3_bucket)
    .key(&file.s3_key)
    .send()
    .await
    .map_err(|e| format!("storage error: {e}"))?;
  files::Entity::delete_by_id(&file.id)
    .exec(&state.db)
    .await
    .map(|_| ())
    .map_err(|e| format!("database error: {e}"))
}

/// Clean up abandoned uploads (see [`ABANDONED_AFTER_HOURS`]): one user's
/// before they upload more, or everyone's (`None`) from the hourly sweep.
/// Best-effort.
pub async fn remove_abandoned_uploads(state: &AppState, user_id: Option<&str>) {
  let cutoff = chrono::Utc::now() - chrono::Duration::hours(ABANDONED_AFTER_HOURS);
  let mut query = files::Entity::find()
    .filter(files::Column::IndexingStatus.eq("uploading"))
    .filter(files::Column::CreatedAt.lt(cutoff));
  // Bounded for a user, since it runs inside their upload request.
  query = match user_id {
    Some(id) => query.filter(files::Column::UserId.eq(id)).limit(20),
    None => query.limit(1000),
  };
  let stale = query.all(&state.db).await.unwrap_or_default();
  futures::stream::iter(stale)
    .for_each_concurrent(10, |file| async move {
      if let Err(e) = discard_file(state, file).await {
        eprintln!("removing an abandoned upload failed: {e}");
      }
    })
    .await;
}

/// Keep S3 keys safe + readable: `{user_id}/{file_id}/{sanitized-name}`.
fn sanitize_name(raw: &str) -> String {
  let mut out: String = raw
    .trim()
    .chars()
    .map(|c| {
      if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') {
        c
      } else {
        '_'
      }
    })
    .collect();
  out = out.split_whitespace().collect::<Vec<_>>().join(" ");
  if out.is_empty() {
    out = "file".to_string();
  }
  out.chars().take(100).collect()
}

/// `POST /api/files/presign` — register a file, get a presigned R2 `PUT` URL.
#[utoipa::path(
    post,
    path = "/api/files/presign",
    operation_id = "drive.presignFile",
    tag = "drive",
    security(("session" = [])),
    request_body = PresignUploadBody,
    responses(
        (status = 201, description = "Upload URL issued", body = PresignUploadResponse),
        (status = 400, description = "Invalid name, type, size, or folder", body = ErrorBody),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 413, description = "Not enough storage left", body = ErrorBody),
    )
)]
pub async fn presign_upload(
  State(state): State<AppState>,
  auth: AuthUser,
  Json(body): Json<PresignUploadBody>,
) -> Response {
  let name = body.name.trim().to_string();
  if name.is_empty() || name.chars().count() > 255 {
    return error_response(StatusCode::BAD_REQUEST, "name must be 1-255 characters");
  }
  let mime_type = body.mime_type.trim().to_string();
  if mime_type.is_empty() || mime_type.chars().count() > 100 {
    return error_response(
      StatusCode::BAD_REQUEST,
      "mime_type must be 1-100 characters",
    );
  }
  if body.size < 1 || body.size as u64 > state.config.max_upload_bytes {
    return error_response(
      StatusCode::BAD_REQUEST,
      if body.size < 1 {
        "the file is empty".to_string()
      } else {
        format!(
          "files can be up to {}",
          human_bytes(state.config.max_upload_bytes as i64)
        )
      },
    );
  }
  let folder_id = body.folder_id.filter(|s| !s.trim().is_empty());
  if let Some(ref fid) = folder_id {
    let folder = folders::Entity::find_by_id(fid).one(&state.db).await;
    match folder {
      Ok(Some(f)) if f.user_id.as_deref() == Some(auth.user_id()) => {}
      _ => return error_response(StatusCode::BAD_REQUEST, "folder not found"),
    }
  }

  let file_id = crate::utils::id::new_id();
  let s3_key = format!("{}/{}/{}", auth.user_id(), file_id, sanitize_name(&name));
  let row = files::ActiveModel {
    id: Set(file_id),
    name: Set(name),
    s3_key: Set(s3_key.clone()),
    mime_type: Set(mime_type.clone()),
    size: Set(body.size),
    user_id: Set(auth.user_id().to_string()),
    folder_id: Set(folder_id),
    indexing_status: Set("uploading".to_string()),
    indexing_error: Set(None),
    ..Default::default()
  };
  remove_abandoned_uploads(&state, Some(auth.user_id())).await;
  let limit = state.config.limits.storage_for(auth.user_id());
  let model = match insert_within_quota(&state.db, auth.user_id(), row, body.size, limit).await {
    Ok(Ok(m)) => m,
    Ok(Err(left)) => {
      return error_response(
        StatusCode::PAYLOAD_TOO_LARGE,
        format!(
          "Not enough storage: this file needs {}, and you have {} left. Delete some files to make room.",
          human_bytes(body.size),
          human_bytes(left)
        ),
      );
    }
    Err(_) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  };
  let upload_url = match crate::utils::s3::presign_put(
    &state.s3,
    &state.config.s3_bucket,
    &s3_key,
    state.config.sign_upload_size.then_some(body.size),
    UPLOAD_PRESIGN_SECS,
  )
  .await
  {
    Ok(url) => url,
    Err(e) => {
      let _ = files::Entity::delete_by_id(&model.id).exec(&state.db).await;
      return error_response(StatusCode::BAD_GATEWAY, format!("storage error: {e}"));
    }
  };
  let dto = to_dto(&state.db, model).await;
  (
    StatusCode::CREATED,
    Json(PresignUploadResponse {
      file: dto,
      upload_url,
      expires_in: UPLOAD_PRESIGN_SECS,
    }),
  )
    .into_response()
}

/// `POST /api/files/:id/complete` — confirm the R2 upload, queue indexing.
/// Verifies the object and its size with `HeadObject`, flips the row to `pending`, and spawns the background ingest (fire-and-forget).
#[utoipa::path(
    post,
    path = "/api/files/{id}/complete",
    operation_id = "drive.completeFile",
    tag = "drive",
    security(("session" = [])),
    params(("id" = String, Path, description = "File id")),
    responses(
        (status = 200, description = "Upload confirmed, indexing queued", body = FileDto),
        (status = 400, description = "Upload not found in storage yet", body = ErrorBody),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "File not found", body = ErrorBody),
    )
)]
pub async fn complete_upload(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
) -> Response {
  let file = match owned_file(&state.db, auth.user_id(), &id).await {
    Ok(f) => f,
    Err(e) => return e,
  };
  let head = state
    .s3
    .head_object()
    .bucket(&state.config.s3_bucket)
    .key(&file.s3_key)
    .send()
    .await;
  let actual_size = match head {
    Ok(h) => h.content_length().unwrap_or(file.size),
    Err(_) => {
      return error_response(
        StatusCode::BAD_REQUEST,
        "upload not found in storage yet — PUT the bytes to upload_url first",
      );
    }
  };
  // The quota was checked against the declared size, so anything else in
  // storage is thrown away, not accepted.
  if actual_size != file.size {
    if let Err(e) = discard_file(&state, file).await {
      eprintln!("discarding a wrong-sized upload failed: {e}");
      return error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error");
    }
    state.emit_drive_changed(auth.user_id(), "files");
    return error_response(
      StatusCode::BAD_REQUEST,
      "the uploaded file does not match its declared size; upload it again",
    );
  }
  // Plain storage types (images, audio, …) are never indexed: settle them
  // as `stored` right away instead of running the pipeline. Only paged /
  // text documents travel pending → indexing → ready | failed, so those
  // statuses — and their UI badges — exist solely for searchable files.
  let storable_only = crate::utils::ingest::classify(&file.mime_type, &file.name)
    == crate::utils::ingest::IndexKind::Skip;
  let file_id = file.id.clone();
  let mut active: files::ActiveModel = file.into();
  if storable_only {
    if file_chunks::Entity::delete_many()
      .filter(file_chunks::Column::FileId.eq(file_id))
      .exec(&state.db)
      .await
      .is_err()
    {
      return error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error");
    }
    active.indexing_status = Set("stored".to_string());
    active.indexing_error = Set(None);
    let updated = match active.update(&state.db).await {
      Ok(m) => m,
      Err(_) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
    };
    state.emit_drive_changed(auth.user_id(), "files");
    return Json(to_dto(&state.db, updated).await).into_response();
  }
  active.indexing_status = Set("pending".to_string());
  active.indexing_error = Set(None);
  let updated = match active.update(&state.db).await {
    Ok(m) => m,
    Err(_) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  };
  dispatch_indexing(state, updated).await
}

/// `GET /api/files` — list files (root when `folder_id` is omitted).
#[utoipa::path(
    get,
    path = "/api/files",
    operation_id = "drive.listFiles",
    tag = "drive",
    security(("session" = [])),
    params(ListFilesQuery),
    responses(
        (status = 200, description = "Files", body = Vec<FileDto>),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "Folder not found", body = ErrorBody),
    )
)]
pub async fn list_files(
  State(state): State<AppState>,
  auth: AuthUser,
  Query(query): Query<ListFilesQuery>,
) -> Response {
  let (limit, offset) = (
    query.limit.unwrap_or(50).clamp(1, 100),
    query.offset.unwrap_or(0),
  );
  let folder_id = query.folder_id.filter(|s| !s.trim().is_empty());
  let name_query = query
    .q
    .map(|q| q.trim().to_string())
    .filter(|q| !q.is_empty());
  if let Some(ref q) = name_query
    && q.chars().count() > 200
  {
    return error_response(
      StatusCode::BAD_REQUEST,
      "name search must be 1-200 characters",
    );
  }
  if name_query.is_none()
    && let Some(ref fid) = folder_id
  {
    let folder = folders::Entity::find_by_id(fid).one(&state.db).await;
    match folder {
      Ok(Some(f)) if f.user_id.as_deref() == Some(auth.user_id()) => {}
      _ => return error_response(StatusCode::NOT_FOUND, "folder not found"),
    }
  }
  let mut select = files::Entity::find()
    .filter(files::Column::UserId.eq(auth.user_id().to_string()))
    // Abandoned uploads (presigned URL issued, bytes never confirmed) stay
    // invisible until `complete` flips them out of `uploading`.
    .filter(files::Column::IndexingStatus.ne("uploading"))
    .order_by_desc(files::Column::CreatedAt);
  select = if let Some(q) = name_query {
    let pattern = ilike_contains(&q);
    select.filter(sea_orm::sea_query::Expr::col(files::Column::Name).ilike(pattern))
  } else {
    match folder_id {
      Some(fid) => select.filter(files::Column::FolderId.eq(fid)),
      None => select.filter(files::Column::FolderId.is_null()),
    }
  };
  match select.limit(limit).offset(offset).all(&state.db).await {
    Ok(rows) => Json(to_dtos(&state.db, rows).await).into_response(),
    Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  }
}

/// `GET /api/files/status?ids=id1,id2` — lightweight indexing-status poll for
/// in-flight files (skips `debug_info` JSON and chunk-count aggregation).
#[utoipa::path(
    get,
    path = "/api/files/status",
    operation_id = "drive.getFileStatuses",
    tag = "drive",
    security(("session" = [])),
    params(FileStatusQuery),
    responses(
        (status = 200, description = "Indexing statuses for matching owned files", body = Vec<FileStatusItem>),
        (status = 401, description = "Not authenticated", body = ErrorBody),
    )
)]
pub async fn get_file_statuses(
  State(state): State<AppState>,
  auth: AuthUser,
  Query(query): Query<FileStatusQuery>,
) -> Response {
  let ids: Vec<String> = query
    .ids
    .split(',')
    .map(str::trim)
    .filter(|s| !s.is_empty())
    .take(100)
    .map(str::to_string)
    .collect();
  if ids.is_empty() {
    return Json(Vec::<FileStatusItem>::new()).into_response();
  }
  match files::Entity::find()
    .filter(files::Column::UserId.eq(auth.user_id().to_string()))
    .filter(files::Column::Id.is_in(ids))
    .select_only()
    .column(files::Column::Id)
    .column(files::Column::IndexingStatus)
    .column(files::Column::IndexingError)
    .into_model::<FileStatusItem>()
    .all(&state.db)
    .await
  {
    Ok(items) => Json(items).into_response(),
    Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  }
}

/// `GET /api/files/:id` — file detail (includes indexing status).
#[utoipa::path(
    get,
    path = "/api/files/{id}",
    operation_id = "drive.getFile",
    tag = "drive",
    security(("session" = [])),
    params(("id" = String, Path, description = "File id")),
    responses(
        (status = 200, description = "File", body = FileDto),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "File not found", body = ErrorBody),
    )
)]
pub async fn get_file(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
) -> Response {
  match owned_file(&state.db, auth.user_id(), &id).await {
    Ok(file) => Json(to_dto(&state.db, file).await).into_response(),
    Err(e) => e,
  }
}

/// `GET /api/files/:id/bytes` — stream the original file bytes inline.
///
/// Same-origin with the session cookie, so the in-app viewers (PDF, Word, text,
/// images) can fetch bytes directly with no R2 CORS configuration. Downloads
/// keep using presigned URLs (`download` endpoint).
#[utoipa::path(
    get,
    path = "/api/files/{id}/bytes",
    operation_id = "drive.getFileBytes",
    tag = "drive",
    security(("session" = [])),
    params(("id" = String, Path, description = "File id")),
    responses(
        (status = 200, description = "Original file bytes"),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "File not found", body = ErrorBody),
    )
)]
pub async fn get_file_bytes(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
) -> Response {
  let file = match owned_file(&state.db, auth.user_id(), &id).await {
    Ok(f) => f,
    Err(e) => return e,
  };
  let object = match state
    .s3
    .get_object()
    .bucket(&state.config.s3_bucket)
    .key(&file.s3_key)
    .send()
    .await
  {
    Ok(o) => o,
    Err(e) => {
      return error_response(StatusCode::BAD_GATEWAY, format!("storage error: {e}"));
    }
  };
  // The response is buffered in memory, so never trust a larger object than
  // the one that was confirmed.
  if object.content_length().is_some_and(|n| n > file.size) {
    return error_response(
      StatusCode::CONFLICT,
      "the stored file changed after it was uploaded; delete it and upload it again",
    );
  }
  let content_type: String = file
    .mime_type
    .split(';')
    .next()
    .unwrap_or("application/octet-stream")
    .trim()
    .to_string();
  // ASCII-only filename for the header; the row id stays the source of truth.
  let safe_name: String = file
    .name
    .chars()
    .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' '))
    .collect();
  let safe_name = if safe_name.trim().is_empty() {
    "file".to_string()
  } else {
    safe_name
  };
  // Buffer the object (ingest does the same); files are capped at
  // MAX_UPLOAD_BYTES so this stays bounded.
  let bytes = match object.body.collect().await {
    Ok(b) => b.into_bytes(),
    Err(e) => {
      return error_response(StatusCode::BAD_GATEWAY, format!("storage error: {e}"));
    }
  };
  (
    [
      (axum::http::header::CONTENT_TYPE, content_type.clone()),
      (
        axum::http::header::CONTENT_DISPOSITION,
        format!("inline; filename=\"{safe_name}\""),
      ),
    ],
    axum::body::Body::from(bytes),
  )
    .into_response()
}

/// `GET /api/files/:id/download` — presigned R2 `GET` URL (30 min expiry)
/// that downloads the file under its name (`Content-Disposition: attachment`)
/// instead of opening it in the browser.
#[utoipa::path(
    get,
    path = "/api/files/{id}/download",
    operation_id = "drive.downloadFile",
    tag = "drive",
    security(("session" = [])),
    params(("id" = String, Path, description = "File id")),
    responses(
        (status = 200, description = "Download URL", body = DownloadResponse),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "File not found", body = ErrorBody),
    )
)]
pub async fn download_file(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
) -> Response {
  let file = match owned_file(&state.db, auth.user_id(), &id).await {
    Ok(f) => f,
    Err(e) => return e,
  };
  match crate::utils::s3::presign_download(
    &state.s3,
    &state.config.s3_bucket,
    &file.s3_key,
    DOWNLOAD_PRESIGN_SECS,
    &file.name,
  )
  .await
  {
    Ok(url) => Json(DownloadResponse {
      download_url: url,
      expires_in: DOWNLOAD_PRESIGN_SECS,
      name: file.name,
      mime_type: file.mime_type,
      size: file.size,
    })
    .into_response(),
    Err(e) => error_response(StatusCode::BAD_GATEWAY, format!("storage error: {e}")),
  }
}

/// `PATCH /api/files/:id` — rename a file.
///
/// Only the display name changes: the R2 key, chunks and citations stay put,
/// and search results / chat sources show the new name right away. The
/// extension may change only when that doesn't change how the file is read
/// (see [`valid_file_name`]).
#[utoipa::path(
    patch,
    path = "/api/files/{id}",
    operation_id = "drive.renameFile",
    tag = "drive",
    security(("session" = [])),
    params(("id" = String, Path, description = "File id")),
    request_body = RenameFileBody,
    responses(
        (status = 200, description = "Renamed file", body = FileDto),
        (status = 400, description = "Invalid name", body = ErrorBody),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "File not found", body = ErrorBody),
    )
)]
pub async fn rename_file(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
  Json(body): Json<RenameFileBody>,
) -> Response {
  let file = match owned_file(&state.db, auth.user_id(), &id).await {
    Ok(f) => f,
    Err(e) => return e,
  };
  let name = match valid_file_name(&file.mime_type, &file.name, &body.name) {
    Ok(n) => n,
    Err(message) => return error_response(StatusCode::BAD_REQUEST, message),
  };
  if name == file.name {
    return Json(to_dto(&state.db, file).await).into_response();
  }
  let mut active: files::ActiveModel = file.into();
  active.name = Set(name);
  match active.update(&state.db).await {
    Ok(model) => {
      state.emit_drive_changed(auth.user_id(), "files");
      Json(to_dto(&state.db, model).await).into_response()
    }
    Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  }
}

/// `PATCH /api/files/:id/move` — move a file to another folder (or to the
/// drive root when `folder_id` is null). Only `folderId` changes: the R2 key
/// and every chunk row stay put, so indexed content and citations survive.
#[utoipa::path(
    patch,
    path = "/api/files/{id}/move",
    operation_id = "drive.moveFile",
    tag = "drive",
    security(("session" = [])),
    params(("id" = String, Path, description = "File id")),
    request_body = MoveFileBody,
    responses(
        (status = 200, description = "Moved file", body = FileDto),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "File or folder not found", body = ErrorBody),
    )
)]
pub async fn move_file(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
  Json(body): Json<MoveFileBody>,
) -> Response {
  let file = match owned_file(&state.db, auth.user_id(), &id).await {
    Ok(f) => f,
    Err(e) => return e,
  };
  // Empty string means "drive root", same as an omitted field.
  let folder_id = body
    .folder_id
    .map(|f| f.trim().to_string())
    .filter(|f| !f.is_empty());

  // Target folder must belong to the caller; root needs no lookup.
  if let Some(target) = folder_id.as_deref() {
    let owned = match folders::Entity::find_by_id(target).one(&state.db).await {
      Ok(row) => row,
      Err(_) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
    };
    match owned {
      Some(f) if f.user_id.as_deref() == Some(auth.user_id()) => {}
      _ => return error_response(StatusCode::NOT_FOUND, "folder not found"),
    }
  }

  if file.folder_id.as_deref() == folder_id.as_deref() {
    return Json(to_dto(&state.db, file).await).into_response();
  }
  let mut active: files::ActiveModel = file.into();
  active.folder_id = Set(folder_id);
  match active.update(&state.db).await {
    Ok(model) => {
      state.emit_drive_changed(auth.user_id(), "files");
      Json(to_dto(&state.db, model).await).into_response()
    }
    Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  }
}

/// `POST /api/files/:id/reindex` — discard all chunks + embeddings and re-run
/// the whole pipeline (download → extract → chunk → embed) from the R2 object.
///
/// This is the cheap way to repopulate vectors after the embedding model
/// changes: vectors from a different model are meaningless even at the same
/// width, and re-uploading every file just to get fresh ones is wasteful.
/// Unlike `retry`, it accepts any settled state and forces re-extraction, so
/// it also fixes stale text after a parser change.
#[utoipa::path(
    post,
    path = "/api/files/{id}/reindex",
    operation_id = "drive.reindexFile",
    tag = "drive",
    security(("session" = [])),
    params(("id" = String, Path, description = "File id")),
    responses(
        (status = 200, description = "Reindex queued; chunks and embeddings are rebuilt", body = FileDto),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "File not found", body = ErrorBody),
        (status = 409, description = "Upload or an indexing run is still in flight", body = ErrorBody),
    )
)]
pub async fn reindex_file(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
) -> Response {
  let file = match owned_file(&state.db, auth.user_id(), &id).await {
    Ok(f) => f,
    Err(e) => return e,
  };
  match file.indexing_status.as_str() {
    // The object was never confirmed, so there are no bytes to re-extract.
    "uploading" => {
      return error_response(
        StatusCode::CONFLICT,
        "this upload has not finished yet — wait for it to complete first",
      );
    }
    // A run is already in flight; a second job would race the first to swap
    // the same chunks.
    "pending" | "indexing" => {
      return error_response(
        StatusCode::CONFLICT,
        format!(
          "indexing is already in progress (status: {})",
          file.indexing_status
        ),
      );
    }
    _ => {}
  }

  let mut active: files::ActiveModel = file.into();
  active.indexing_status = Set("pending".to_string());
  active.indexing_error = Set(None);
  // Drop the previous run's timings so nothing stale shows while the new run
  // is still in flight.
  active.debug_info = Set(serde_json::json!({}));
  let updated = match active.update(&state.db).await {
    Ok(m) => m,
    Err(_) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  };
  dispatch_indexing(state, updated).await
}

/// `DELETE /api/files/:id` — remove the R2 object (best-effort) + row
/// (chunks cascade).
#[utoipa::path(
    delete,
    path = "/api/files/{id}",
    operation_id = "drive.deleteFile",
    tag = "drive",
    security(("session" = [])),
    params(("id" = String, Path, description = "File id")),
    responses(
        (status = 204, description = "File deleted"),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "File not found", body = ErrorBody),
    )
)]
pub async fn delete_file(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
) -> Response {
  let file = match owned_file(&state.db, auth.user_id(), &id).await {
    Ok(f) => f,
    Err(e) => return e,
  };
  let _ = state
    .s3
    .delete_object()
    .bucket(&state.config.s3_bucket)
    .key(&file.s3_key)
    .send()
    .await;
  let active: files::ActiveModel = file.into();
  match active.delete(&state.db).await {
    Ok(_) => {
      state.emit_drive_changed(auth.user_id(), "files");
      StatusCode::NO_CONTENT.into_response()
    }
    Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  }
}

/// `POST /api/files/:id/retry` — re-queue a `failed` ingest.
#[utoipa::path(
    post,
    path = "/api/files/{id}/retry",
    operation_id = "drive.retryFile",
    tag = "drive",
    security(("session" = [])),
    params(("id" = String, Path, description = "File id")),
    responses(
        (status = 200, description = "Indexing re-queued", body = FileDto),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "File not found", body = ErrorBody),
        (status = 409, description = "Only failed ingests can be retried", body = ErrorBody),
    )
)]
pub async fn retry_indexing(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
) -> Response {
  let file = match owned_file(&state.db, auth.user_id(), &id).await {
    Ok(f) => f,
    Err(e) => return e,
  };
  if file.indexing_status != "failed" {
    return error_response(
      StatusCode::CONFLICT,
      format!(
        "only failed ingests can be retried (status: {})",
        file.indexing_status
      ),
    );
  }
  // Nothing to re-run for plain storage types: a failed legacy row settles
  // straight to `stored` instead of going through the pipeline.
  let storable_only = crate::utils::ingest::classify(&file.mime_type, &file.name)
    == crate::utils::ingest::IndexKind::Skip;
  let mut active: files::ActiveModel = file.into();
  if storable_only {
    active.indexing_status = Set("stored".to_string());
    active.indexing_error = Set(None);
    let updated = match active.update(&state.db).await {
      Ok(m) => m,
      Err(_) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
    };
    state.emit_drive_changed(auth.user_id(), "files");
    return Json(to_dto(&state.db, updated).await).into_response();
  }
  active.indexing_status = Set("pending".to_string());
  active.indexing_error = Set(None);
  let updated = match active.update(&state.db).await {
    Ok(m) => m,
    Err(_) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  };
  dispatch_indexing(state, updated).await
}

#[cfg(test)]
mod tests {
  use super::valid_file_name;

  #[test]
  fn rename_trims_and_checks_length() {
    assert_eq!(
      valid_file_name("application/pdf", "a.pdf", "  My notes.pdf  ").unwrap(),
      "My notes.pdf"
    );
    assert!(valid_file_name("application/pdf", "a.pdf", "   ").is_err());
    assert!(valid_file_name("application/pdf", "a.pdf", &"x".repeat(256)).is_err());
    assert!(valid_file_name("application/pdf", "a.pdf", "two\nlines.pdf").is_err());
  }

  #[test]
  fn extension_may_change_only_when_the_mime_type_decides() {
    // MIME type decides: the extension is cosmetic.
    assert!(valid_file_name("application/pdf", "scan.pdf", "scan").is_ok());
    assert!(valid_file_name("image/png", "shot.png", "shot.jpg").is_ok());
    // Generic MIME type: the extension decides how the file is read.
    let err = valid_file_name("application/octet-stream", "scan.pdf", "scan.txt").unwrap_err();
    assert!(err.contains(".pdf"), "{err}");
    assert!(valid_file_name("application/octet-stream", "scan.pdf", "Scan 2.PDF").is_ok());
  }
}
