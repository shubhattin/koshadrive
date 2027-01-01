//! Folder navigation endpoints (full API; the v1 UI only shows root).
//!
//! All handlers are scoped by [`AuthUser`] (user id → `folders.userId`).
//! - `GET /api/folders` with no `parent_id` lists **root** folders.
//! - `PATCH` renames; `PATCH /move` re-parents. A folder can never be moved
//!   into itself or one of its own descendants (checked by a recursive walk).
//! - `DELETE` cascades to child folders + files in Postgres; contained R2
//!   objects are removed best-effort first so storage does not leak.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use sea_orm::{
  ActiveModelTrait, ColumnTrait, DbBackend, EntityTrait, FromQueryResult, QueryFilter, QueryOrder,
  QuerySelect, Set, Statement,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::auth::{AuthUser, ErrorBody, error_response};
use crate::entities::{files, folders};
use crate::state::AppState;

/// Folder row for API responses (timestamps as RFC 3339 strings).
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct FolderDto {
  pub id: String,
  pub name: String,
  pub parent_id: Option<String>,
  pub created_at: String,
  pub updated_at: String,
}

impl From<folders::Model> for FolderDto {
  fn from(m: folders::Model) -> Self {
    Self {
      id: m.id,
      name: m.name,
      parent_id: m.parent_id,
      created_at: m.created_at.to_rfc3339(),
      updated_at: m.updated_at.to_rfc3339(),
    }
  }
}

/// `POST /api/folders` body.
#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateFolderBody {
  /// 1–255 chars (trimmed).
  pub name: String,
  /// Parent folder id; omitted → root folder.
  pub parent_id: Option<String>,
}

/// `PATCH /api/folders/:id` body.
#[derive(Debug, Deserialize, ToSchema)]
pub struct RenameFolderBody {
  /// 1–255 chars (trimmed).
  pub name: String,
}

/// `PATCH /api/folders/:id/move` body.
#[derive(Debug, Deserialize, ToSchema)]
pub struct MoveFolderBody {
  /// New parent folder id; `null` (or omitted) moves the folder to the drive
  /// root. Empty string is treated as root.
  pub parent_id: Option<String>,
}

/// `GET /api/folders` query.
#[derive(Debug, Deserialize, IntoParams)]
pub struct ListFoldersQuery {
  /// Parent id; omitted → root folders. Empty string is treated as omitted.
  pub parent_id: Option<String>,
  /// Page size (default 50, max 100).
  pub limit: Option<u64>,
  /// Rows to skip (default 0).
  pub offset: Option<u64>,
}

fn valid_name(raw: &str) -> Result<String, String> {
  let name = raw.trim().to_string();
  if name.is_empty() || name.chars().count() > 255 {
    return Err("name must be 1-255 characters".to_string());
  }
  Ok(name)
}

fn paging(query: &ListFoldersQuery) -> (u64, u64) {
  (
    query.limit.unwrap_or(50).clamp(1, 100),
    query.offset.unwrap_or(0),
  )
}

/// Folder routes with OpenAPI path registration.
pub fn openapi_router() -> OpenApiRouter<AppState> {
  OpenApiRouter::new()
    .routes(routes!(create_folder))
    .routes(routes!(list_folders))
    .routes(routes!(get_folder))
    .routes(routes!(rename_folder))
    .routes(routes!(move_folder))
    .routes(routes!(delete_folder))
}

async fn owned_folder(
  db: &crate::utils::db::DbPool,
  user_id: &str,
  folder_id: &str,
) -> Result<folders::Model, Response> {
  let folder = folders::Entity::find_by_id(folder_id)
    .one(db)
    .await
    .map_err(|_| error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
  match folder {
    Some(f) if f.user_id.as_deref() == Some(user_id) => Ok(f),
    _ => Err(error_response(StatusCode::NOT_FOUND, "folder not found")),
  }
}

/// `POST /api/folders` — create a folder (root when `parent_id` is omitted).
#[utoipa::path(
    post,
    path = "/api/folders",
    operation_id = "drive.createFolder",
    tag = "drive",
    security(("session" = [])),
    request_body = CreateFolderBody,
    responses(
        (status = 201, description = "Folder created", body = FolderDto),
        (status = 400, description = "Invalid name or parent", body = ErrorBody),
        (status = 401, description = "Not authenticated", body = ErrorBody),
    )
)]
pub async fn create_folder(
  State(state): State<AppState>,
  auth: AuthUser,
  Json(body): Json<CreateFolderBody>,
) -> Response {
  let name = match valid_name(&body.name) {
    Ok(n) => n,
    Err(message) => return error_response(StatusCode::BAD_REQUEST, message),
  };
  let parent_id = body.parent_id.filter(|s| !s.trim().is_empty());
  if let Some(ref pid) = parent_id
    && owned_folder(&state.db, auth.user_id(), pid).await.is_err()
  {
    return error_response(StatusCode::BAD_REQUEST, "parent folder not found");
  }
  let row = folders::ActiveModel {
    id: Set(crate::utils::id::new_id()),
    name: Set(name),
    user_id: Set(Some(auth.user_id().to_string())),
    parent_id: Set(parent_id),
    ..Default::default()
  };
  match row.insert(&state.db).await {
    Ok(model) => {
      state.emit_drive_changed(auth.user_id(), "folders");
      (StatusCode::CREATED, Json(FolderDto::from(model))).into_response()
    }
    Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  }
}

/// `GET /api/folders` — list child folders (root when `parent_id` is omitted).
#[utoipa::path(
    get,
    path = "/api/folders",
    operation_id = "drive.listFolders",
    tag = "drive",
    security(("session" = [])),
    params(ListFoldersQuery),
    responses(
        (status = 200, description = "Folders", body = Vec<FolderDto>),
        (status = 401, description = "Not authenticated", body = ErrorBody),
    )
)]
pub async fn list_folders(
  State(state): State<AppState>,
  auth: AuthUser,
  Query(query): Query<ListFoldersQuery>,
) -> Response {
  let (limit, offset) = paging(&query);
  let parent_id = query.parent_id.filter(|s| !s.trim().is_empty());
  if let Some(ref pid) = parent_id
    && owned_folder(&state.db, auth.user_id(), pid).await.is_err()
  {
    return error_response(StatusCode::NOT_FOUND, "folder not found");
  }
  let mut select = folders::Entity::find()
    .filter(folders::Column::UserId.eq(auth.user_id().to_string()))
    .order_by_desc(folders::Column::CreatedAt);
  select = match parent_id {
    Some(pid) => select.filter(folders::Column::ParentId.eq(pid)),
    None => select.filter(folders::Column::ParentId.is_null()),
  };
  match select.limit(limit).offset(offset).all(&state.db).await {
    Ok(rows) => Json(rows.into_iter().map(FolderDto::from).collect::<Vec<_>>()).into_response(),
    Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  }
}

/// `GET /api/folders/:id` — folder detail.
#[utoipa::path(
    get,
    path = "/api/folders/{id}",
    operation_id = "drive.getFolder",
    tag = "drive",
    security(("session" = [])),
    params(("id" = String, Path, description = "Folder id")),
    responses(
        (status = 200, description = "Folder", body = FolderDto),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "Folder not found", body = ErrorBody),
    )
)]
pub async fn get_folder(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
) -> Response {
  match owned_folder(&state.db, auth.user_id(), &id).await {
    Ok(folder) => Json(FolderDto::from(folder)).into_response(),
    Err(e) => e,
  }
}

/// `PATCH /api/folders/:id` — rename a folder.
#[utoipa::path(
    patch,
    path = "/api/folders/{id}",
    operation_id = "drive.renameFolder",
    tag = "drive",
    security(("session" = [])),
    params(("id" = String, Path, description = "Folder id")),
    request_body = RenameFolderBody,
    responses(
        (status = 200, description = "Renamed folder", body = FolderDto),
        (status = 400, description = "Invalid name", body = ErrorBody),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "Folder not found", body = ErrorBody),
    )
)]
pub async fn rename_folder(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
  Json(body): Json<RenameFolderBody>,
) -> Response {
  let name = match valid_name(&body.name) {
    Ok(n) => n,
    Err(message) => return error_response(StatusCode::BAD_REQUEST, message),
  };
  let folder = match owned_folder(&state.db, auth.user_id(), &id).await {
    Ok(f) => f,
    Err(e) => return e,
  };
  let mut active: folders::ActiveModel = folder.into();
  active.name = Set(name);
  match active.update(&state.db).await {
    Ok(model) => {
      state.emit_drive_changed(auth.user_id(), "folders");
      Json(FolderDto::from(model)).into_response()
    }
    Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  }
}

/// `folder_id` plus every folder beneath it (max depth 25), owner-scoped.
async fn subtree_ids(
  db: &crate::utils::db::DbPool,
  user_id: &str,
  folder_id: &str,
) -> Result<Vec<String>, String> {
  #[derive(Debug, FromQueryResult)]
  struct IdRow {
    id: String,
  }
  let stmt = Statement::from_sql_and_values(
    DbBackend::Postgres,
    r#"WITH RECURSIVE folder_tree AS (
         SELECT "id", 1 AS depth FROM "folders"
         WHERE "id" = $1 AND "userId" = $2
         UNION ALL
         SELECT child."id", parent.depth + 1
         FROM "folders" child
         INNER JOIN folder_tree parent ON child."parentId" = parent."id"
         WHERE child."userId" = $2 AND parent.depth < 25
       )
       SELECT "id" FROM folder_tree"#,
    vec![folder_id.to_string().into(), user_id.to_string().into()],
  );
  IdRow::find_by_statement(stmt)
    .all(db)
    .await
    .map(|rows| rows.into_iter().map(|r| r.id).collect())
    .map_err(|e| format!("folder lookup failed: {e}"))
}

/// `PATCH /api/folders/:id/move` — re-parent a folder (or send it to the
/// drive root when `parent_id` is null).
///
/// Postgres has no CHECK against `parentId` cycles, so the move is rejected
/// when the target is the folder itself or one of its descendants — otherwise
/// the tree would gain a cycle and every later walk (delete, scope filter,
/// breadcrumb) could loop.
#[utoipa::path(
    patch,
    path = "/api/folders/{id}/move",
    operation_id = "drive.moveFolder",
    tag = "drive",
    security(("session" = [])),
    params(("id" = String, Path, description = "Folder id")),
    request_body = MoveFolderBody,
    responses(
        (status = 200, description = "Moved folder", body = FolderDto),
        (status = 400, description = "Cannot move a folder into itself", body = ErrorBody),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "Folder not found", body = ErrorBody),
    )
)]
pub async fn move_folder(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
  Json(body): Json<MoveFolderBody>,
) -> Response {
  let folder = match owned_folder(&state.db, auth.user_id(), &id).await {
    Ok(f) => f,
    Err(e) => return e,
  };
  // Empty string means "drive root", same as an omitted field.
  let parent_id = body
    .parent_id
    .map(|p| p.trim().to_string())
    .filter(|p| !p.is_empty());

  if let Some(target) = parent_id.as_deref() {
    if target == folder.id {
      return error_response(
        StatusCode::BAD_REQUEST,
        "a folder cannot be moved into itself",
      );
    }
    // Target must belong to the caller.
    if let Err(e) = owned_folder(&state.db, auth.user_id(), target).await {
      return e;
    }
    let subtree = match subtree_ids(&state.db, auth.user_id(), &folder.id).await {
      Ok(ids) => ids,
      Err(e) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    if subtree.iter().any(|id| id == target) {
      return error_response(
        StatusCode::BAD_REQUEST,
        "a folder cannot be moved into one of its own subfolders",
      );
    }
  }

  if folder.parent_id.as_deref() == parent_id.as_deref() {
    return Json(FolderDto::from(folder)).into_response();
  }
  let mut active: folders::ActiveModel = folder.into();
  active.parent_id = Set(parent_id);
  match active.update(&state.db).await {
    Ok(model) => {
      state.emit_drive_changed(auth.user_id(), "folders");
      Json(FolderDto::from(model)).into_response()
    }
    Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  }
}

/// `DELETE /api/folders/:id` — delete a folder tree (rows cascade; R2
/// objects removed best-effort first).
#[utoipa::path(
    delete,
    path = "/api/folders/{id}",
    operation_id = "drive.deleteFolder",
    tag = "drive",
    security(("session" = [])),
    params(("id" = String, Path, description = "Folder id")),
    responses(
        (status = 204, description = "Folder deleted"),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "Folder not found", body = ErrorBody),
    )
)]
pub async fn delete_folder(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
) -> Response {
  let folder = match owned_folder(&state.db, auth.user_id(), &id).await {
    Ok(f) => f,
    Err(e) => return e,
  };
  // Collect every folder id in the subtree (BFS over owned rows).
  let owned: Vec<folders::Model> = match folders::Entity::find()
    .filter(folders::Column::UserId.eq(auth.user_id().to_string()))
    .all(&state.db)
    .await
  {
    Ok(rows) => rows,
    Err(_) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  };
  let mut subtree = vec![folder.id.clone()];
  let mut i = 0;
  while i < subtree.len() {
    let current = subtree[i].clone();
    for f in &owned {
      if f.parent_id.as_deref() == Some(current.as_str()) {
        subtree.push(f.id.clone());
      }
    }
    i += 1;
  }
  // Best-effort R2 cleanup for files in the subtree.
  let contained: Vec<files::Model> = match files::Entity::find()
    .filter(files::Column::UserId.eq(auth.user_id().to_string()))
    .filter(files::Column::FolderId.is_in(subtree.clone()))
    .all(&state.db)
    .await
  {
    Ok(rows) => rows,
    Err(_) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  };
  for file in &contained {
    let _ = state
      .s3
      .delete_object()
      .bucket(&state.config.s3_bucket)
      .key(&file.s3_key)
      .send()
      .await;
  }
  let active: folders::ActiveModel = folder.into();
  match active.delete(&state.db).await {
    Ok(_) => {
      state.emit_drive_changed(auth.user_id(), "both");
      StatusCode::NO_CONTENT.into_response()
    }
    Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  }
}
