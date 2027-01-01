//! AI chat (RAG): persistent conversations + streaming agentic answers.
//!
//! - CRUD over `chats` (owner-scoped by Clerk `sub`).
//! - `POST /api/chats/:id/messages` streams SSE in Vercel AI SDK UI format
//!   (`text-start` / `text-delta` / `reasoning-delta` / `text-end`) for the
//!   Svelte `Chat` client. This route is intentionally **not** in OpenAPI
//!   (the TS client would mistype the event stream); register it via
//!   [`stream_router`].
//! - The agent gets document tools (`search_documents`, `find_files`,
//!   `read_document`, `read_around`, `list_folder`) plus `web_search`
//!   (OpenAI's hosted `web_search` tool, executed through a small grounding
//!   call on the Responses API — aisdk.rs only emits `function` tools, so the
//!   server tool rides inside our wrapper), plus `python`: OpenAI's hosted
//!   `code_interpreter`. For OpenAI chat models it is a native Responses tool
//!   that runs inside the model step; OpenRouter drops hosted tools, so there
//!   `python` is a function tool the server runs through a small OpenAI call
//!   (`run_python`). Either way figures are copied to R2 so they outlive the
//!   sandbox.
//! - The turn loop talks to the **Responses API** directly and runs every
//!   tool call in one step concurrently. OpenAI unprefixed model ids use
//!   `OPENAI_API_KEY`; namespaced OpenRouter ids (such as
//!   `anthropic/claude-haiku-5.5`) use OpenRouter's OpenAI-compatible
//!   Responses endpoint with `OPENROUTER_API_KEY`. Responses supports
//!   reasoning *and* function tools (Chat Completions forces
//!   `reasoning_effort: "none"` once function tools are present), and it is
//!   where the hosted `web_search` tool lives. aisdk 0.5.2 also awaits each
//!   tool before the next, and its Axum UI stream stubs tool-call ids, so
//!   text/reasoning/tool events are written here in the v7 UI protocol the
//!   Svelte client expects.
//! - Persistence: the user message is saved **before** streaming; the final
//!   assistant message (+ collected sources) is saved by
//!   `spawn_after_response` **after** completion — even if the client
//!   disconnects mid-stream the answer still lands in the DB. First-turn
//!   titles come from a small follow-up generation.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive};
use axum::response::{IntoResponse, Response, Sse};
use futures::stream::FuturesUnordered;
use futures::{SinkExt, StreamExt};
use sea_orm::{ActiveModelTrait, EntityTrait, Set};
use sea_orm::{DbBackend, FromQueryResult, Statement};
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use aisdk::core::DynamicModel;
use aisdk::providers::OpenAI;

use crate::utils::background::spawn_after_response;

use crate::auth::{AuthUser, ErrorBody, error_response};
use crate::entities::chats;
use crate::state::AppState;
use crate::utils::db::DbPool;
use crate::utils::limits::Metric;
use crate::utils::usage::{self, response_tokens};

/// OpenAI Responses API endpoint — used for the `web_search` grounding call
/// and for unprefixed OpenAI chat model ids.
const OPENAI_RESPONSES_URL: &str = "https://api.openai.com/v1/responses";

/// OpenRouter's OpenAI-compatible Responses API — used for namespaced
/// (`provider/model`) OpenRouter chat model ids.
const OPENROUTER_RESPONSES_URL: &str = "https://openrouter.ai/api/v1/responses";

/// OpenRouter model ids carry a `provider/` prefix; unprefixed ids are OpenAI.
fn uses_openrouter(model: &str) -> bool {
  model.contains('/')
}

/// Responses API endpoint for a chat model id.
fn responses_url(model: &str) -> &'static str {
  if uses_openrouter(model) {
    OPENROUTER_RESPONSES_URL
  } else {
    OPENAI_RESPONSES_URL
  }
}

/// API key matching the chat model's provider.
fn chat_api_key(config: &crate::utils::config::EnvConfig, model: &str) -> Option<String> {
  if uses_openrouter(model) {
    config.openrouter_api_key.clone()
  } else {
    config.openai_api_key.clone()
  }
}

/// Chat model is runtime-configured (`CHAT_MODEL`, default
/// `gpt-6-luna`): `DynamicModel` keeps any id working without
/// a typed SDK method (capabilities are still validated at request time).
fn chat_model(chat_model: &str, api_key: &str) -> Result<OpenAI<DynamicModel>, String> {
  OpenAI::<DynamicModel>::builder()
    .model_name(chat_model)
    .api_key(api_key)
    .build()
    .map_err(|e| format!("invalid chat model config: {e}"))
}

/// One stored transcript entry (`chats.messages` JSONB array items).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ChatMessageDto {
  /// `user` or `assistant`.
  pub role: String,
  pub content: String,
  /// Citations collected from tool results (empty for user messages).
  #[serde(default)]
  pub sources: Vec<ChatSourceDto>,
  /// Tool-call trace for this turn (empty for user messages).
  #[serde(default)]
  pub tool_calls: Vec<ChatToolCallDto>,
  /// Model reasoning for this turn. Omitted when the model did not think aloud.
  /// Legacy: newer turns keep reasoning inside `parts` instead.
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub reasoning: String,
  /// The assistant turn in stream order: reasoning, tool calls, and text
  /// interleaved as they happened. Empty for user messages and for turns
  /// saved before ordered parts existed (those use `reasoning` + `tool_calls`).
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub parts: Vec<ChatPartDto>,
  /// RFC 3339 timestamp.
  pub created_at: String,
}

/// One ordered piece of an assistant turn.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ChatPartDto {
  /// `text`, `reasoning`, or `tool`.
  pub kind: String,
  /// Text for `text` / `reasoning` parts.
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub text: String,
  /// The call for `tool` parts.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub tool: Option<ChatToolCallDto>,
}

/// A citation: an indexed document chunk or a web result.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ChatSourceDto {
  /// `doc` (indexed file) or `web`.
  pub kind: String,
  /// File name (doc) or page title (web).
  pub title: String,
  /// File id (doc) or URL (web).
  pub reference: String,
  /// Quoted page range for paged documents.
  pub pages: Option<String>,
  pub excerpt: Option<String>,
  /// Inline citation key the answer uses (`S3`, `W5`), unique per turn.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub marker: Option<String>,
}

/// A file the chat is limited to.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ScopedFile {
  pub id: String,
  pub name: String,
}

/// What a chat's document tools may see.
///
/// `kind` is `all` (whole library), `folder` (that folder and subfolders),
/// or `files` (only `file_ids`, 1–20). `folder_name` and `files` are filled
/// in on read so the UI can label chips; writes only need `kind` plus the id(s).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ChatScope {
  pub kind: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub folder_id: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub folder_name: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub file_ids: Vec<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub files: Vec<ScopedFile>,
}

impl Default for ChatScope {
  fn default() -> Self {
    Self {
      kind: "all".into(),
      folder_id: None,
      folder_name: None,
      file_ids: Vec::new(),
      files: Vec::new(),
    }
  }
}

/// Full chat with transcript.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ChatDto {
  pub id: String,
  pub title: String,
  pub messages: Vec<ChatMessageDto>,
  pub scope: ChatScope,
  pub created_at: String,
  pub updated_at: String,
  /// The assistant reply still being written (after a reload, the server
  /// keeps going). Absent when no reply is running.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub live_turn: Option<ChatMessageDto>,
}

/// Chat list row (no transcript).
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ChatListItemDto {
  pub id: String,
  pub title: String,
  pub message_count: i64,
  pub created_at: String,
  pub updated_at: String,
}

/// One page of the chat history.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ChatListPageDto {
  pub items: Vec<ChatListItemDto>,
  /// Chats matching the filter, across all pages.
  pub total: i64,
  pub has_more: bool,
}

/// `GET /api/chats` query.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListChatsQuery {
  /// Matches titles and message text (case-insensitive).
  #[serde(default)]
  pub q: Option<String>,
  /// Page size, 1–50. Default 20.
  #[serde(default)]
  pub limit: Option<u64>,
  /// Rows to skip. Default 0.
  #[serde(default)]
  pub offset: Option<u64>,
}

/// `PATCH /api/chats/:id` body.
#[derive(Debug, Deserialize, ToSchema)]
pub struct RenameChatBody {
  /// 1–255 chars (trimmed).
  pub title: String,
}

/// `POST /api/chats` body. Omitted scope means the whole library.
#[derive(Debug, Deserialize, ToSchema, Default)]
pub struct CreateChatBody {
  pub scope: Option<ChatScope>,
}

/// `PATCH /api/chats/:id/scope` body.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SetChatScopeBody {
  pub scope: ChatScope,
}

// `POST /api/chats/:id/messages` — one agentic turn, streamed as SSE.
//
// The body is the UI-message payload from the Svelte `Chat` transport.
// Only the latest user text is used; history is loaded from the DB.
// Tool, reasoning, and source parts are ignored here — aisdk's
// `VercelUIRequest` requires `text` on every part and rejects follow-ups.

fn parse_messages(raw: &serde_json::Value) -> Vec<ChatMessageDto> {
  serde_json::from_value(raw.clone()).unwrap_or_default()
}

fn parse_scope(raw: &serde_json::Value) -> ChatScope {
  serde_json::from_value(raw.clone()).unwrap_or_default()
}

fn doc_scope_of(raw: &serde_json::Value) -> crate::utils::scope::DocScope {
  let scope = parse_scope(raw);
  match scope.kind.as_str() {
    "folder" => crate::utils::scope::DocScope::folder(scope.folder_id.unwrap_or_default()),
    "files" => crate::utils::scope::DocScope::files(scope.file_ids),
    _ => crate::utils::scope::DocScope::all(),
  }
}

async fn validate_scope(
  db: &DbPool,
  user_id: &str,
  scope: ChatScope,
) -> Result<serde_json::Value, String> {
  match scope.kind.as_str() {
    "all" | "" => Ok(serde_json::json!({ "kind": "all" })),
    "folder" => {
      let id = scope.folder_id.unwrap_or_default().trim().to_string();
      if id.is_empty() {
        return Err("folder_id is required".to_string());
      }
      let stmt = Statement::from_sql_and_values(
        DbBackend::Postgres,
        r#"SELECT "id" FROM "folders" WHERE "id" = $1 AND "userId" = $2"#,
        vec![id.clone().into(), user_id.to_string().into()],
      );
      #[derive(Debug, FromQueryResult)]
      struct IdRow {
        #[allow(dead_code)]
        id: String,
      }
      IdRow::find_by_statement(stmt)
        .one(db)
        .await
        .map_err(|e| format!("folder lookup failed: {e}"))?
        .ok_or_else(|| "folder not found".to_string())?;
      Ok(serde_json::json!({ "kind": "folder", "folder_id": id }))
    }
    "files" => {
      let mut ids = Vec::new();
      for id in scope.file_ids {
        let id = id.trim().to_string();
        if id.is_empty() || ids.contains(&id) {
          continue;
        }
        ids.push(id);
      }
      if ids.is_empty() {
        return Err("select at least one file".to_string());
      }
      if ids.len() > 20 {
        return Err("select at most 20 files".to_string());
      }
      let stmt = Statement::from_sql_and_values(
        DbBackend::Postgres,
        r#"SELECT "id" FROM "files" WHERE "userId" = $1 AND "id" IN (SELECT jsonb_array_elements_text($2::jsonb))"#,
        vec![
          user_id.to_string().into(),
          crate::utils::scope::DocScope::files(ids.clone()).file_ids_value(),
        ],
      );
      #[derive(Debug, FromQueryResult)]
      struct IdRow {
        #[allow(dead_code)]
        id: String,
      }
      let rows = IdRow::find_by_statement(stmt)
        .all(db)
        .await
        .map_err(|e| format!("file lookup failed: {e}"))?;
      if rows.len() != ids.len() {
        return Err("one or more files were not found".to_string());
      }
      Ok(serde_json::json!({ "kind": "files", "file_ids": ids }))
    }
    other => Err(format!(
      "scope kind must be all, folder, or files (got {other})"
    )),
  }
}

async fn scope_view(db: &DbPool, user_id: &str, raw: &serde_json::Value) -> ChatScope {
  let mut scope = parse_scope(raw);
  match scope.kind.as_str() {
    "folder" => {
      if let Some(id) = scope.folder_id.clone() {
        let stmt = Statement::from_sql_and_values(
          DbBackend::Postgres,
          r#"SELECT "name" FROM "folders" WHERE "id" = $1 AND "userId" = $2"#,
          vec![id.into(), user_id.to_string().into()],
        );
        #[derive(Debug, FromQueryResult)]
        struct NameRow {
          name: String,
        }
        scope.folder_name = NameRow::find_by_statement(stmt)
          .one(db)
          .await
          .ok()
          .flatten()
          .map(|row| row.name);
      }
    }
    "files" => {
      if !scope.file_ids.is_empty() {
        let stmt = Statement::from_sql_and_values(
          DbBackend::Postgres,
          r#"SELECT "id", "name" FROM "files"
             WHERE "userId" = $1
               AND "id" IN (SELECT jsonb_array_elements_text($2::jsonb))
             ORDER BY "name""#,
          vec![
            user_id.to_string().into(),
            crate::utils::scope::DocScope::files(scope.file_ids.clone()).file_ids_value(),
          ],
        );
        #[derive(Debug, FromQueryResult)]
        struct NameRow {
          id: String,
          name: String,
        }
        scope.files = NameRow::find_by_statement(stmt)
          .all(db)
          .await
          .unwrap_or_default()
          .into_iter()
          .map(|row| ScopedFile {
            id: row.id,
            name: row.name,
          })
          .collect();
      }
    }
    _ => {}
  }
  scope
}

async fn scope_note(db: &DbPool, user_id: &str, raw: &serde_json::Value) -> String {
  let scope = scope_view(db, user_id, raw).await;
  match scope.kind.as_str() {
    "folder" => {
      let name = scope
        .folder_name
        .as_deref()
        .unwrap_or("the selected folder");
      format!(
        "Scope: this conversation's document tools are limited to the folder \"{name}\" and its subfolders. Do not look at other files. web_search is still the live web."
      )
    }
    "files" => {
      let names = if scope.files.is_empty() {
        scope.file_ids.join(", ")
      } else {
        scope
          .files
          .iter()
          .map(|f| format!("\"{}\"", f.name))
          .collect::<Vec<_>>()
          .join(", ")
      };
      format!(
        "Scope: this conversation's document tools are limited to these files only: {names}. Do not look at other files. web_search is still the live web."
      )
    }
    _ => String::new(),
  }
}

/// How long presigned figure links stay valid. The dialog refetches the
/// transcript after every turn, so this only has to outlive one open session.
const IMAGE_PRESIGN_SECS: u64 = 12 * 60 * 60;

/// R2 prefix for one chat's figures (deleted with the chat).
fn chat_media_prefix(user_id: &str, chat_id: &str) -> String {
  format!("chat-media/{user_id}/{chat_id}/")
}

/// Fill `url` on every stored figure with a fresh presigned link.
async fn presign_images(state: &AppState, messages: &mut [ChatMessageDto]) {
  for message in messages.iter_mut() {
    let calls = message
      .parts
      .iter_mut()
      .filter_map(|p| p.tool.as_mut())
      .chain(message.tool_calls.iter_mut());
    for call in calls {
      for image in call.images.iter_mut().filter(|i| !i.key.is_empty()) {
        image.url = crate::utils::s3::presign_get(
          &state.s3,
          &state.config.s3_bucket,
          &image.key,
          IMAGE_PRESIGN_SECS,
        )
        .await
        .unwrap_or_default();
      }
    }
  }
}

async fn to_dto(state: &AppState, model: chats::Model) -> ChatDto {
  let user_id = model.user_id.clone();
  let raw_scope = model.scope.clone();
  let mut messages = parse_messages(&model.messages);
  presign_images(state, &mut messages).await;
  let mut live = super::chat_live::fresh_message(model.live_turn.as_ref())
    .into_iter()
    .collect::<Vec<_>>();
  presign_images(state, &mut live).await;
  ChatDto {
    id: model.id,
    title: model.title,
    messages,
    live_turn: live.pop(),
    scope: scope_view(&state.db, &user_id, &raw_scope).await,
    created_at: model.created_at.to_rfc3339(),
    updated_at: model.updated_at.to_rfc3339(),
  }
}

async fn owned_chat(db: &DbPool, user_id: &str, chat_id: &str) -> Result<chats::Model, Response> {
  let chat = chats::Entity::find_by_id(chat_id)
    .one(db)
    .await
    .map_err(|_| error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
  match chat {
    Some(c) if c.user_id == user_id => Ok(c),
    _ => Err(error_response(StatusCode::NOT_FOUND, "chat not found")),
  }
}

/// Chat CRUD routes with OpenAPI registration (streaming turn lives in
/// [`stream_router`] and stays out of the generated TS client).
pub fn openapi_router() -> OpenApiRouter<AppState> {
  OpenApiRouter::new()
    .routes(routes!(create_chat))
    .routes(routes!(list_chats))
    .routes(routes!(get_chat))
    .routes(routes!(rename_chat))
    .routes(routes!(regenerate_title))
    .routes(routes!(stop_reply))
    .routes(routes!(set_chat_scope))
    .routes(routes!(delete_chat))
}

/// Streaming turn route (SSE, Vercel AI SDK UI protocol).
pub fn stream_router(state: AppState) -> axum::Router {
  use crate::auth::AuthUser as _AuthUser;
  let _ = _AuthUser;
  axum::Router::new()
    .route(
      "/api/chats/{id}/messages",
      axum::routing::post(send_message),
    )
    .with_state(state)
}

/// `POST /api/chats` — start a conversation.
#[utoipa::path(
    post,
    path = "/api/chats",
    operation_id = "chat.createChat",
    tag = "chat",
    security(("bearer" = [])),
    request_body(content = CreateChatBody, description = "Optional document scope", content_type = "application/json"),
    responses(
        (status = 201, description = "Chat created", body = ChatDto),
        (status = 400, description = "Invalid scope", body = ErrorBody),
        (status = 401, description = "Not authenticated", body = ErrorBody),
    )
)]
pub async fn create_chat(
  State(state): State<AppState>,
  auth: AuthUser,
  body: Option<Json<CreateChatBody>>,
) -> Response {
  let requested = body.and_then(|Json(b)| b.scope).unwrap_or_default();
  let scope = match validate_scope(&state.db, auth.user_id(), requested).await {
    Ok(scope) => scope,
    Err(e) => return error_response(StatusCode::BAD_REQUEST, e),
  };
  let row = chats::ActiveModel {
    id: Set(crate::utils::id::new_id()),
    user_id: Set(auth.user_id().to_string()),
    title: Set(DEFAULT_TITLE.to_string()),
    messages: Set(serde_json::Value::Array(vec![])),
    scope: Set(scope),
    ..Default::default()
  };
  match row.insert(&state.db).await {
    Ok(model) => (StatusCode::CREATED, Json(to_dto(&state, model).await)).into_response(),
    Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  }
}

/// `GET /api/chats` — one page of conversations (newest activity first, no
/// transcripts), optionally filtered by title or message text.
#[utoipa::path(
    get,
    path = "/api/chats",
    operation_id = "chat.listChats",
    tag = "chat",
    security(("bearer" = [])),
    params(ListChatsQuery),
    responses(
        (status = 200, description = "Chats", body = ChatListPageDto),
        (status = 401, description = "Not authenticated", body = ErrorBody),
    )
)]
pub async fn list_chats(
  State(state): State<AppState>,
  auth: AuthUser,
  axum::extract::Query(query): axum::extract::Query<ListChatsQuery>,
) -> Response {
  let limit = query.limit.unwrap_or(20).clamp(1, 50);
  let offset = query.offset.unwrap_or(0).min(100_000);
  let needle = query.q.as_deref().map(str::trim).unwrap_or("").to_string();
  let pattern = ilike_contains(&needle);

  #[derive(Debug, FromQueryResult)]
  struct Row {
    id: String,
    title: String,
    message_count: i64,
    created_at: chrono::DateTime<chrono::FixedOffset>,
    updated_at: chrono::DateTime<chrono::FixedOffset>,
    total: i64,
  }
  // Message text is matched per message (`content` only), not on the raw
  // JSON, so tool output and ids never produce false hits.
  let stmt = Statement::from_sql_and_values(
    DbBackend::Postgres,
    r#"
SELECT
  c."id",
  c."title",
  jsonb_array_length(c."messages")::bigint AS "message_count",
  c."createdAt" AS "created_at",
  c."updatedAt" AS "updated_at",
  COUNT(*) OVER ()::bigint AS "total"
FROM "chats" c
WHERE c."userId" = $1
  AND (
    $2 = ''
    OR c."title" ILIKE $3
    OR EXISTS (
      SELECT 1 FROM jsonb_array_elements(c."messages") m
      WHERE m->>'content' ILIKE $3
    )
  )
ORDER BY c."updatedAt" DESC, c."id" DESC
LIMIT $4 OFFSET $5
"#,
    vec![
      auth.user_id().to_string().into(),
      needle.clone().into(),
      pattern.into(),
      (limit as i64).into(),
      (offset as i64).into(),
    ],
  );
  match Row::find_by_statement(stmt).all(&state.db).await {
    Ok(rows) => {
      let total = rows.first().map(|r| r.total).unwrap_or(0);
      let items: Vec<ChatListItemDto> = rows
        .into_iter()
        .map(|r| ChatListItemDto {
          id: r.id,
          title: r.title,
          message_count: r.message_count,
          created_at: r.created_at.to_rfc3339(),
          updated_at: r.updated_at.to_rfc3339(),
        })
        .collect();
      let has_more = (offset as i64) + (items.len() as i64) < total;
      Json(ChatListPageDto {
        items,
        total,
        has_more,
      })
      .into_response()
    }
    Err(e) => {
      eprintln!("list chats failed: {e}");
      error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error")
    }
  }
}

/// `GET /api/chats/:id` — full transcript.
#[utoipa::path(
    get,
    path = "/api/chats/{id}",
    operation_id = "chat.getChat",
    tag = "chat",
    security(("bearer" = [])),
    params(("id" = String, Path, description = "Chat id")),
    responses(
        (status = 200, description = "Chat", body = ChatDto),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "Chat not found", body = ErrorBody),
    )
)]
pub async fn get_chat(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
) -> Response {
  match owned_chat(&state.db, auth.user_id(), &id).await {
    Ok(chat) => Json(to_dto(&state, chat).await).into_response(),
    Err(e) => e,
  }
}

/// `PATCH /api/chats/:id` — rename.
#[utoipa::path(
    patch,
    path = "/api/chats/{id}",
    operation_id = "chat.renameChat",
    tag = "chat",
    security(("bearer" = [])),
    params(("id" = String, Path, description = "Chat id")),
    request_body = RenameChatBody,
    responses(
        (status = 200, description = "Renamed chat", body = ChatDto),
        (status = 400, description = "Invalid title", body = ErrorBody),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "Chat not found", body = ErrorBody),
    )
)]
pub async fn rename_chat(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
  Json(body): Json<RenameChatBody>,
) -> Response {
  let title = body.title.trim().to_string();
  if title.is_empty() || title.chars().count() > 255 {
    return error_response(StatusCode::BAD_REQUEST, "title must be 1-255 characters");
  }
  let chat = match owned_chat(&state.db, auth.user_id(), &id).await {
    Ok(c) => c,
    Err(e) => return e,
  };
  let mut active: chats::ActiveModel = chat.into();
  active.title = Set(title);
  match active.update(&state.db).await {
    Ok(model) => Json(to_dto(&state, model).await).into_response(),
    Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  }
}

/// `PATCH /api/chats/:id/scope` — limit later answers to a folder or files.
#[utoipa::path(
    patch,
    path = "/api/chats/{id}/scope",
    operation_id = "chat.setChatScope",
    tag = "chat",
    security(("bearer" = [])),
    params(("id" = String, Path, description = "Chat id")),
    request_body = SetChatScopeBody,
    responses(
        (status = 200, description = "Updated chat", body = ChatDto),
        (status = 400, description = "Invalid scope", body = ErrorBody),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "Chat not found", body = ErrorBody),
    )
)]
pub async fn set_chat_scope(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
  Json(body): Json<SetChatScopeBody>,
) -> Response {
  let chat = match owned_chat(&state.db, auth.user_id(), &id).await {
    Ok(c) => c,
    Err(e) => return e,
  };
  let scope = match validate_scope(&state.db, auth.user_id(), body.scope).await {
    Ok(scope) => scope,
    Err(e) => return error_response(StatusCode::BAD_REQUEST, e),
  };
  let mut active: chats::ActiveModel = chat.into();
  active.scope = Set(scope);
  match active.update(&state.db).await {
    Ok(model) => Json(to_dto(&state, model).await).into_response(),
    Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  }
}

/// `DELETE /api/chats/:id` — delete a conversation.
#[utoipa::path(
    delete,
    path = "/api/chats/{id}",
    operation_id = "chat.deleteChat",
    tag = "chat",
    security(("bearer" = [])),
    params(("id" = String, Path, description = "Chat id")),
    responses(
        (status = 204, description = "Chat deleted"),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "Chat not found", body = ErrorBody),
    )
)]
pub async fn delete_chat(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
) -> Response {
  let chat = match owned_chat(&state.db, auth.user_id(), &id).await {
    Ok(c) => c,
    Err(e) => return e,
  };
  let prefix = chat_media_prefix(&chat.user_id, &chat.id);
  let active: chats::ActiveModel = chat.into();
  match active.delete(&state.db).await {
    Ok(_) => {
      // Best-effort figure cleanup; never blocks or fails the delete.
      let s3 = state.s3.clone();
      let bucket = state.config.s3_bucket.clone();
      spawn_after_response(async move {
        if let Err(e) = crate::utils::s3::delete_prefix(&s3, &bucket, &prefix).await {
          eprintln!("chat media cleanup failed for {prefix}: {e}");
        }
      });
      StatusCode::NO_CONTENT.into_response()
    }
    Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  }
}

// ---------------------------------------------------------------------------
// Agentic turn (streaming)
// ---------------------------------------------------------------------------

const SYSTEM_PROMPT: &str = r#"You are a helpful assistant inside the user's personal document drive.
You work as a friendly chatbot, a research agent over the live web, and a
file assistant that can find, open, and read their documents.

Your tools (several may run in the same step):
- find_files: lookup by file name. Use when the user names a document.
- list_folder: browse a folder (omit folder_id for the drive root).
- search_documents: semantic + keyword search. Hits are marked [S1], [S2], …
  and include file_id, chunk_id, file name, and page.
- read_document: read one file by file_id, in order. Optional page, or offset
  (chunk_index) to continue. Use this when a snippet is not enough.
- read_around: read the chunks next to a search hit (file_id + chunk_id, or a page).
- web_search: live web. Results are marked [W1], [W2], … with titles and URLs.
- python (code interpreter): a sandboxed Python 3 runtime with numpy, pandas,
  scipy, sympy, matplotlib, seaborn, and other common data libraries. No
  internet access and no access to the drive. State (variables, files) carries
  over between calls in this conversation while the sandbox is alive.

How to work:
- Pleasantries and follow-ups answerable from the conversation need no tools.
- For their documents: find or search first, then read the file or the
  surrounding chunks before you answer. If a search is empty, try one
  rephrased query, or find_files when they named a file.
- For current events or facts the documents do not contain, call web_search.
  You may search documents and the web in the same step.
- If a file is still indexing or has no text, say so. Do not invent passages.

When to use python (prefer it over mental math):
- Any calculation where a wrong digit matters: arithmetic beyond a step or
  two, percentages, compound interest, unit conversions, dates and durations,
  statistics, big numbers, or checking a formula numerically.
- Data work: aggregating, filtering, sorting, or comparing numbers and tables
  taken from documents, web results, or the user's message.
- Charts: whenever a plot, graph, or chart would help, or the user asks for
  one, draw it with matplotlib and call plt.show(). Every figure you show is
  displayed to the user in the chat automatically.
- Symbolic math (sympy), equation solving, simulations, and quick
  verification of an answer you derived by hand.
- Not for simple facts, prose, or tiny sums you can do reliably.

How to use python:
- The sandbox cannot read the user's drive. Read the data with the document
  tools first, then put the needed values into the code as literals.
- Print the results you will rely on; read them back before answering.
- Charts: one clear figure per question unless more are asked for. Set a
  title, labelled axes with units, and a legend when there are several
  series; use plt.tight_layout(). Keep labels readable (figsize about 8x5).
- Never put sandbox paths, sandbox: links, or markdown images in the answer;
  refer to "the chart above" instead. Files saved in the sandbox are not
  downloadable by the user, so show results as printed output or figures.
- If the code errors, fix it and run it again rather than guessing.
- In the answer, state the computed results in prose (with math formatting);
  do not paste the code unless the user asks for it.

Answer rules (an empty final message is a failure):
- Always finish with a final text answer, even when tools return nothing.
- Ground factual claims in tool output or the conversation. Never invent
  file names, page numbers, URLs, or quotes.
- Cite document hits inline as [S1], [S2], … and web results as [W1], [W2], …
  using the markers from the tool output, placed next to the claim.

Write the final answer in concise GitHub-flavored markdown:
- Lead with the answer in one or two short sentences.
- Short paragraphs. A list only when you are enumerating several items.
- A heading only when the answer has two or more distinct sections. Use ##.
- Bold a file name or key term sparingly. Do not bold whole sentences.
- Do not wrap the answer in a code fence. Do not use HTML.
- A scope note after these rules, when present, limits document tools to that
  folder or those files. web_search is still the live web.

Math (rendered with KaTeX; anything outside delimiters shows as raw text):
- Use ONLY two delimiters: $...$ for inline math and $$...$$ for display math.
  Never use \( \), \[ \], or ```latex / ```math fences.
- Inline math stays on one line, with no space just inside the dollars:
  write $E = mc^{2}$, not $ E = mc^2 $. Put every symbol, variable, and
  formula in math, even single ones like $x$ or $\alpha$.
- Display math: an empty line, then $$ alone on its own line, the formula,
  $$ alone on its own line, then an empty line. Exactly this shape:

  The Jacobian is:

  $$
  J_f(x,y)=\begin{pmatrix} 2xy & x^{2} \\ 3x^{2}+2x & 3xy^{2} \end{pmatrix}
  $$

- Any \begin{...} environment (matrix, cases, aligned) must be display math.
  Use aligned (not align or equation) for multi-line derivations.
- Only KaTeX-supported commands. Use \text{...} for words inside math and
  \lvert x \rvert or \mid (never a bare |) inside markdown tables.
- Write money as "USD 5" or "5 dollars", never with a bare $ sign.

Diagrams (rendered with Mermaid in a narrow chat panel, about 600px wide):
- Draw a diagram only when it explains structure better than prose: a
  process, hierarchy, timeline, state machine, or relationships.
- Put it in a ```mermaid fence. Prefer `flowchart TD` (top-down). Never use
  LR for more than 3 nodes in a row — wide diagrams become unreadably small.
- Keep it compact: at most ~12 nodes, at most 3 nodes side by side.
  Labels of 1–4 words in double quotes, e.g. A["Upload file"]. Break longer
  labels with <br/>. Use subgraphs to group, not to widen.
- Valid Mermaid syntax only: no parentheses or colons in unquoted labels, no
  styling or classDef, no %%{init}%% directives.
- Also supported: sequenceDiagram (≤ 4 participants), stateDiagram-v2,
  timeline, mindmap, pie, erDiagram. Explain the diagram in one sentence."#;

/// Shared state for the tools on one turn.
#[derive(Clone)]
struct ToolCtx {
  db: DbPool,
  user_id: String,
  /// Key for OpenAI-hosted embeddings and web search.
  openai_api_key: String,
  /// Key for the chat model's provider (OpenAI or OpenRouter).
  chat_api_key: String,
  embedding_model: String,
  web_search_model: String,
  sources: Arc<Mutex<Vec<ChatSourceDto>>>,
  /// Live tool-call trace, flushed to SSE by the stream task.
  events: Arc<Mutex<Vec<ToolEvent>>>,
  notify: Arc<tokio::sync::Notify>,
  /// Document limit for this turn. `all` leaves search unrestricted.
  scope: crate::utils::scope::DocScope,
  /// Figure storage for `python` calls.
  s3: crate::utils::s3::S3Client,
  bucket: String,
  chat_id: String,
  /// Code-interpreter container to reuse (keeps Python state across steps
  /// and turns). `None` lets OpenAI create one.
  container: Arc<Mutex<Option<String>>>,
  /// Citation markers handed out this turn, keyed by what they point at
  /// (`chunk:<id>`, `url:<url>`). Numbering runs across every tool call in
  /// the turn, so `[W5]` means one source even after several searches.
  markers: Arc<Mutex<std::collections::HashMap<String, String>>>,
  /// Set when the user presses Stop (seen via `chat_live`).
  stop: Arc<std::sync::atomic::AtomicBool>,
  /// The user's timezone (from the browser), for `get_current_time`.
  timezone: chrono_tz::Tz,
  /// Limited tools this reply may still use.
  allowed: AllowedTools,
  /// Limited tools this reply has used, and how often.
  paid_uses: Arc<Mutex<std::collections::HashMap<Metric, usize>>>,
}

/// Daily-limited tools, decided once when a reply starts. The limits count
/// replies that use a tool, not calls: one question often takes several.
#[derive(Clone, Copy)]
struct AllowedTools {
  web: bool,
  python: bool,
}

impl AllowedTools {
  async fn check(state: &AppState, user_id: &str) -> Self {
    let limits = &state.config.limits;
    let (web, python) = tokio::join!(
      usage::require_left(&state.db, limits, user_id, Metric::WebSearches),
      usage::require_left(&state.db, limits, user_id, Metric::PythonRuns),
    );
    Self {
      web: web.is_ok(),
      python: python.is_ok(),
    }
  }

  /// Prompt line for tools that are missing, so the model can say why.
  fn note(self) -> Option<&'static str> {
    match (self.web, self.python) {
      (true, true) => None,
      (false, true) => Some(
        "The user has used up web search for today, so web_search is not available in this reply. If the answer needs it, say so and mention it comes back at midnight UTC.",
      ),
      (true, false) => Some(
        "The user has used up Python for today, so python is not available in this reply. Work without it, and if the answer needs it, say so and mention it comes back at midnight UTC.",
      ),
      (false, false) => Some(
        "The user has used up web search and Python for today, so web_search and python are not available in this reply. If the answer needs them, say so and mention they come back at midnight UTC.",
      ),
    }
  }
}

/// Web searches one reply may make (each is a paid call of its own).
const MAX_WEB_SEARCHES_PER_REPLY: usize = 6;

/// One tool invocation for the live trace + persisted transcript.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ChatToolCallDto {
  pub name: String,
  /// One-line hint for the collapsed row (usually the query).
  pub input: String,
  /// Full tool arguments as JSON.
  #[serde(default)]
  pub arguments: serde_json::Value,
  /// `running` (live only), `done`, or `error`.
  pub status: String,
  /// Tool result or error text.
  #[serde(default)]
  pub output: Option<String>,
  /// Provider call id (matches the streamed `toolCallId`).
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub call_id: String,
  /// Wall-clock run time.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub duration_ms: Option<u64>,
  /// Figures produced by a `python` (code interpreter) call.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub images: Vec<ChatImageDto>,
}

/// A figure a `python` call rendered (e.g. a matplotlib plot).
///
/// Stored in R2 under `key`; `url` is a short-lived presigned link filled in
/// on every read (and on the live stream). When the upload failed, the image
/// is kept inline as a `data:` URL in `url` and `key` is empty.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ChatImageDto {
  pub id: String,
  /// e.g. `image/png`.
  pub media_type: String,
  /// R2 object key. Empty for inline images.
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub key: String,
  /// Displayable URL (presigned R2 link or `data:` URL).
  #[serde(default)]
  pub url: String,
}

type ToolEvent = ChatToolCallDto;

impl ToolCtx {
  /// Count a use of a limited tool. The first one in a reply counts against
  /// the user's daily limit; every one counts against the server budget.
  /// Returns how often this reply has used it.
  async fn count_paid_use(&self, metric: Metric, tokens: i64) -> usize {
    let n = match self.paid_uses.lock() {
      Ok(mut uses) => {
        let n = uses.entry(metric).or_insert(0);
        *n += 1;
        *n
      }
      Err(_) => 1,
    };
    if n == 1 {
      usage::record(&self.db, &self.user_id, metric).await;
    }
    usage::add_global_tokens(&self.db, tokens).await;
    n
  }

  async fn add_tokens(&self, tokens: i64) {
    usage::add_chat_tokens(&self.db, &self.user_id, tokens).await;
  }

  fn stopped(&self) -> bool {
    self.stop.load(std::sync::atomic::Ordering::Relaxed)
  }

  /// Resolves once Stop is requested (cancels tool calls in flight).
  async fn wait_stopped(&self) {
    while !self.stopped() {
      tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
  }

  /// Turn-wide citation marker (`S1`, `W3`) for `key`; the same key always
  /// gets the same marker.
  fn marker(&self, prefix: &str, key: &str) -> String {
    match self.markers.lock() {
      Ok(mut guard) => assign_marker(&mut guard, prefix, key),
      Err(_) => format!("{prefix}?"),
    }
  }

  /// Record a citation. Returns whether it was newly stored (deduped by
  /// marker, else by reference; cap 40).
  fn push_source(&self, source: ChatSourceDto) -> bool {
    let Ok(mut guard) = self.sources.lock() else {
      return false;
    };
    let duplicate = guard.iter().any(|s| match (&s.marker, &source.marker) {
      (Some(a), Some(b)) => a == b,
      (None, None) => s.kind == source.kind && s.reference == source.reference,
      _ => false,
    });
    if guard.len() >= 40 || duplicate {
      return false;
    }
    guard.push(source);
    true
  }

  /// Record a tool start; returns the event index for `finish_event`.
  fn start_event(
    &self,
    call_id: &str,
    name: &str,
    input: &str,
    arguments: serde_json::Value,
  ) -> usize {
    let idx = if let Ok(mut guard) = self.events.lock() {
      let idx = guard.len();
      guard.push(ChatToolCallDto {
        name: name.to_string(),
        input: snippet(input, 180),
        arguments,
        status: "running".to_string(),
        output: None,
        call_id: call_id.to_string(),
        duration_ms: None,
        images: Vec::new(),
      });
      idx
    } else {
      0
    };
    self.notify.notify_one();
    idx
  }

  /// Replace a running call's arguments (code-interpreter code arrives after
  /// the call starts).
  fn set_event_input(&self, idx: usize, input: &str, arguments: serde_json::Value) {
    if let Ok(mut guard) = self.events.lock()
      && let Some(ev) = guard.get_mut(idx)
    {
      ev.input = snippet(input, 180);
      ev.arguments = arguments;
    }
  }

  fn set_event_images(&self, idx: usize, images: Vec<ChatImageDto>) {
    if let Ok(mut guard) = self.events.lock()
      && let Some(ev) = guard.get_mut(idx)
    {
      ev.images = images;
    }
  }

  fn container_id(&self) -> Option<String> {
    self.container.lock().ok().and_then(|g| g.clone())
  }

  fn set_container(&self, id: Option<String>) {
    if let Ok(mut guard) = self.container.lock() {
      *guard = id;
    }
  }

  /// Record a tool finish. Output is capped so a transcript stays readable.
  fn finish_event(&self, idx: usize, result: &Result<String, String>, duration_ms: u64) {
    if let Ok(mut guard) = self.events.lock()
      && let Some(ev) = guard.get_mut(idx)
    {
      ev.duration_ms = Some(duration_ms);
      match result {
        Ok(text) => {
          ev.status = "done".to_string();
          ev.output = Some(clip(text, 12_000));
        }
        Err(e) => {
          ev.status = "error".to_string();
          ev.output = Some(clip(e, 2_000));
        }
      }
    }
    self.notify.notify_one();
  }

  fn tool_calls(&self) -> Vec<ChatToolCallDto> {
    self
      .events
      .lock()
      .map(|g| {
        g.iter()
          .map(|e| ChatToolCallDto {
            // A call still "running" when the turn ends was cut off.
            status: if e.status == "running" {
              "error".to_string()
            } else {
              e.status.clone()
            },
            output: if e.status == "running" {
              Some("Interrupted before the tool finished.".to_string())
            } else {
              e.output.clone()
            },
            // Presigned links expire; reads re-sign from `key`.
            images: e
              .images
              .iter()
              .map(|i| ChatImageDto {
                url: if i.key.is_empty() {
                  i.url.clone()
                } else {
                  String::new()
                },
                ..i.clone()
              })
              .collect(),
            ..e.clone()
          })
          .collect()
      })
      .unwrap_or_default()
  }
}

#[derive(Debug, FromQueryResult)]
struct RagRow {
  file_id: String,
  file_name: String,
  chunk_id: i32,
  page_start: Option<i32>,
  page_end: Option<i32>,
  content: String,
  vec_score: Option<f64>,
  #[allow(dead_code)]
  score: f64,
}

fn page_label(start: Option<i32>, end: Option<i32>) -> Option<String> {
  match (start, end) {
    (Some(s), Some(e)) if s == e => Some(format!("p. {s}")),
    (Some(s), Some(e)) => Some(format!("pp. {s}–{e}")),
    (Some(s), None) => Some(format!("p. {s}")),
    _ => None,
  }
}

fn snippet(content: &str, len: usize) -> String {
  let clean = content.split_whitespace().collect::<Vec<_>>().join(" ");
  if clean.chars().count() > len {
    format!("{}…", clean.chars().take(len).collect::<String>())
  } else {
    clean
  }
}

/// Length cap that keeps line breaks, so stored tool output still renders.
fn clip(content: &str, len: usize) -> String {
  let trimmed = content.trim();
  if trimmed.chars().count() > len {
    format!("{}…", trimmed.chars().take(len).collect::<String>())
  } else {
    trimmed.to_string()
  }
}

/// Hybrid retrieval shared by the `search_documents` tool: embed the query,
/// rank chunks by `0.5·fts + 0.5·vector` (FTS-only fallback when embeddings
/// are unavailable), return formatted context + sources.
///
/// The similarity floor is [`search::DEFAULT_THRESHOLD`], the same value the
/// `/api/search` endpoint uses, so the assistant and the search dialog agree
/// on what counts as a semantic match.
async fn retrieve_docs(
  ctx: &ToolCtx,
  raw_query: &str,
) -> Result<(String, Vec<ChatSourceDto>), String> {
  let query = raw_query.trim().to_string();
  if query.is_empty() {
    return Err("query must not be empty".to_string());
  }
  // Embed the query; without an embedding this degrades to keyword search.
  let vec_literal: Option<String> =
    match crate::utils::embeddings::embed_query(&ctx.openai_api_key, &ctx.embedding_model, &query)
      .await
    {
      Ok(v) => Some(format!(
        "[{}]",
        v.iter()
          .map(ToString::to_string)
          .collect::<Vec<_>>()
          .join(",")
      )),
      Err(e) => {
        eprintln!("chat retrieval embedding failed, FTS fallback: {e}");
        None
      }
    };
  let has_vec = vec_literal.is_some();
  let sql = format!(
    r#"
SELECT
  f."id" AS "file_id",
  f."name" AS "file_name",
  c."id" AS "chunk_id",
  c."pageStart" AS "page_start",
  c."pageEnd" AS "page_end",
  c."content" AS "content",
  CASE WHEN $2 THEN (1 - (c."embedding" <=> $3::vector))::double precision ELSE NULL END AS "vec_score",
  (
    COALESCE(ts_rank(c."tsv", plainto_tsquery('english', $1)), 0) * 0.5
    + COALESCE(
        CASE WHEN $2 THEN (1 - (c."embedding" <=> $3::vector))::double precision ELSE NULL END,
        0
      ) * 0.5
  ) AS "score"
FROM "file_chunks" c
JOIN "files" f ON f."id" = c."fileId"
WHERE f."userId" = $4
  AND (
    c."tsv" @@ plainto_tsquery('english', $1)
    OR ($2 AND c."embedding" IS NOT NULL
      AND (1 - (c."embedding" <=> $3::vector))::double precision >= {MIN_SIMILARITY})
  )
{scope}ORDER BY "score" DESC
LIMIT 8
"#,
    scope = crate::utils::scope::and_scope("$5", "$6", "$4"),
    MIN_SIMILARITY = crate::routes::search::DEFAULT_THRESHOLD,
  );
  let stmt = Statement::from_sql_and_values(
    DbBackend::Postgres,
    &sql,
    vec![
      query.into(),
      has_vec.into(),
      vec_literal.into(),
      ctx.user_id.clone().into(),
      ctx.scope.file_ids_value(),
      ctx.scope.folder_value(),
    ],
  );
  let rows: Vec<RagRow> = RagRow::find_by_statement(stmt)
    .all(&ctx.db)
    .await
    .map_err(|e| format!("document search failed: {e}"))?;
  if rows.is_empty() {
    return Ok((
      "No relevant passages in your documents.".to_string(),
      vec![],
    ));
  }
  let mut out = String::new();
  let mut sources = Vec::new();
  for row in rows.iter() {
    let marker = ctx.marker("S", &format!("chunk:{}", row.chunk_id));
    let pages = page_label(row.page_start, row.page_end);
    let sim = row
      .vec_score
      .map(|v| format!("{:.0}%", v.clamp(0.0, 1.0) * 100.0))
      .unwrap_or_else(|| "keyword".to_string());
    out.push_str(&format!(
      "[{marker}] file \"{}\" file_id={} chunk_id={}{} (match {}):\n{}\n\n",
      row.file_name,
      row.file_id,
      row.chunk_id,
      pages
        .as_deref()
        .map(|p| format!(" {p}"))
        .unwrap_or_default(),
      sim,
      snippet(&row.content, 1200),
    ));
    sources.push(ChatSourceDto {
      kind: "doc".to_string(),
      title: row.file_name.clone(),
      reference: row.file_id.clone(),
      pages,
      excerpt: Some(snippet(&row.content, 220)),
      marker: Some(marker),
    });
  }
  Ok((out, sources))
}

/// Run OpenAI's hosted `web_search` tool through a small Responses API
/// grounding call and return cited text + sources. This keeps the native
/// server-tool behavior (model-triggered search, grounded synthesis, inline
/// `url_citation` annotations) while the main turn loop only emits `function`
/// tools (which is what the Svelte client renders as tool calls).
async fn run_web_search(
  ctx: &ToolCtx,
  raw_query: &str,
) -> Result<(String, Vec<ChatSourceDto>), String> {
  let query = raw_query.trim().to_string();
  if query.is_empty() {
    return Err("query must not be empty".to_string());
  }
  if !ctx.allowed.web {
    return Err("web search is used up for today".to_string());
  }
  let uses = ctx
    .count_paid_use(Metric::WebSearches, usage::WEB_SEARCH_TOKENS)
    .await;
  if uses > MAX_WEB_SEARCHES_PER_REPLY {
    return Err(format!(
      "only {MAX_WEB_SEARCHES_PER_REPLY} web searches per reply; answer with what you have"
    ));
  }
  let client = reqwest::Client::builder()
    .timeout(std::time::Duration::from_secs(60))
    .build()
    .map_err(|e| format!("search client failed: {e}"))?;
  let res = client
    .post(OPENAI_RESPONSES_URL)
    .bearer_auth(&ctx.openai_api_key)
    .json(&serde_json::json!({
      "model": ctx.web_search_model,
      "input": query,
      "reasoning": { "effort": reasoning_effort(&ctx.web_search_model) },
      "tools": [{
        "type": "web_search",
        "search_context_size": "medium",
      }],
      // The agent asked for a web search, so require the tool rather than let
      // the model answer from memory under `tool_choice: "auto"`.
      "tool_choice": { "type": "web_search" },
      // Full source list, not just the inline citations the model kept.
      "include": ["web_search_call.action.sources"],
      "store": false,
    }))
    .send()
    .await
    .map_err(|e| format!("web search request failed: {e}"))?;
  if !res.status().is_success() {
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    return Err(format!(
      "web search failed (HTTP {status}): {}",
      snippet(&body, 300)
    ));
  }
  let body: serde_json::Value = res
    .json()
    .await
    .map_err(|e| format!("web search decode failed: {e}"))?;
  ctx.add_tokens(response_tokens(body.get("usage"))).await;
  // Successful Responses bodies always carry `"error": null`, so skip nulls.
  if let Some(err) = body.get("error").filter(|e| !e.is_null()) {
    let msg = err
      .pointer("/message")
      .or_else(|| err.get("message"))
      .and_then(|m| m.as_str())
      .unwrap_or("web search failed");
    return Err(msg.to_string());
  }
  // The answer is the `message` output item; citations hang off its
  // `output_text` part annotations.
  let output = body
    .get("output")
    .and_then(|o| o.as_array())
    .cloned()
    .unwrap_or_default();
  let message = output
    .iter()
    .find(|item| item.get("type").and_then(|t| t.as_str()) == Some("message"));
  let text_part = message
    .and_then(|m| m.get("content"))
    .and_then(|c| c.as_array())
    .and_then(|parts| {
      parts
        .iter()
        .find(|p| p.get("type").and_then(|t| t.as_str()) == Some("output_text"))
    });
  let content = text_part
    .and_then(|p| p.get("text"))
    .and_then(|t| t.as_str())
    .unwrap_or("")
    .trim()
    .to_string();
  let annotations = text_part
    .and_then(|p| p.get("annotations"))
    .and_then(|a| a.as_array())
    .cloned()
    .unwrap_or_default();

  let mut out = if content.is_empty() {
    "The web search returned no usable summary.".to_string()
  } else {
    content.clone()
  };
  let mut sources: Vec<ChatSourceDto> = Vec::new();
  let mut seen: Vec<String> = Vec::new();
  let mut lines = Vec::new();

  let push_source = |sources: &mut Vec<ChatSourceDto>,
                     seen: &mut Vec<String>,
                     lines: &mut Vec<String>,
                     url: String,
                     title: Option<String>,
                     excerpt: Option<String>| {
    if url.is_empty() || seen.contains(&url) {
      return;
    }
    seen.push(url.clone());
    let title = title
      .filter(|t| !t.is_empty())
      .unwrap_or_else(|| url.clone());
    let marker = ctx.marker("W", &format!("url:{url}"));
    lines.push(format!("[{marker}] {title} — {url}"));
    sources.push(ChatSourceDto {
      kind: "web".to_string(),
      title,
      reference: url,
      pages: None,
      excerpt,
      marker: Some(marker),
    });
  };

  // Cited sources first, with the cited span as the excerpt.
  for ann in annotations.iter() {
    if ann.get("type").and_then(|t| t.as_str()) != Some("url_citation") {
      continue;
    }
    let url = ann
      .get("url")
      .and_then(|u| u.as_str())
      .unwrap_or("")
      .to_string();
    let title = ann.get("title").and_then(|t| t.as_str()).map(String::from);
    let excerpt = (|| {
      let start = ann.get("start_index").and_then(|i| i.as_u64())? as usize;
      let end = ann.get("end_index").and_then(|i| i.as_u64())? as usize;
      let slice = content.get(start..end.min(content.len()))?;
      (!slice.trim().is_empty()).then(|| snippet(slice, 220))
    })();
    push_source(&mut sources, &mut seen, &mut lines, url, title, excerpt);
  }
  // Then the pages the model actually visited but did not cite inline, so the
  // answer stays traceable even when the model cites only its top source.
  let extra = output
    .iter()
    .filter(|item| item.get("type").and_then(|t| t.as_str()) == Some("web_search_call"))
    .filter_map(|item| item.pointer("/action/sources").and_then(|s| s.as_array()))
    .flatten()
    .filter_map(|s| s.get("url").and_then(|u| u.as_str()).map(String::from))
    .take(8);
  for url in extra {
    push_source(&mut sources, &mut seen, &mut lines, url, None, None);
  }

  if !lines.is_empty() {
    out.push_str("\n\nSources:\n");
    out.push_str(&lines.join("\n"));
  }
  if out.trim().is_empty() {
    return Err("web search returned nothing usable".to_string());
  }
  Ok((out, sources))
}

const MAX_AGENT_STEPS: usize = 8;
const READ_BUDGET: usize = 8_000;

fn arg_str(v: &serde_json::Value, key: &str) -> String {
  v.get(key)
    .and_then(|x| x.as_str())
    .unwrap_or("")
    .trim()
    .to_string()
}

fn arg_i32(v: &serde_json::Value, key: &str) -> Option<i32> {
  v.get(key)
    .and_then(|x| x.as_i64())
    .and_then(|n| i32::try_from(n).ok())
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

fn input_summary(v: &serde_json::Value) -> String {
  if let Some(q) = v.get("query").and_then(|q| q.as_str())
    && !q.trim().is_empty()
  {
    return snippet(q, 140);
  }
  let mut bits = Vec::new();
  for key in [
    "file_id",
    "folder_id",
    "page",
    "chunk_id",
    "chunk_index",
    "offset",
  ] {
    if let Some(val) = v.get(key)
      && !val.is_null()
    {
      bits.push(format!("{key}={val}"));
    }
  }
  if bits.is_empty() {
    snippet(&v.to_string(), 140)
  } else {
    snippet(&bits.join(" "), 140)
  }
}

/// One `function` tool in Responses API shape: name/description/parameters are
/// top-level fields, not nested under a `function` object (that nesting is the
/// Chat Completions shape).
fn fn_tool(
  name: &str,
  description: &str,
  properties: serde_json::Value,
  required: &[&str],
) -> serde_json::Value {
  serde_json::json!({
    "type": "function",
    "name": name,
    "description": description,
    "parameters": {
      "type": "object",
      "properties": properties,
      "required": required,
      "additionalProperties": false,
    }
  })
}

/// Name of the code-interpreter step in transcripts and the UI stream.
const PYTHON_TOOL: &str = "python";

/// OpenAI's hosted code interpreter. Reuses `container` when given so
/// variables survive between steps and turns; otherwise a fresh one.
fn code_interpreter_tool(container: Option<&str>) -> serde_json::Value {
  let container = match container {
    Some(id) => serde_json::json!(id),
    None => serde_json::json!({ "type": "auto", "memory_limit": "1g" }),
  };
  serde_json::json!({ "type": "code_interpreter", "container": container })
}

/// `python` as a function tool, for chat models whose provider has no hosted
/// code interpreter (OpenRouter drops `code_interpreter` silently). The server
/// runs the code on OpenAI's interpreter itself ([`run_python`]).
fn python_fn_tool() -> serde_json::Value {
  fn_tool(
    PYTHON_TOOL,
    "Run Python 3 in a sandbox (numpy, pandas, matplotlib, sympy, scipy). State persists between calls in this chat. Returns stdout/stderr and the last expression's value; matplotlib figures (plt.show() or saved images) are shown to the user automatically. Print what you need to see.",
    serde_json::json!({
      "code": { "type": "string", "description": "Complete Python code to run." }
    }),
    &["code"],
  )
}

/// `hosted_python`: send OpenAI's native `code_interpreter` (OpenAI chat
/// models); otherwise `python` is a function tool the server executes.
fn tool_defs(
  container: Option<&str>,
  hosted_python: bool,
  allowed: AllowedTools,
) -> Vec<serde_json::Value> {
  let mut tools = Vec::new();
  if allowed.python {
    tools.push(if hosted_python {
      code_interpreter_tool(container)
    } else {
      python_fn_tool()
    });
  }
  if allowed.web {
    tools.push(fn_tool(
      "web_search",
      "Search the live web. Returns a grounded summary plus sources marked [W1], [W2], … with titles and URLs. Cite those markers.",
      serde_json::json!({
        "query": { "type": "string", "description": "Web search query." }
      }),
      &["query"],
    ));
  }
  tools.extend([
    fn_tool(
      "search_documents",
      "Semantic and keyword search over the user's indexed documents. Returns up to 8 short passages marked [S1], [S2], … with file name, file_id, chunk_id, and page. Cite those markers. Call read_document or read_around when the passage is not enough.",
      serde_json::json!({
        "query": { "type": "string", "description": "What to look for in the documents." }
      }),
      &["query"],
    ),
    fn_tool(
      "find_files",
      "Find the user's files by name (case-insensitive substring). Returns file_id, folder, indexing status, and how many chunks are indexed. Use when the user names a document.",
      serde_json::json!({
        "query": { "type": "string", "description": "Part of the file name." }
      }),
      &["query"],
    ),
    fn_tool(
      "list_folder",
      "List folders and files in one folder. Omit folder_id to list the drive root.",
      serde_json::json!({
        "folder_id": { "type": "string", "description": "Folder id. Omit for the drive root." }
      }),
      &[],
    ),
    fn_tool(
      "read_document",
      "Read the indexed text of one file in order. Use after find_files or search_documents. Optional page (1-based) narrows to that page. Optional offset is a chunk_index to resume a long file. Stops at a character budget and tells you the next offset.",
      serde_json::json!({
        "file_id": { "type": "string", "description": "File id from find_files or search_documents." },
        "page": { "type": "integer", "description": "1-based page to read, when the file has pages." },
        "offset": { "type": "integer", "description": "chunk_index to start at. Default 0." }
      }),
      &["file_id"],
    ),
    fn_tool(
      "read_around",
      "Read the chunks next to a search hit. Provide file_id plus chunk_id or chunk_index, or a page. radius is how many neighboring chunks to include (1–3, default 1).",
      serde_json::json!({
        "file_id": { "type": "string" },
        "chunk_id": { "type": "integer", "description": "chunk_id from search_documents." },
        "chunk_index": { "type": "integer" },
        "page": { "type": "integer", "description": "1-based page." },
        "radius": { "type": "integer", "description": "Neighboring chunks on each side. Default 1, max 3." }
      }),
      &["file_id"],
    ),
    fn_tool(
      "get_current_time",
      "The current date and time in the user's timezone. Your instructions already say when this conversation started, which is enough for most questions; call this only when the exact current time matters (the user asks what time or day it is now, how long until or since something, or the conversation may have continued on a later day).",
      serde_json::json!({}),
      &[],
    ),
  ]);
  tools
}

#[derive(Debug, FromQueryResult)]
struct OwnedFile {
  id: String,
  name: String,
  indexing_status: String,
  folder_id: Option<String>,
}

#[derive(Debug, FromQueryResult)]
struct ChunkRow {
  id: i32,
  chunk_index: i32,
  page_start: Option<i32>,
  page_end: Option<i32>,
  content: String,
}

async fn owned_file(ctx: &ToolCtx, file_id: &str) -> Result<OwnedFile, String> {
  if file_id.is_empty() {
    return Err("file_id is required".to_string());
  }
  let stmt = Statement::from_sql_and_values(
    DbBackend::Postgres,
    r#"SELECT "id", "name", "indexingStatus" AS "indexing_status", "folderId" AS "folder_id"
       FROM "files" WHERE "id" = $1 AND "userId" = $2"#,
    vec![file_id.into(), ctx.user_id.clone().into()],
  );
  OwnedFile::find_by_statement(stmt)
    .one(&ctx.db)
    .await
    .map_err(|e| format!("file lookup failed: {e}"))?
    .ok_or_else(|| "file not found".to_string())
}

fn format_chunks(file: &OwnedFile, rows: &[ChunkRow]) -> String {
  let mut out = format!(
    "file \"{}\" file_id={} status={}\n\n",
    file.name, file.id, file.indexing_status
  );
  if rows.is_empty() {
    out.push_str(
      "No indexed text in that range. If status is not ready, the file is still being indexed or could not be read as text.\n",
    );
    return out;
  }
  let mut used = out.chars().count();
  for (included, row) in rows.iter().enumerate() {
    let pages = page_label(row.page_start, row.page_end)
      .map(|p| format!(" {p}"))
      .unwrap_or_default();
    let block = format!(
      "[chunk {} chunk_id={}{}]\n{}\n\n",
      row.chunk_index,
      row.id,
      pages,
      row.content.trim()
    );
    let len = block.chars().count();
    if included > 0 && used + len > READ_BUDGET {
      out.push_str(&format!(
        "More remains. Call read_document again with file_id={} offset={}.\n",
        file.id, row.chunk_index
      ));
      break;
    }
    out.push_str(&block);
    used += len;
    if used >= READ_BUDGET {
      out.push_str(&format!(
        "More may remain. Call read_document again with file_id={} offset={}.\n",
        file.id,
        row.chunk_index + 1
      ));
      break;
    }
  }
  out
}

fn doc_source(file: &OwnedFile, rows: &[ChunkRow]) -> ChatSourceDto {
  let pages = match (rows.first(), rows.last()) {
    (Some(a), Some(b)) => match (
      page_label(a.page_start, a.page_end),
      page_label(b.page_start, b.page_end),
    ) {
      (Some(p), Some(q)) if p == q => Some(p),
      (Some(p), Some(q)) => Some(format!("{p}–{q}")),
      (Some(p), None) => Some(p),
      _ => None,
    },
    _ => None,
  };
  ChatSourceDto {
    kind: "doc".to_string(),
    title: file.name.clone(),
    reference: file.id.clone(),
    pages,
    excerpt: rows.first().map(|r| snippet(&r.content, 220)),
    marker: None,
  }
}

async fn load_chunks(
  ctx: &ToolCtx,
  sql_tail: &str,
  values: Vec<sea_orm::Value>,
) -> Result<Vec<ChunkRow>, String> {
  let sql = format!(
    r#"SELECT c."id" AS "id", c."chunkIndex" AS "chunk_index",
              c."pageStart" AS "page_start", c."pageEnd" AS "page_end",
              c."content" AS "content"
       FROM "file_chunks" c
       WHERE c."fileId" = $1 {sql_tail}"#
  );
  let stmt = Statement::from_sql_and_values(DbBackend::Postgres, &sql, values);
  ChunkRow::find_by_statement(stmt)
    .all(&ctx.db)
    .await
    .map_err(|e| format!("read failed: {e}"))
}

async fn folder_in_scope(ctx: &ToolCtx, root: &str, target: &str) -> Result<bool, String> {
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
       SELECT 1 AS "ok" FROM folder_tree WHERE "id" = $3 LIMIT 1"#,
    vec![
      root.to_string().into(),
      ctx.user_id.clone().into(),
      target.to_string().into(),
    ],
  );
  #[derive(Debug, FromQueryResult)]
  struct OkRow {
    #[allow(dead_code)]
    ok: i32,
  }
  Ok(
    OkRow::find_by_statement(stmt)
      .one(&ctx.db)
      .await
      .map_err(|e| format!("folder scope check failed: {e}"))?
      .is_some(),
  )
}

async fn ensure_file_in_scope(ctx: &ToolCtx, file: &OwnedFile) -> Result<(), String> {
  if let Some(ids) = &ctx.scope.file_ids
    && !ids.iter().any(|id| id == &file.id)
  {
    return Err("That file is outside the files selected for this chat.".to_string());
  }
  if let Some(root) = &ctx.scope.folder_id {
    let Some(folder_id) = file.folder_id.as_deref() else {
      return Err("That file is outside the folder selected for this chat.".to_string());
    };
    if !folder_in_scope(ctx, root, folder_id).await? {
      return Err("That file is outside the folder selected for this chat.".to_string());
    }
  }
  Ok(())
}

async fn list_scoped_files(ctx: &ToolCtx) -> Result<String, String> {
  #[derive(Debug, FromQueryResult)]
  struct FileHit {
    id: String,
    name: String,
    indexing_status: String,
    chunks: i32,
  }
  let stmt = Statement::from_sql_and_values(
    DbBackend::Postgres,
    r#"SELECT f."id" AS "id", f."name" AS "name",
              f."indexingStatus" AS "indexing_status",
              (SELECT COUNT(*)::int FROM "file_chunks" c WHERE c."fileId" = f."id") AS "chunks"
       FROM "files" f
       WHERE f."userId" = $1
         AND f."id" IN (SELECT jsonb_array_elements_text($2::jsonb))
       ORDER BY f."name" LIMIT 40"#,
    vec![ctx.user_id.clone().into(), ctx.scope.file_ids_value()],
  );
  let files = FileHit::find_by_statement(stmt)
    .all(&ctx.db)
    .await
    .map_err(|e| format!("file list failed: {e}"))?;
  let mut out = "Files selected for this chat:\n".to_string();
  if files.is_empty() {
    out.push_str("None of the selected files are still available.\n");
    return Ok(out);
  }
  for f in &files {
    out.push_str(&format!(
      "- \"{}\" file_id={} status={} chunks={}\n",
      f.name, f.id, f.indexing_status, f.chunks
    ));
  }
  Ok(out)
}

async fn find_files(ctx: &ToolCtx, args: &serde_json::Value) -> Result<String, String> {
  let query = arg_str(args, "query");
  if query.is_empty() {
    return Err("query must not be empty".to_string());
  }
  #[derive(Debug, FromQueryResult)]
  struct Hit {
    id: String,
    name: String,
    indexing_status: String,
    folder_name: Option<String>,
    chunks: i32,
  }
  let sql = format!(
    r#"SELECT f."id" AS "id", f."name" AS "name",
              f."indexingStatus" AS "indexing_status",
              fo."name" AS "folder_name",
              (SELECT COUNT(*)::int FROM "file_chunks" c WHERE c."fileId" = f."id") AS "chunks"
       FROM "files" f
       LEFT JOIN "folders" fo ON fo."id" = f."folderId"
       WHERE f."userId" = $1 AND f."name" ILIKE $2 ESCAPE '\'
       {scope}
       ORDER BY f."updatedAt" DESC
       LIMIT 15"#,
    scope = crate::utils::scope::and_scope("$3", "$4", "$1"),
  );
  let stmt = Statement::from_sql_and_values(
    DbBackend::Postgres,
    &sql,
    vec![
      ctx.user_id.clone().into(),
      ilike_contains(&query).into(),
      ctx.scope.file_ids_value(),
      ctx.scope.folder_value(),
    ],
  );
  let rows: Vec<Hit> = Hit::find_by_statement(stmt)
    .all(&ctx.db)
    .await
    .map_err(|e| format!("file name search failed: {e}"))?;
  if rows.is_empty() {
    let where_ = if ctx.scope.is_all() {
      "your documents"
    } else {
      "this chat's files"
    };
    return Ok(format!("No files in {where_} named like \"{query}\"."));
  }
  let mut out = format!("Files matching \"{query}\":\n");
  for row in &rows {
    let folder = row.folder_name.as_deref().unwrap_or("Drive root");
    out.push_str(&format!(
      "- \"{}\" file_id={} folder=\"{}\" status={} chunks={}\n",
      row.name, row.id, folder, row.indexing_status, row.chunks
    ));
  }
  Ok(out)
}

async fn list_folder(ctx: &ToolCtx, args: &serde_json::Value) -> Result<String, String> {
  if ctx.scope.file_ids.is_some() {
    return list_scoped_files(ctx).await;
  }
  let requested = arg_str(args, "folder_id");
  let mut folder_id = if requested.is_empty() {
    None
  } else {
    Some(requested)
  };
  if let Some(root) = ctx.scope.folder_id.clone() {
    let target = folder_id.clone().unwrap_or_else(|| root.clone());
    if !folder_in_scope(ctx, &root, &target).await? {
      return Err("That folder is outside this chat's folder.".to_string());
    }
    folder_id = Some(target);
  }
  let heading = if let Some(id) = &folder_id {
    #[derive(Debug, FromQueryResult)]
    struct FolderRow {
      name: String,
    }
    let stmt = Statement::from_sql_and_values(
      DbBackend::Postgres,
      r#"SELECT "name" FROM "folders" WHERE "id" = $1 AND "userId" = $2"#,
      vec![id.clone().into(), ctx.user_id.clone().into()],
    );
    let row = FolderRow::find_by_statement(stmt)
      .one(&ctx.db)
      .await
      .map_err(|e| format!("folder lookup failed: {e}"))?
      .ok_or_else(|| "folder not found".to_string())?;
    format!("Folder \"{}\" folder_id={id}", row.name)
  } else {
    "Drive root".to_string()
  };

  #[derive(Debug, FromQueryResult)]
  struct FolderHit {
    id: String,
    name: String,
  }
  #[derive(Debug, FromQueryResult)]
  struct FileHit {
    id: String,
    name: String,
    indexing_status: String,
    chunks: i32,
  }
  let folder_sql = if folder_id.is_some() {
    r#"SELECT "id", "name" FROM "folders"
       WHERE "userId" = $1 AND "parentId" = $2
       ORDER BY "name" LIMIT 40"#
  } else {
    r#"SELECT "id", "name" FROM "folders"
       WHERE "userId" = $1 AND "parentId" IS NULL
       ORDER BY "name" LIMIT 40"#
  };
  let file_sql = if folder_id.is_some() {
    r#"SELECT f."id" AS "id", f."name" AS "name",
              f."indexingStatus" AS "indexing_status",
              (SELECT COUNT(*)::int FROM "file_chunks" c WHERE c."fileId" = f."id") AS "chunks"
       FROM "files" f
       WHERE f."userId" = $1 AND f."folderId" = $2
       ORDER BY f."name" LIMIT 40"#
  } else {
    r#"SELECT f."id" AS "id", f."name" AS "name",
              f."indexingStatus" AS "indexing_status",
              (SELECT COUNT(*)::int FROM "file_chunks" c WHERE c."fileId" = f."id") AS "chunks"
       FROM "files" f
       WHERE f."userId" = $1 AND f."folderId" IS NULL
       ORDER BY f."name" LIMIT 40"#
  };
  let mut values = vec![ctx.user_id.clone().into()];
  if let Some(id) = &folder_id {
    values.push(id.clone().into());
  }
  let folders = FolderHit::find_by_statement(Statement::from_sql_and_values(
    DbBackend::Postgres,
    folder_sql,
    values.clone(),
  ))
  .all(&ctx.db)
  .await
  .map_err(|e| format!("folder list failed: {e}"))?;
  let files = FileHit::find_by_statement(Statement::from_sql_and_values(
    DbBackend::Postgres,
    file_sql,
    values,
  ))
  .all(&ctx.db)
  .await
  .map_err(|e| format!("file list failed: {e}"))?;
  let mut out = format!("{heading}\n");
  if folders.is_empty() && files.is_empty() {
    out.push_str("Empty.\n");
    return Ok(out);
  }
  if !folders.is_empty() {
    out.push_str("Folders:\n");
    for f in &folders {
      out.push_str(&format!("- \"{}\" folder_id={}\n", f.name, f.id));
    }
  }
  if !files.is_empty() {
    out.push_str("Files:\n");
    for f in &files {
      out.push_str(&format!(
        "- \"{}\" file_id={} status={} chunks={}\n",
        f.name, f.id, f.indexing_status, f.chunks
      ));
    }
  }
  Ok(out)
}

async fn read_document(
  ctx: &ToolCtx,
  args: &serde_json::Value,
) -> Result<(String, Vec<ChatSourceDto>), String> {
  let file = owned_file(ctx, &arg_str(args, "file_id")).await?;
  ensure_file_in_scope(ctx, &file).await?;
  let offset = arg_i32(args, "offset").unwrap_or(0).max(0);
  let page = arg_i32(args, "page");
  let rows = load_chunks(
    ctx,
    r#"AND c."chunkIndex" >= $2
       AND ($3::int IS NULL OR (
         c."pageStart" IS NOT NULL
         AND c."pageStart" <= $3
         AND COALESCE(c."pageEnd", c."pageStart") >= $3
       ))
       ORDER BY c."chunkIndex"
       LIMIT 40"#,
    vec![
      file.id.clone().into(),
      sea_orm::Value::Int(Some(offset)),
      sea_orm::Value::Int(page),
    ],
  )
  .await?;
  let source = doc_source(&file, &rows);
  Ok((format_chunks(&file, &rows), vec![source]))
}

async fn read_around(
  ctx: &ToolCtx,
  args: &serde_json::Value,
) -> Result<(String, Vec<ChatSourceDto>), String> {
  let file = owned_file(ctx, &arg_str(args, "file_id")).await?;
  ensure_file_in_scope(ctx, &file).await?;
  let radius = arg_i32(args, "radius").unwrap_or(1).clamp(1, 3);
  let center = if let Some(chunk_id) = arg_i32(args, "chunk_id") {
    let stmt = Statement::from_sql_and_values(
      DbBackend::Postgres,
      r#"SELECT "chunkIndex" AS "chunk_index" FROM "file_chunks"
         WHERE "id" = $1 AND "fileId" = $2"#,
      vec![chunk_id.into(), file.id.clone().into()],
    );
    #[derive(Debug, FromQueryResult)]
    struct Idx {
      chunk_index: i32,
    }
    Idx::find_by_statement(stmt)
      .one(&ctx.db)
      .await
      .map_err(|e| format!("chunk lookup failed: {e}"))?
      .map(|r| r.chunk_index)
      .ok_or_else(|| "chunk not found in that file".to_string())?
  } else if let Some(index) = arg_i32(args, "chunk_index") {
    index
  } else if let Some(page) = arg_i32(args, "page") {
    let stmt = Statement::from_sql_and_values(
      DbBackend::Postgres,
      r#"SELECT MIN("chunkIndex") AS "chunk_index" FROM "file_chunks"
         WHERE "fileId" = $1
           AND "pageStart" IS NOT NULL
           AND "pageStart" <= $2
           AND COALESCE("pageEnd", "pageStart") >= $2"#,
      vec![file.id.clone().into(), page.into()],
    );
    #[derive(Debug, FromQueryResult)]
    struct Idx {
      chunk_index: Option<i32>,
    }
    Idx::find_by_statement(stmt)
      .one(&ctx.db)
      .await
      .map_err(|e| format!("page lookup failed: {e}"))?
      .and_then(|r| r.chunk_index)
      .ok_or_else(|| "no indexed text on that page".to_string())?
  } else {
    return Err("provide chunk_id, chunk_index, or page".to_string());
  };
  let start = (center - radius).max(0);
  let end = center + radius;
  let rows = load_chunks(
    ctx,
    r#"AND c."chunkIndex" BETWEEN $2 AND $3
       ORDER BY c."chunkIndex""#,
    vec![
      file.id.clone().into(),
      sea_orm::Value::Int(Some(start)),
      sea_orm::Value::Int(Some(end)),
    ],
  )
  .await?;
  let source = doc_source(&file, &rows);
  Ok((format_chunks(&file, &rows), vec![source]))
}

/// Tools the model uses for itself, not worth a step in the UI: no
/// tool part is streamed and nothing is saved in the transcript. The call and
/// its output still go back to the model for the rest of the turn.
const HIDDEN_TOOLS: &[&str] = &["get_current_time"];

fn is_hidden_tool(name: &str) -> bool {
  HIDDEN_TOOLS.contains(&name)
}

async fn execute_named(
  ctx: &ToolCtx,
  name: &str,
  args: &serde_json::Value,
) -> (Result<String, String>, Vec<ChatSourceDto>) {
  match name {
    "search_documents" => match retrieve_docs(ctx, &arg_str(args, "query")).await {
      Ok((text, sources)) => (Ok(text), sources),
      Err(e) => (Err(e), vec![]),
    },
    "web_search" => match run_web_search(ctx, &arg_str(args, "query")).await {
      Ok((text, sources)) => (Ok(text), sources),
      Err(e) => (Err(e), vec![]),
    },
    "find_files" => (find_files(ctx, args).await, vec![]),
    "get_current_time" => (
      Ok(crate::utils::clock::current_time_text(
        chrono::Utc::now(),
        ctx.timezone,
      )),
      vec![],
    ),
    "list_folder" => (list_folder(ctx, args).await, vec![]),
    "read_document" => match read_document(ctx, args).await {
      Ok((text, sources)) => (Ok(text), sources),
      Err(e) => (Err(e), vec![]),
    },
    "read_around" => match read_around(ctx, args).await {
      Ok((text, sources)) => (Ok(text), sources),
      Err(e) => (Err(e), vec![]),
    },
    other => (Err(format!("unknown tool: {other}")), vec![]),
  }
}

type SseTx = futures::channel::mpsc::Sender<Result<Event, Infallible>>;

/// One ordered piece of the turn while it streams. Tool parts point at the
/// `ToolCtx::events` index, resolved to the finished call when saving.
enum PartRec {
  Text(String),
  Reasoning(String),
  Tool(usize),
}

struct UiOut<'a> {
  tx: &'a mut SseTx,
  message_id: String,
  /// All text parts joined — the transcript `content` and model history.
  answer: String,
  parts: Vec<PartRec>,
  /// Open stream part ids. Each text/reasoning segment gets its own id so the
  /// client keeps them as separate, correctly ordered parts.
  text_id: Option<String>,
  reasoning_id: Option<String>,
  segments: usize,
  finished: bool,
  /// Partial reply → `chats.liveTurn` writer (see `chat_live`).
  live: Option<tokio::sync::watch::Sender<Option<serde_json::Value>>>,
  last_live: Option<std::time::Instant>,
}

impl<'a> UiOut<'a> {
  fn new(tx: &'a mut SseTx, message_id: String) -> Self {
    Self {
      tx,
      message_id,
      answer: String::new(),
      parts: Vec::new(),
      text_id: None,
      reasoning_id: None,
      segments: 0,
      finished: false,
      live: None,
      last_live: None,
    }
  }

  /// Hand the reply so far to the live writer (throttled unless `force`).
  fn snapshot(&mut self, ctx: &ToolCtx, force: bool) {
    let Some(live) = &self.live else {
      return;
    };
    if !force
      && self
        .last_live
        .is_some_and(|t| t.elapsed() < super::chat_live::SAVE_EVERY)
    {
      return;
    }
    self.last_live = Some(std::time::Instant::now());
    let message = ChatMessageDto {
      role: "assistant".to_string(),
      content: self.answer.clone(),
      sources: ctx.sources.lock().map(|g| g.clone()).unwrap_or_default(),
      tool_calls: vec![],
      reasoning: String::new(),
      parts: self.saved_parts(&ctx.tool_calls()),
      created_at: chrono::Utc::now().to_rfc3339(),
    };
    let _ = live.send(serde_json::to_value(message).ok());
  }

  fn next_id(&mut self, prefix: &str) -> String {
    self.segments += 1;
    format!("{}-{prefix}{}", self.message_id, self.segments)
  }

  async fn text_delta(&mut self, delta: &str) {
    if delta.is_empty() {
      return;
    }
    if self.reasoning_id.is_some() {
      self.end_reasoning().await;
    }
    let id = match &self.text_id {
      Some(id) => id.clone(),
      None => {
        let id = self.next_id("t");
        self.text_id = Some(id.clone());
        // Separate paragraphs between text spoken before and after tools.
        if !self.answer.is_empty() && !self.answer.ends_with("\n\n") {
          self.answer.push_str("\n\n");
        }
        self.parts.push(PartRec::Text(String::new()));
        send_json(self.tx, serde_json::json!({"type": "text-start", "id": id})).await;
        id
      }
    };
    self.answer.push_str(delta);
    if let Some(PartRec::Text(text)) = self.parts.last_mut() {
      text.push_str(delta);
    }
    send_json(
      self.tx,
      serde_json::json!({"type": "text-delta", "id": id, "delta": delta}),
    )
    .await;
  }

  async fn reasoning_delta(&mut self, delta: &str) {
    if delta.is_empty() {
      return;
    }
    if self.text_id.is_some() {
      self.end_text().await;
    }
    let id = match &self.reasoning_id {
      Some(id) => id.clone(),
      None => {
        let id = self.next_id("r");
        self.reasoning_id = Some(id.clone());
        self.parts.push(PartRec::Reasoning(String::new()));
        send_json(
          self.tx,
          serde_json::json!({"type": "reasoning-start", "id": id}),
        )
        .await;
        id
      }
    };
    if let Some(PartRec::Reasoning(text)) = self.parts.last_mut() {
      text.push_str(delta);
    }
    send_json(
      self.tx,
      serde_json::json!({"type": "reasoning-delta", "id": id, "delta": delta}),
    )
    .await;
  }

  /// Reasoning summaries arrive as separate items; keep a paragraph break
  /// between them inside one open reasoning part.
  async fn reasoning_break(&mut self) {
    if let (Some(id), Some(PartRec::Reasoning(text))) =
      (self.reasoning_id.clone(), self.parts.last_mut())
      && !text.is_empty()
      && !text.ends_with("\n\n")
    {
      text.push_str("\n\n");
      send_json(
        self.tx,
        serde_json::json!({"type": "reasoning-delta", "id": id, "delta": "\n\n"}),
      )
      .await;
    }
  }

  fn tool_part(&mut self, event_idx: usize) {
    self.parts.push(PartRec::Tool(event_idx));
  }

  async fn end_text(&mut self) {
    if let Some(id) = self.text_id.take() {
      send_json(self.tx, serde_json::json!({"type": "text-end", "id": id})).await;
    }
  }

  async fn end_reasoning(&mut self) {
    if let Some(id) = self.reasoning_id.take() {
      send_json(
        self.tx,
        serde_json::json!({"type": "reasoning-end", "id": id}),
      )
      .await;
    }
  }

  /// Ordered parts for the transcript, with tool calls resolved.
  fn saved_parts(&self, calls: &[ChatToolCallDto]) -> Vec<ChatPartDto> {
    self
      .parts
      .iter()
      .filter_map(|part| match part {
        PartRec::Text(text) if !text.trim().is_empty() => Some(ChatPartDto {
          kind: "text".into(),
          text: text.clone(),
          tool: None,
        }),
        PartRec::Reasoning(text) if !text.trim().is_empty() => Some(ChatPartDto {
          kind: "reasoning".into(),
          text: clip(text, 16_000),
          tool: None,
        }),
        PartRec::Tool(idx) => calls.get(*idx).map(|call| ChatPartDto {
          kind: "tool".into(),
          text: String::new(),
          tool: Some(call.clone()),
        }),
        _ => None,
      })
      .collect()
  }

  async fn fail(&mut self, err: &str) {
    if self.finished {
      return;
    }
    if self.answer.trim().is_empty() {
      self
        .text_delta(&format!("Sorry — the assistant run failed: {err}"))
        .await;
    }
    self.end_parts().await;
    send_json(
      self.tx,
      serde_json::json!({"type": "error", "errorText": err}),
    )
    .await;
    send_json(
      self.tx,
      serde_json::json!({"type": "finish", "finishReason": "error"}),
    )
    .await;
    self.finished = true;
  }

  /// Stopped by the user: keep what was written, no filler text.
  async fn close_stopped(&mut self) {
    if self.finished {
      return;
    }
    self.end_parts().await;
    send_json(
      self.tx,
      serde_json::json!({"type": "finish", "finishReason": "stop"}),
    )
    .await;
    self.finished = true;
  }

  async fn close(&mut self) {
    if self.finished {
      return;
    }
    if self.answer.trim().is_empty() {
      self
        .text_delta(
          "I looked through your documents and the web but couldn't find anything relevant. Could you rephrase or give me more detail?",
        )
        .await;
    }
    self.end_parts().await;
    send_json(
      self.tx,
      serde_json::json!({"type": "finish", "finishReason": "stop"}),
    )
    .await;
    self.finished = true;
  }

  async fn end_parts(&mut self) {
    self.end_reasoning().await;
    self.end_text().await;
  }
}

/// Next marker for `prefix` unless `key` already has one.
fn assign_marker(
  markers: &mut std::collections::HashMap<String, String>,
  prefix: &str,
  key: &str,
) -> String {
  if let Some(marker) = markers.get(key) {
    return marker.clone();
  }
  let n = markers.values().filter(|m| m.starts_with(prefix)).count() + 1;
  let marker = format!("{prefix}{n}");
  markers.insert(key.to_string(), marker.clone());
  marker
}

/// Stream a citation as an AI SDK source part. `providerMetadata.drive`
/// carries the marker, pages and excerpt so live replies get hover cards.
async fn emit_source(tx: &mut SseTx, source: &ChatSourceDto) {
  let meta = serde_json::json!({ "drive": {
    "reference": source.reference,
    "marker": source.marker,
    "pages": source.pages,
    "excerpt": source.excerpt,
  }});
  let source_id = source.marker.as_deref().unwrap_or(&source.reference);
  let part = if source.kind == "web" {
    serde_json::json!({
      "type": "source-url",
      "sourceId": source_id,
      "url": source.reference,
      "title": source.title,
      "providerMetadata": meta,
    })
  } else {
    serde_json::json!({
      "type": "source-document",
      "sourceId": source_id,
      "mediaType": "text/plain",
      "title": source.title,
      "providerMetadata": meta,
    })
  };
  send_json(tx, part).await;
}

/// Keep `gpt-6-luna` (the web-search default) on `low` reasoning so turns
/// stay fast; other models stay at `medium`.
fn reasoning_effort(model: &str) -> &'static str {
  if model.contains("gpt-6-luna") {
    "low"
  } else {
    "medium"
  }
}

/// Prior transcript as Responses API `input` items (user → `input_text`,
/// assistant → `output_text`). The system prompt is passed separately as
/// `instructions`, so it is not repeated here.
fn history_items(transcript: &[ChatMessageDto]) -> Vec<serde_json::Value> {
  let tail: Vec<_> = transcript.iter().rev().take(20).collect();
  tail
    .into_iter()
    .rev()
    .filter(|m| !m.content.trim().is_empty())
    .map(|m| {
      if m.role == "assistant" {
        serde_json::json!({
          "role": "assistant",
          "content": [{ "type": "output_text", "text": m.content }],
        })
      } else {
        serde_json::json!({
          "role": "user",
          "content": [{ "type": "input_text", "text": m.content }],
        })
      }
    })
    .collect()
}

/// One `AccCall` from a completed `function_call` output item.
struct AccCall {
  /// `call_id` — the id the tool result must be matched against.
  id: String,
  name: String,
  arguments: String,
}

/// Start one model step. A reused code-interpreter container that has
/// expired (OpenAI drops them after ~20 idle minutes) fails the request with
/// a 400; retry once with a fresh container.
async fn post_step(
  http: &reqwest::Client,
  ctx: &ToolCtx,
  model: &str,
  system: &str,
  input: &[serde_json::Value],
) -> Result<reqwest::Response, String> {
  let mut last_err = String::from("model request failed");
  for attempt in 0..2 {
    let container = ctx.container_id();
    let res = http
      .post(responses_url(model))
      .bearer_auth(&ctx.chat_api_key)
      .json(&serde_json::json!({
        "model": model,
        "instructions": system,
        "input": input,
        "tools": tool_defs(container.as_deref(), !uses_openrouter(model), ctx.allowed),
        "parallel_tool_calls": true,
        "tool_choice": "auto",
        "reasoning": { "effort": reasoning_effort(model), "summary": "auto" },
        // Keep the transcript stateless (no server-side response storage) but
        // still hand reasoning back to the model on the next step. Code
        // interpreter outputs carry the logs and figures.
        "include": ["reasoning.encrypted_content", "code_interpreter_call.outputs"],
        "store": false,
        "stream": true,
      }))
      .send()
      .await
      .map_err(|e| format!("model request failed: {e}"))?;
    if res.status().is_success() {
      return Ok(res);
    }
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    if attempt == 0
      && container.is_some()
      && status == StatusCode::BAD_REQUEST
      && body.to_ascii_lowercase().contains("container")
    {
      ctx.set_container(None);
      continue;
    }
    last_err = format!(
      "model request failed (HTTP {status}): {}",
      snippet(&body, 300)
    );
    break;
  }
  Err(last_err)
}

/// A code-interpreter call streaming inside one model step.
struct PyCall {
  idx: usize,
  started: std::time::Instant,
  code: String,
  /// `tool-input-available` was sent (the code is final).
  input_sent: bool,
}

/// Escape a code delta as the inside of a JSON string, so the streamed
/// `{"code":"…` input stays parseable as partial JSON on the client.
fn json_str_inner(text: &str) -> String {
  let quoted = serde_json::to_string(text).unwrap_or_default();
  quoted
    .strip_prefix('"')
    .and_then(|q| q.strip_suffix('"'))
    .unwrap_or("")
    .to_string()
}

/// Caps on what one call keeps: figures per call and inline (fallback) size.
const MAX_FIGURES_PER_CALL: usize = 8;
const MAX_INLINE_FIGURE_BYTES: usize = 600_000;

/// Copy one `data:image/…;base64,…` figure to R2 and return a displayable
/// link. Falls back to keeping a small figure inline when the upload fails.
async fn store_figure(ctx: &ToolCtx, data_url: &str) -> Option<ChatImageDto> {
  use base64::Engine;
  let (meta, payload) = data_url.strip_prefix("data:")?.split_once(',')?;
  let media_type = meta.strip_suffix(";base64")?.to_string();
  if !media_type.starts_with("image/") {
    return None;
  }
  let ext = match media_type.as_str() {
    "image/jpeg" => "jpg",
    "image/svg+xml" => "svg",
    "image/gif" => "gif",
    "image/webp" => "webp",
    _ => "png",
  };
  let id = crate::utils::id::new_id();
  let bytes = base64::engine::general_purpose::STANDARD
    .decode(payload.trim())
    .ok()?;
  let key = format!(
    "{}{id}.{ext}",
    chat_media_prefix(&ctx.user_id, &ctx.chat_id)
  );
  let stored = crate::utils::s3::put_bytes(&ctx.s3, &ctx.bucket, &key, bytes, &media_type).await;
  if stored.is_ok()
    && let Ok(url) =
      crate::utils::s3::presign_get(&ctx.s3, &ctx.bucket, &key, IMAGE_PRESIGN_SECS).await
  {
    return Some(ChatImageDto {
      id,
      media_type,
      key,
      url,
    });
  }
  if let Err(e) = stored {
    eprintln!("chat {}: figure upload failed: {e}", ctx.chat_id);
  }
  (data_url.len() <= MAX_INLINE_FIGURE_BYTES).then(|| ChatImageDto {
    id,
    media_type,
    key: String::new(),
    url: data_url.to_string(),
  })
}

/// Run one `python` function call on OpenAI's hosted code interpreter via a
/// small Responses call (`web_search_model`, tool forced), reusing the chat's
/// container so state carries across calls. Returns the logs and figures.
async fn run_python(ctx: &ToolCtx, code: &str) -> Result<(String, Vec<ChatImageDto>), String> {
  if code.trim().is_empty() {
    return Err("code must not be empty".to_string());
  }
  if !ctx.allowed.python {
    return Err("python is used up for today".to_string());
  }
  let first = ctx.count_paid_use(Metric::PythonRuns, 0).await == 1;
  if first {
    // The sandbox is billed once per session, not per call.
    usage::add_global_tokens(&ctx.db, usage::PYTHON_TOKENS).await;
  }
  let client = reqwest::Client::builder()
    .timeout(std::time::Duration::from_secs(180))
    .build()
    .map_err(|e| format!("python client failed: {e}"))?;
  let mut body = serde_json::Value::Null;
  for attempt in 0..2 {
    let container = ctx.container_id();
    let res = client
      .post(OPENAI_RESPONSES_URL)
      .bearer_auth(&ctx.openai_api_key)
      .json(&serde_json::json!({
        "model": ctx.web_search_model,
        "instructions": "You are a code runner. Call the python tool exactly once with the user's code, verbatim: do not edit, fix, or add to it. Then reply with the single word: done.",
        "input": code,
        "reasoning": { "effort": reasoning_effort(&ctx.web_search_model) },
        "tools": [code_interpreter_tool(container.as_deref())],
        "tool_choice": { "type": "code_interpreter" },
        "include": ["code_interpreter_call.outputs"],
        "store": false,
      }))
      .send()
      .await
      .map_err(|e| format!("python request failed: {e}"))?;
    let status = res.status();
    if status.is_success() {
      body = res
        .json()
        .await
        .map_err(|e| format!("python decode failed: {e}"))?;
      break;
    }
    let text = res.text().await.unwrap_or_default();
    // An expired container (OpenAI drops idle ones) fails with a 400: retry fresh.
    if attempt == 0
      && container.is_some()
      && status == StatusCode::BAD_REQUEST
      && text.to_ascii_lowercase().contains("container")
    {
      ctx.set_container(None);
      continue;
    }
    return Err(format!(
      "python run failed (HTTP {status}): {}",
      snippet(&text, 300)
    ));
  }
  ctx.add_tokens(response_tokens(body.get("usage"))).await;
  if let Some(err) = body.get("error").filter(|e| !e.is_null()) {
    let msg = err
      .get("message")
      .and_then(|m| m.as_str())
      .unwrap_or("python run failed");
    return Err(msg.to_string());
  }
  let calls: Vec<serde_json::Value> = body
    .get("output")
    .and_then(|o| o.as_array())
    .map(|items| {
      items
        .iter()
        .filter(|i| i.get("type").and_then(|t| t.as_str()) == Some("code_interpreter_call"))
        .cloned()
        .collect()
    })
    .unwrap_or_default();
  if calls.is_empty() {
    return Err("the code interpreter did not run the code".to_string());
  }
  let mut logs = Vec::new();
  let mut figures = Vec::new();
  let mut failed = false;
  for call in &calls {
    if let Some(container) = call.get("container_id").and_then(|v| v.as_str()) {
      ctx.set_container(Some(container.to_string()));
    }
    let status = call
      .get("status")
      .and_then(|v| v.as_str())
      .unwrap_or("completed");
    failed |= status == "failed" || status == "incomplete";
    for out in call
      .get("outputs")
      .and_then(|v| v.as_array())
      .into_iter()
      .flatten()
    {
      match out.get("type").and_then(|t| t.as_str()) {
        Some("logs") => {
          if let Some(l) = out.get("logs").and_then(|l| l.as_str()) {
            logs.push(l.to_string());
          }
        }
        Some("image") => {
          if let Some(u) = out.get("url").and_then(|u| u.as_str()) {
            figures.push(u.to_string());
          }
        }
        _ => {}
      }
    }
  }
  let logs = logs.join("\n");
  if failed {
    return Err(if logs.trim().is_empty() {
      "The Python run did not finish.".to_string()
    } else {
      logs
    });
  }
  let images: Vec<ChatImageDto> = futures::future::join_all(
    figures
      .iter()
      .take(MAX_FIGURES_PER_CALL)
      .map(|url| store_figure(ctx, url)),
  )
  .await
  .into_iter()
  .flatten()
  .collect();
  Ok((logs, images))
}

/// A finished `code_interpreter_call` item: emit its result, store figures,
/// and return the item trimmed for replay (figures dropped — the model has
/// already seen them, and base64 would bloat every later step).
async fn finish_python_call(
  ui: &mut UiOut<'_>,
  ctx: &ToolCtx,
  item: &serde_json::Value,
  py: &mut std::collections::HashMap<String, PyCall>,
) -> serde_json::Value {
  let item_id = item
    .get("id")
    .and_then(|v| v.as_str())
    .unwrap_or_default()
    .to_string();
  if let Some(container) = item.get("container_id").and_then(|v| v.as_str()) {
    ctx.set_container(Some(container.to_string()));
  }
  if ctx.count_paid_use(Metric::PythonRuns, 0).await == 1 {
    usage::add_global_tokens(&ctx.db, usage::PYTHON_TOKENS).await;
  }
  let code = item
    .get("code")
    .and_then(|v| v.as_str())
    .unwrap_or_default()
    .to_string();
  let call = match py.remove(&item_id) {
    Some(call) => call,
    // No `output_item.added` seen: open the step now.
    None => {
      ui.end_parts().await;
      let idx = ctx.start_event(&item_id, PYTHON_TOOL, "", serde_json::json!({}));
      ui.tool_part(idx);
      send_json(
        ui.tx,
        serde_json::json!({"type": "tool-input-start", "toolCallId": item_id, "toolName": PYTHON_TOOL}),
      )
      .await;
      PyCall {
        idx,
        started: std::time::Instant::now(),
        code: String::new(),
        input_sent: false,
      }
    }
  };
  let code = if code.is_empty() { call.code } else { code };
  let arguments = serde_json::json!({
    "code": code,
    "container_id": ctx.container_id(),
  });
  ctx.set_event_input(call.idx, code.lines().next().unwrap_or(""), arguments);
  if !call.input_sent {
    send_json(
      ui.tx,
      serde_json::json!({
        "type": "tool-input-available",
        "toolCallId": item_id,
        "toolName": PYTHON_TOOL,
        "input": { "code": code },
      }),
    )
    .await;
  }

  let outputs = item
    .get("outputs")
    .and_then(|v| v.as_array())
    .cloned()
    .unwrap_or_default();
  let logs = outputs
    .iter()
    .filter(|o| o.get("type").and_then(|t| t.as_str()) == Some("logs"))
    .filter_map(|o| o.get("logs").and_then(|l| l.as_str()))
    .collect::<Vec<_>>()
    .join("\n");
  let figures: Vec<&str> = outputs
    .iter()
    .filter(|o| o.get("type").and_then(|t| t.as_str()) == Some("image"))
    .filter_map(|o| o.get("url").and_then(|u| u.as_str()))
    .take(MAX_FIGURES_PER_CALL)
    .collect();
  let images: Vec<ChatImageDto> =
    futures::future::join_all(figures.iter().map(|url| store_figure(ctx, url)))
      .await
      .into_iter()
      .flatten()
      .collect();

  let status = item
    .get("status")
    .and_then(|v| v.as_str())
    .unwrap_or("completed");
  let elapsed = call.started.elapsed().as_millis() as u64;
  if status == "failed" || status == "incomplete" {
    let err = if logs.trim().is_empty() {
      "The Python run did not finish.".to_string()
    } else {
      logs.clone()
    };
    ctx.finish_event(call.idx, &Err(err.clone()), elapsed);
    send_json(
      ui.tx,
      serde_json::json!({
        "type": "tool-output-error",
        "toolCallId": item_id,
        "errorText": clip(&err, 2_000),
      }),
    )
    .await;
  } else {
    ctx.finish_event(call.idx, &Ok(logs.clone()), elapsed);
    ctx.set_event_images(call.idx, images.clone());
    let images_json: Vec<serde_json::Value> = images
      .iter()
      .map(|i| serde_json::json!({ "id": i.id, "media_type": i.media_type, "url": i.url }))
      .collect();
    send_json(
      ui.tx,
      serde_json::json!({
        "type": "tool-output-available",
        "toolCallId": item_id,
        "output": { "logs": clip(&logs, 12_000), "images": images_json },
      }),
    )
    .await;
  }

  let mut replay = item.clone();
  if let Some(list) = replay.get_mut("outputs").and_then(|v| v.as_array_mut()) {
    list.retain(|o| o.get("type").and_then(|t| t.as_str()) == Some("logs"));
  }
  replay
}

/// One model step. `true` when the model asked for tools and the loop should continue.
async fn stream_step(
  http: &reqwest::Client,
  ui: &mut UiOut<'_>,
  ctx: &ToolCtx,
  model: &str,
  system: &str,
  input: &mut Vec<serde_json::Value>,
) -> Result<bool, String> {
  let res = post_step(http, ctx, model, system, input).await?;

  // Output items arrive whole (`response.output_item.done`); keep them in
  // stream order so the next step replays reasoning + calls faithfully.
  let mut items: Vec<serde_json::Value> = Vec::new();
  let mut calls: Vec<AccCall> = Vec::new();
  let mut py: std::collections::HashMap<String, PyCall> = std::collections::HashMap::new();
  let mut buf: Vec<u8> = Vec::new();
  let mut stream = res.bytes_stream();
  while let Some(chunk) = stream.next().await {
    // Dropping the stream cancels the model request.
    if ctx.stopped() {
      // The final usage report never arrives, but the input was billed:
      // estimate it (~4 characters per token), or Stop would be free.
      let chars: usize = system.len() + input.iter().map(|i| i.to_string().len()).sum::<usize>();
      ctx.add_tokens((chars / 4) as i64).await;
      return Ok(false);
    }
    ui.snapshot(ctx, false);
    let bytes = chunk.map_err(|e| format!("model stream failed: {e}"))?;
    buf.extend_from_slice(&bytes);
    while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
      let line_bytes: Vec<u8> = buf.drain(..=pos).collect();
      let line = String::from_utf8_lossy(&line_bytes);
      let Some(data) = line.trim().strip_prefix("data:") else {
        continue;
      };
      let data = data.trim();
      if data.is_empty() || data == "[DONE]" {
        continue;
      }
      let event: serde_json::Value = match serde_json::from_str(data) {
        Ok(v) => v,
        Err(_) => continue,
      };
      let event_type = event.get("type").and_then(|t| t.as_str()).unwrap_or("");
      // Sent once, on the step's last event (completed, incomplete or failed).
      let tokens = response_tokens(event.pointer("/response/usage"));
      if tokens > 0 {
        ctx.add_tokens(tokens).await;
      }
      match event_type {
        "response.output_text.delta" => {
          if let Some(text) = event
            .get("delta")
            .and_then(|d| d.as_str())
            .filter(|s| !s.is_empty())
          {
            ui.text_delta(text).await;
          }
        }
        // Reasoning models stream a summary (we ask for `summary: auto`), not
        // raw chain of thought, so this is safe to show.
        "response.reasoning_summary_text.delta" => {
          if let Some(text) = event
            .get("delta")
            .and_then(|d| d.as_str())
            .filter(|s| !s.is_empty())
          {
            ui.reasoning_delta(text).await;
          }
        }
        "response.reasoning_summary_part.added" => ui.reasoning_break().await,
        // Code interpreter: open the step as soon as the call starts, stream
        // the code as tool input, and finish it when the item is done.
        "response.output_item.added" => {
          let Some(item) = event.get("item") else {
            continue;
          };
          if item.get("type").and_then(|t| t.as_str()) != Some("code_interpreter_call") {
            continue;
          }
          let item_id = item
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
          if item_id.is_empty() || py.contains_key(&item_id) {
            continue;
          }
          ui.end_parts().await;
          let idx = ctx.start_event(&item_id, PYTHON_TOOL, "", serde_json::json!({}));
          ui.tool_part(idx);
          send_json(
            ui.tx,
            serde_json::json!({"type": "tool-input-start", "toolCallId": item_id, "toolName": PYTHON_TOOL}),
          )
          .await;
          py.insert(
            item_id,
            PyCall {
              idx,
              started: std::time::Instant::now(),
              code: String::new(),
              input_sent: false,
            },
          );
        }
        "response.code_interpreter_call_code.delta" => {
          let item_id = event.get("item_id").and_then(|v| v.as_str()).unwrap_or("");
          let delta = event.get("delta").and_then(|v| v.as_str()).unwrap_or("");
          if let Some(call) = py.get_mut(item_id)
            && !delta.is_empty()
            && !call.input_sent
          {
            let prefix = if call.code.is_empty() {
              "{\"code\":\""
            } else {
              ""
            };
            call.code.push_str(delta);
            send_json(
              ui.tx,
              serde_json::json!({
                "type": "tool-input-delta",
                "toolCallId": item_id,
                "inputTextDelta": format!("{prefix}{}", json_str_inner(delta)),
              }),
            )
            .await;
          }
        }
        "response.code_interpreter_call_code.done" => {
          let item_id = event.get("item_id").and_then(|v| v.as_str()).unwrap_or("");
          if let Some(call) = py.get_mut(item_id) {
            if let Some(code) = event.get("code").and_then(|v| v.as_str()) {
              call.code = code.to_string();
            }
            call.input_sent = true;
            ctx.set_event_input(
              call.idx,
              call.code.lines().next().unwrap_or(""),
              serde_json::json!({ "code": call.code }),
            );
            send_json(
              ui.tx,
              serde_json::json!({
                "type": "tool-input-available",
                "toolCallId": item_id,
                "toolName": PYTHON_TOOL,
                "input": { "code": call.code },
              }),
            )
            .await;
          }
        }
        "response.output_item.done" => {
          let Some(item) = event.get("item") else {
            continue;
          };
          match item.get("type").and_then(|t| t.as_str()).unwrap_or("") {
            "function_call" => calls.push(AccCall {
              id: item
                .get("call_id")
                .and_then(|c| c.as_str())
                .unwrap_or_default()
                .to_string(),
              name: item
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or_default()
                .to_string(),
              arguments: item
                .get("arguments")
                .and_then(|a| a.as_str())
                .unwrap_or("{}")
                .to_string(),
            }),
            // Reasoning and message items must be replayed to keep the model's
            // chain coherent; `function_call` items are rebuilt from `calls`.
            "reasoning" | "message" => items.push(item.clone()),
            "code_interpreter_call" => {
              let replay = finish_python_call(ui, ctx, item, &mut py).await;
              items.push(replay);
            }
            _ => {}
          }
        }
        "response.failed" | "response.incomplete" | "error" => {
          let msg = event
            .pointer("/response/error/message")
            .or_else(|| event.pointer("/error/message"))
            .or_else(|| event.get("message"))
            .and_then(|m| m.as_str())
            .unwrap_or("model error");
          return Err(msg.to_string());
        }
        _ => {}
      }
    }
  }

  if calls.is_empty() {
    return Ok(false);
  }
  input.extend(items);
  // Close the open text/reasoning segment so the tool parts land after it.
  ui.end_parts().await;

  let mut pending = Vec::new();
  for (i, call) in calls.into_iter().enumerate() {
    let id = if call.id.is_empty() {
      format!("call_{i}")
    } else {
      call.id
    };
    let args: serde_json::Value =
      serde_json::from_str(&call.arguments).unwrap_or_else(|_| serde_json::json!({}));
    if is_hidden_tool(&call.name) {
      pending.push((id, call.name, args, None));
      continue;
    }
    let idx = ctx.start_event(&id, &call.name, &input_summary(&args), args.clone());
    ui.tool_part(idx);
    send_json(
      ui.tx,
      serde_json::json!({
        "type": "tool-input-start",
        "toolCallId": id,
        "toolName": call.name,
      }),
    )
    .await;
    send_json(
      ui.tx,
      serde_json::json!({
        "type": "tool-input-available",
        "toolCallId": id,
        "toolName": call.name,
        "input": args,
      }),
    )
    .await;
    pending.push((id, call.name, args, Some(idx)));
  }

  let mut futs = FuturesUnordered::new();
  for (id, name, args, idx) in pending {
    let ctx = ctx.clone();
    futs.push(async move {
      let started = std::time::Instant::now();
      let (result, sources, images) = if name == PYTHON_TOOL {
        match run_python(&ctx, &arg_str(&args, "code")).await {
          Ok((logs, images)) => (Ok(logs), vec![], Some(images)),
          Err(e) => (Err(e), vec![], None),
        }
      } else {
        let (result, sources) = execute_named(&ctx, &name, &args).await;
        (result, sources, None)
      };
      let elapsed = started.elapsed().as_millis() as u64;
      (id, name, args, idx, result, sources, images, elapsed)
    });
  }
  // Show the running tools to anyone following the reply.
  ui.snapshot(ctx, true);
  let mut done = Vec::new();
  loop {
    let next = tokio::select! {
      next = futs.next() => next,
      () = ctx.wait_stopped() => return Ok(false),
    };
    let Some((id, name, args, idx, result, sources, images, elapsed)) = next else {
      break;
    };
    // Hidden tools: the model gets the result below, the UI sees nothing.
    let Some(idx) = idx else {
      done.push((id, name, args, result));
      continue;
    };
    ctx.finish_event(idx, &result, elapsed);
    if name == PYTHON_TOOL {
      // Remember the container so later turns reuse it (see `last_container`).
      let code = arg_str(&args, "code");
      ctx.set_event_input(
        idx,
        code.lines().next().unwrap_or(""),
        serde_json::json!({ "code": code, "container_id": ctx.container_id() }),
      );
    }
    for source in sources {
      if ctx.push_source(source.clone()) {
        emit_source(ui.tx, &source).await;
      }
    }
    match &result {
      Ok(text) => {
        // `python` output uses the `{ logs, images }` shape the UI renders.
        let output = match &images {
          Some(images) => {
            ctx.set_event_images(idx, images.clone());
            let images_json: Vec<serde_json::Value> = images
              .iter()
              .map(|i| serde_json::json!({ "id": i.id, "media_type": i.media_type, "url": i.url }))
              .collect();
            serde_json::json!({ "logs": clip(text, 12_000), "images": images_json })
          }
          None => serde_json::json!(clip(text, 12_000)),
        };
        send_json(
          ui.tx,
          serde_json::json!({
            "type": "tool-output-available",
            "toolCallId": id,
            "output": output,
          }),
        )
        .await;
      }
      Err(err) => {
        send_json(
          ui.tx,
          serde_json::json!({
            "type": "tool-output-error",
            "toolCallId": id,
            "errorText": clip(err, 2_000),
          }),
        )
        .await;
      }
    }
    // The model can't see figures; tell it they reached the user.
    let result = match (result, &images) {
      (Ok(text), Some(images)) if !images.is_empty() => Ok(format!(
        "{text}\n[{} figure(s) rendered and shown to the user]",
        images.len()
      )),
      (Ok(text), Some(_)) if text.trim().is_empty() => {
        Ok("(no output: print what you need to see)".to_string())
      }
      (result, _) => result,
    };
    done.push((id, name, args, result));
    ui.snapshot(ctx, true);
  }
  // Responses items are positional, not keyed: each `function_call` must be
  // immediately followed by its own `function_call_output`, in call order.
  for (id, name, args, result) in &done {
    input.push(serde_json::json!({
      "type": "function_call",
      "call_id": id,
      "name": name,
      "arguments": args.to_string(),
    }));
    input.push(serde_json::json!({
      "type": "function_call_output",
      "call_id": id,
      "output": match result {
        Ok(text) => clip(text, 24_000),
        Err(err) => format!("Error: {err}"),
      },
    }));
  }
  Ok(true)
}

/// Run the turn to its end. `false` when it failed before writing anything,
/// so the message should not count against the user's limit.
async fn run_agent(
  ui: &mut UiOut<'_>,
  ctx: &ToolCtx,
  model: &str,
  system: &str,
  input: &mut Vec<serde_json::Value>,
) -> bool {
  let http = match reqwest::Client::builder()
    .timeout(std::time::Duration::from_secs(180))
    .build()
  {
    Ok(c) => c,
    Err(e) => {
      ui.fail(&format!("search client failed: {e}")).await;
      return false;
    }
  };
  for _ in 0..MAX_AGENT_STEPS {
    if ctx.stopped() {
      break;
    }
    match stream_step(&http, ui, ctx, model, system, input).await {
      Ok(true) => {}
      Ok(false) => break,
      Err(e) if ctx.stopped() => {
        eprintln!("chat {}: step ended after stop: {e}", ctx.chat_id);
        break;
      }
      Err(e) => {
        let answered = !ui.answer.trim().is_empty();
        ui.fail(&e).await;
        return answered;
      }
    }
  }
  if ctx.stopped() {
    ui.close_stopped().await;
  } else {
    ui.close().await;
  }
  true
}

/// UI-message body from `@ai-sdk/svelte`. Parts other than text (tools,
/// reasoning, sources) are accepted and skipped.
#[derive(Deserialize)]
pub struct TurnRequest {
  messages: Vec<TurnMessage>,
  /// The browser's IANA timezone (`Asia/Kolkata`). Missing / unknown → UTC.
  #[serde(default)]
  timezone: Option<String>,
}

#[derive(Deserialize)]
pub struct TurnMessage {
  role: String,
  #[serde(default)]
  parts: Vec<TurnPart>,
}

#[derive(Deserialize)]
pub struct TurnPart {
  #[serde(rename = "type", default)]
  part_type: String,
  #[serde(default)]
  text: Option<String>,
}

/// The code-interpreter container the last `python` call in this chat used,
/// so a follow-up turn can keep working with the same variables.
fn last_container(transcript: &[ChatMessageDto]) -> Option<String> {
  transcript.iter().rev().find_map(|m| {
    m.parts
      .iter()
      .rev()
      .filter_map(|p| p.tool.as_ref())
      .filter(|t| t.name == PYTHON_TOOL)
      .find_map(|t| {
        t.arguments
          .get("container_id")
          .and_then(|c| c.as_str())
          .filter(|c| c.starts_with("cntr_"))
          .map(str::to_string)
      })
  })
}

fn latest_user_text(messages: &[TurnMessage]) -> String {
  messages
    .iter()
    .rev()
    .find(|m| m.role == "user")
    .map(|m| {
      m.parts
        .iter()
        .filter(|p| p.part_type == "text" || p.part_type.is_empty())
        .filter_map(|p| p.text.clone())
        .collect::<Vec<_>>()
        .join("")
    })
    .unwrap_or_default()
}

/// `POST /api/chats/:id/messages` — one agentic turn, streamed as SSE in
/// Vercel AI SDK UI format. Saves the user message first, then streams;
/// the background task saves the assistant message + sources on completion.
async fn send_message(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
  Json(body): Json<TurnRequest>,
) -> Response {
  let content = latest_user_text(&body.messages).trim().to_string();
  if content.is_empty() || content.chars().count() > 8000 {
    return error_response(StatusCode::BAD_REQUEST, "content must be 1-8000 characters");
  }
  let chat_model_id = state.config.chat_model.clone();
  let chat_key = match chat_api_key(&state.config, &chat_model_id) {
    Some(k) => k,
    None => {
      return error_response(
        StatusCode::BAD_GATEWAY,
        "chat is not configured on this server",
      );
    }
  };
  let openai_api_key = state.config.openai_api_key.clone().unwrap_or_default();
  // Validates the configured model id the same way the title call does.
  if let Err(e) = chat_model(&chat_model_id, &chat_key) {
    return error_response(StatusCode::BAD_GATEWAY, e);
  }
  let chat = match owned_chat(&state.db, auth.user_id(), &id).await {
    Ok(c) => c,
    Err(e) => return e,
  };
  // One reply at a time (another tab, or this page before a reload).
  if super::chat_live::fresh_message(chat.live_turn.as_ref()).is_some() {
    return error_response(
      StatusCode::CONFLICT,
      "A reply is still being written. Wait for it, or press Stop.",
    );
  }
  let limits = &state.config.limits;
  if let Err(e) = usage::require_ai_budget(&state).await {
    return e.into_response();
  }
  if let Err(e) = usage::require_left(&state.db, limits, auth.user_id(), Metric::ChatTokens).await {
    return e.into_response();
  }
  let charge =
    match usage::try_consume(&state.db, limits, auth.user_id(), Metric::ChatMessages, 1).await {
      Ok(charge) => charge,
      Err(e) => return e.into_response(),
    };
  let mut transcript = parse_messages(&chat.messages);
  let first_turn = !transcript.iter().any(|m| m.role == "assistant");
  // A retry of a turn that never got an answer re-sends the same text: reuse
  // the saved user message instead of appending a duplicate.
  let is_retry = transcript
    .last()
    .is_some_and(|m| m.role == "user" && m.content.trim() == content);
  if !is_retry {
    transcript.push(ChatMessageDto {
      role: "user".to_string(),
      content: content.clone(),
      sources: vec![],
      tool_calls: vec![],
      reasoning: String::new(),
      parts: vec![],
      created_at: chrono::Utc::now().to_rfc3339(),
    });
    // Persist the user turn before streaming so it survives any failure below.
    if let Err(e) = save_transcript(&state.db, &chat.id, &transcript).await {
      usage::refund(&state.db, &charge, charge.amount()).await;
      return error_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        format!("database error: {e}"),
      );
    }
  }

  if let Err(e) = super::chat_live::start(&state.db, &chat.id).await {
    eprintln!("chat {}: marking reply as live failed: {e}", chat.id);
  }

  let doc_scope = doc_scope_of(&chat.scope);
  let note = scope_note(&state.db, auth.user_id(), &chat.scope).await;
  let prompt = if note.is_empty() {
    SYSTEM_PROMPT.to_string()
  } else {
    format!("{SYSTEM_PROMPT}\n\n{note}")
  };
  let allowed = AllowedTools::check(&state, auth.user_id()).await;
  let prompt = match allowed.note() {
    Some(note) => format!("{prompt}\n\n{note}"),
    None => prompt,
  };
  // Last line: when the conversation started (the first user message), so
  // the prompt stays identical on every turn of this chat. The live clock is
  // the `get_current_time` tool.
  let timezone = crate::utils::clock::parse_tz(body.timezone.as_deref());
  let started = transcript
    .iter()
    .find(|m| m.role == "user")
    .and_then(|m| chrono::DateTime::parse_from_rfc3339(&m.created_at).ok())
    .map(|t| t.with_timezone(&chrono::Utc))
    .unwrap_or_else(chrono::Utc::now);
  let prompt = format!(
    "{prompt}\n\n{}",
    crate::utils::clock::conversation_start_note(started, timezone)
  );
  let mut input = history_items(&transcript);
  let ctx = ToolCtx {
    db: state.db.clone(),
    user_id: auth.user_id().to_string(),
    openai_api_key,
    chat_api_key: chat_key.clone(),
    embedding_model: state.config.embedding_model.clone(),
    web_search_model: state.config.web_search_model.clone(),
    sources: Arc::new(Mutex::new(Vec::new())),
    events: Arc::new(Mutex::new(Vec::new())),
    notify: Arc::new(tokio::sync::Notify::new()),
    scope: doc_scope,
    s3: state.s3.clone(),
    bucket: state.config.s3_bucket.clone(),
    chat_id: chat.id.clone(),
    container: Arc::new(Mutex::new(last_container(&transcript))),
    markers: Arc::new(Mutex::new(std::collections::HashMap::new())),
    stop: Arc::new(std::sync::atomic::AtomicBool::new(false)),
    timezone,
    allowed,
    paid_uses: Arc::default(),
  };
  let message_id = format!("msg_{}", crate::utils::id::new_id());
  let (mut tx, rx) = futures::channel::mpsc::channel::<Result<Event, Infallible>>(32);
  let db = state.db.clone();
  let chat_id = chat.id.clone();
  spawn_after_response(async move {
    send_json(
      &mut tx,
      serde_json::json!({"type": "start", "messageId": message_id}),
    )
    .await;
    let mut ui = UiOut::new(&mut tx, message_id);
    ui.live = Some(super::chat_live::spawn_writer(
      db.clone(),
      chat_id.clone(),
      ctx.stop.clone(),
    ));
    if !run_agent(&mut ui, &ctx, &chat_model_id, &prompt, &mut input).await {
      usage::refund(&db, &charge, charge.amount()).await;
    }
    ui.live = None; // ends the live writer; finish_turn clears liveTurn
    let answer = ui.answer.clone();
    let parts = ui.saved_parts(&ctx.tool_calls());
    // Persist even if the client already disconnected (send errors ignored).
    finish_turn(
      &db,
      &chat_id,
      &ctx,
      &chat_key,
      &chat_model_id,
      first_turn,
      answer,
      parts,
    )
    .await;
  });

  let mut res = Sse::new(rx).keep_alive(KeepAlive::new()).into_response();
  // Header the Vercel client stack expects on UI message streams.
  if let Ok(name) = axum::http::HeaderName::from_bytes(b"x-vercel-ai-ui-message-stream") {
    res
      .headers_mut()
      .insert(name, axum::http::HeaderValue::from_static("v1"));
  }
  // Anti-buffering: proxies (Vite dev, CDNs) must not hold SSE back —
  // buffered chunks are the classic "streaming arrives all at once" bug.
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

async fn send_json(
  tx: &mut futures::channel::mpsc::Sender<Result<Event, Infallible>>,
  value: serde_json::Value,
) {
  // Async send (not try_send): a full buffer must apply backpressure, never
  // drop. Dropping `text-end`/`finish` leaves the Svelte Chat client hanging
  // in streaming state forever — the "stuck on Thinking…" hang. A
  // disconnected client just errors here; the task keeps consuming the model
  // stream so the answer still persists via finish_turn.
  let _ = tx.send(Ok(Event::default().data(value.to_string()))).await;
}

/// Append the final assistant message (+ tool sources), clear the live turn,
/// and generate a title for first turns. Best-effort: failures are logged,
/// never surfaced.
#[allow(clippy::too_many_arguments)]
async fn finish_turn(
  db: &DbPool,
  chat_id: &str,
  ctx: &ToolCtx,
  api_key: &str,
  chat_model_id: &str,
  first_turn: bool,
  answer: String,
  parts: Vec<ChatPartDto>,
) {
  let answer = answer.trim().to_string();
  let sources = ctx.sources.lock().map(|g| g.clone()).unwrap_or_default();
  let Ok(Some(chat)) = chats::Entity::find_by_id(chat_id).one(db).await else {
    // Still clear the live turn so the chat does not look busy.
    if let Err(e) = super::chat_live::finish(db, chat_id, None).await {
      eprintln!("chat {chat_id}: clearing live reply failed: {e}");
    }
    return;
  };
  {
    let mut transcript = parse_messages(&chat.messages);
    // Avoid double-appending if a retry re-ran the turn.
    let already = transcript
      .iter()
      .rev()
      .find(|m| m.role == "assistant")
      .map(|m| m.content.trim() == answer && !answer.is_empty())
      .unwrap_or(false);
    let append = !answer.is_empty() && !already;
    if append {
      transcript.push(ChatMessageDto {
        role: "assistant".to_string(),
        content: answer.clone(),
        sources,
        // Reasoning and tool calls live in `parts`, in stream order.
        tool_calls: vec![],
        reasoning: String::new(),
        parts,
        created_at: chrono::Utc::now().to_rfc3339(),
      });
    }
    // One write: the answer lands and the live turn goes away together.
    let saved = append.then(|| serde_json::to_value(&transcript).unwrap_or_default());
    if let Err(e) = super::chat_live::finish(db, &chat.id, saved).await {
      eprintln!("chat {chat_id}: failed to save assistant message: {e}");
      return;
    }
    // Name the chat on its first answer — and on later turns while it still
    // has the default name (an earlier attempt may have failed). Runs as its
    // own task so it never delays the next turn.
    let untitled = first_turn || chat.title.trim() == DEFAULT_TITLE;
    if untitled && !answer.is_empty() {
      let db = db.clone();
      let chat_id = chat_id.to_string();
      let api_key = api_key.to_string();
      let model = chat_model_id.to_string();
      let user_id = ctx.user_id.clone();
      tokio::spawn(async move {
        match generate_title(&api_key, &model, &transcript).await {
          Ok((title, tokens)) => {
            usage::add_chat_tokens(&db, &user_id, tokens).await;
            if let Err(e) = set_title_if(&db, &chat_id, &title, true).await {
              eprintln!("chat {chat_id}: saving title failed: {e}");
            }
          }
          Err(e) => eprintln!("chat {chat_id}: title generation failed: {e}"),
        }
      });
    }
  }
}

const DEFAULT_TITLE: &str = "New chat";

/// Save a title. `only_default`: skip if the user renamed it meanwhile.
async fn set_title_if(
  db: &DbPool,
  chat_id: &str,
  title: &str,
  only_default: bool,
) -> Result<Option<chats::Model>, sea_orm::DbErr> {
  let Some(chat) = chats::Entity::find_by_id(chat_id).one(db).await? else {
    return Ok(None);
  };
  if only_default && chat.title.trim() != DEFAULT_TITLE {
    return Ok(Some(chat));
  }
  let mut active: chats::ActiveModel = chat.into();
  active.title = Set(title.to_string());
  Ok(Some(active.update(db).await?))
}

async fn save_transcript(
  db: &DbPool,
  chat_id: &str,
  transcript: &[ChatMessageDto],
) -> Result<(), sea_orm::DbErr> {
  if let Some(chat) = chats::Entity::find_by_id(chat_id).one(db).await? {
    let mut active: chats::ActiveModel = chat.into();
    active.messages = Set(serde_json::to_value(transcript).unwrap_or_default());
    active.update(db).await?;
  }
  Ok(())
}

/// A short chat title from the conversation so far, via the Responses API
/// (the same endpoint and model as the agent; low reasoning keeps it quick),
/// and the tokens it took.
async fn generate_title(
  api_key: &str,
  chat_model_id: &str,
  transcript: &[ChatMessageDto],
) -> Result<(String, i64), String> {
  let excerpt = transcript
    .iter()
    .filter(|m| !m.content.trim().is_empty())
    .take(4)
    .map(|m| {
      let who = if m.role == "assistant" {
        "Assistant"
      } else {
        "User"
      };
      format!("{who}: {}", snippet(&m.content, 400))
    })
    .collect::<Vec<_>>()
    .join("\n\n");
  if excerpt.is_empty() {
    return Err("nothing to title yet".to_string());
  }
  let client = reqwest::Client::builder()
    .timeout(std::time::Duration::from_secs(45))
    .build()
    .map_err(|e| format!("client: {e}"))?;
  let res = client
    .post(responses_url(chat_model_id))
    .bearer_auth(api_key)
    .json(&serde_json::json!({
      "model": chat_model_id,
      "instructions": "Write a title for this conversation: 2 to 6 words, Title Case, naming the specific topic (not 'Question about…' or 'Chat'). Plain text only — no quotes, markdown, emoji, or trailing punctuation. Reply with the title and nothing else.",
      "input": excerpt,
      "reasoning": { "effort": "low" },
      "max_output_tokens": 600,
      "store": false,
    }))
    .send()
    .await
    .map_err(|e| format!("request: {e}"))?;
  let status = res.status();
  let body: serde_json::Value = res.json().await.map_err(|e| format!("decode: {e}"))?;
  if !status.is_success() {
    return Err(format!(
      "HTTP {status}: {}",
      snippet(&body.to_string(), 300)
    ));
  }
  let text = body
    .get("output")
    .and_then(|o| o.as_array())
    .into_iter()
    .flatten()
    .filter(|item| item.get("type").and_then(|t| t.as_str()) == Some("message"))
    .filter_map(|item| item.get("content").and_then(|c| c.as_array()))
    .flatten()
    .filter_map(|part| part.get("text").and_then(|t| t.as_str()))
    .collect::<String>();
  let title = clean_title(&text).ok_or_else(|| "model returned no title".to_string())?;
  Ok((title, response_tokens(body.get("usage"))))
}

/// First line, without quotes/markdown/trailing punctuation, max 80 chars.
fn clean_title(raw: &str) -> Option<String> {
  let line = raw.lines().map(str::trim).find(|l| !l.is_empty())?;
  let line = line.replace(['*', '`', '#'], "");
  let line = line.trim();
  let line = line
    .strip_prefix("Title:")
    .or_else(|| line.strip_prefix("title:"))
    .unwrap_or(line);
  let title = line
    .trim()
    .trim_matches(|c: char| matches!(c, '"' | '\'' | '“' | '”' | '‘' | '’'))
    .trim_end_matches(['.', '!', ':', ';'])
    .trim();
  let title: String = title.chars().take(80).collect();
  (!title.is_empty()).then_some(title)
}

/// `POST /api/chats/:id/stop` — stop the reply being written, wherever it
/// runs. What was written so far is kept.
#[utoipa::path(
    post,
    path = "/api/chats/{id}/stop",
    operation_id = "chat.stopReply",
    tag = "chat",
    security(("bearer" = [])),
    params(("id" = String, Path, description = "Chat id")),
    responses(
        (status = 204, description = "Stop requested (or no reply was running)"),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "Chat not found", body = ErrorBody),
    )
)]
pub async fn stop_reply(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
) -> Response {
  if let Err(e) = owned_chat(&state.db, auth.user_id(), &id).await {
    return e;
  }
  match super::chat_live::request_stop(&state.db, &id).await {
    Ok(_) => StatusCode::NO_CONTENT.into_response(),
    Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  }
}

/// `POST /api/chats/:id/title` — regenerate the title from the conversation.
#[utoipa::path(
    post,
    path = "/api/chats/{id}/title",
    operation_id = "chat.regenerateTitle",
    tag = "chat",
    security(("bearer" = [])),
    params(("id" = String, Path, description = "Chat id")),
    responses(
        (status = 200, description = "Chat with its new title", body = ChatDto),
        (status = 400, description = "Nothing to title yet", body = ErrorBody),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 404, description = "Chat not found", body = ErrorBody),
        (status = 429, description = "Daily AI limit reached", body = ErrorBody),
        (status = 502, description = "Title model failed", body = ErrorBody),
    )
)]
pub async fn regenerate_title(
  State(state): State<AppState>,
  auth: AuthUser,
  Path(id): Path<String>,
) -> Response {
  let chat = match owned_chat(&state.db, auth.user_id(), &id).await {
    Ok(c) => c,
    Err(e) => return e,
  };
  let Some(api_key) = chat_api_key(&state.config, &state.config.chat_model) else {
    return error_response(
      StatusCode::BAD_GATEWAY,
      "chat is not configured on this server",
    );
  };
  let transcript = parse_messages(&chat.messages);
  if !transcript.iter().any(|m| m.role == "assistant") {
    return error_response(StatusCode::BAD_REQUEST, "ask something first");
  }
  if let Err(e) = usage::require_ai_budget(&state).await {
    return e.into_response();
  }
  let limits = &state.config.limits;
  if let Err(e) = usage::require_left(&state.db, limits, auth.user_id(), Metric::ChatTokens).await {
    return e.into_response();
  }
  let title = match generate_title(&api_key, &state.config.chat_model, &transcript).await {
    Ok((title, tokens)) => {
      usage::add_chat_tokens(&state.db, auth.user_id(), tokens).await;
      title
    }
    Err(e) => return error_response(StatusCode::BAD_GATEWAY, format!("title failed: {e}")),
  };
  match set_title_if(&state.db, &id, &title, false).await {
    Ok(Some(model)) => Json(to_dto(&state, model).await).into_response(),
    Ok(None) => error_response(StatusCode::NOT_FOUND, "chat not found"),
    Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "database error"),
  }
}

#[cfg(test)]
mod tests {
  use super::{
    ChatMessageDto, ChatPartDto, ChatToolCallDto, PYTHON_TOOL, TurnMessage, TurnPart,
    assign_marker, clean_title, ilike_contains, json_str_inner, last_container, latest_user_text,
    reasoning_effort, responses_url,
  };

  #[test]
  fn citation_markers_run_across_calls() {
    let mut m = std::collections::HashMap::new();
    assert_eq!(assign_marker(&mut m, "W", "url:a"), "W1");
    assert_eq!(assign_marker(&mut m, "S", "chunk:7"), "S1");
    assert_eq!(assign_marker(&mut m, "W", "url:b"), "W2");
    // A later search that finds the same page reuses its marker.
    assert_eq!(assign_marker(&mut m, "W", "url:a"), "W1");
    assert_eq!(assign_marker(&mut m, "S", "chunk:9"), "S2");
  }

  #[test]
  fn cleans_titles() {
    assert_eq!(
      clean_title("\"Linear Regression Basics.\"\n").as_deref(),
      Some("Linear Regression Basics")
    );
    assert_eq!(
      clean_title("**Title:** BCA Syllabus Overview").as_deref(),
      Some("BCA Syllabus Overview")
    );
    assert_eq!(clean_title("  \n "), None);
  }

  #[test]
  fn escapes_like_wildcards() {
    assert_eq!(ilike_contains(r"100%_a\b"), r"%100\%\_a\\b%");
  }

  #[test]
  fn luna_uses_low_reasoning() {
    assert_eq!(reasoning_effort("gpt-6-luna"), "low");
    assert_eq!(reasoning_effort("gpt-4o-mini"), "medium");
  }

  #[test]
  fn model_provider_selects_responses_endpoint() {
    assert_eq!(
      responses_url("anthropic/claude-haiku-5.5"),
      "https://openrouter.ai/api/v1/responses"
    );
    assert_eq!(
      responses_url("gpt-6-luna"),
      "https://api.openai.com/v1/responses"
    );
  }

  #[test]
  fn follow_up_ignores_tool_parts() {
    let messages = vec![
      TurnMessage {
        role: "user".into(),
        parts: vec![TurnPart {
          part_type: "text".into(),
          text: Some("first".into()),
        }],
      },
      TurnMessage {
        role: "assistant".into(),
        parts: vec![
          TurnPart {
            part_type: "tool-web_search".into(),
            text: None,
          },
          TurnPart {
            part_type: "text".into(),
            text: Some("answer".into()),
          },
        ],
      },
      TurnMessage {
        role: "user".into(),
        parts: vec![TurnPart {
          part_type: "text".into(),
          text: Some("  a similar model  ".into()),
        }],
      },
    ];
    assert_eq!(latest_user_text(&messages), "  a similar model  ");
  }

  #[test]
  fn code_deltas_stay_valid_json() {
    let deltas = ["print(\"a\\tb\")", "\nx = {'k': 1}"];
    let mut streamed = String::from("{\"code\":\"");
    for d in deltas {
      streamed.push_str(&json_str_inner(d));
    }
    streamed.push_str("\"}");
    let parsed: serde_json::Value = serde_json::from_str(&streamed).unwrap();
    assert_eq!(parsed["code"], deltas.concat());
  }

  #[test]
  fn python_is_a_function_tool_off_openai() {
    let all = super::AllowedTools {
      web: true,
      python: true,
    };
    let hosted = super::tool_defs(None, true, all);
    assert_eq!(hosted[0]["type"], "code_interpreter");
    let fallback = super::tool_defs(Some("cntr_1"), false, all);
    assert_eq!(fallback[0]["type"], "function");
    assert_eq!(fallback[0]["name"], PYTHON_TOOL);
    assert!(!fallback.iter().any(|t| t["type"] == "code_interpreter"));
  }

  #[test]
  fn used_up_tools_are_not_offered() {
    let none = super::AllowedTools {
      web: false,
      python: false,
    };
    for hosted in [true, false] {
      let tools = super::tool_defs(None, hosted, none);
      assert!(!tools.iter().any(|t| t["type"] == "code_interpreter"));
      assert!(
        !tools
          .iter()
          .any(|t| t["name"] == "web_search" || t["name"] == PYTHON_TOOL)
      );
      assert!(tools.iter().any(|t| t["name"] == "search_documents"));
    }
    assert!(none.note().unwrap().contains("web_search and python"));
  }

  #[test]
  fn reuses_last_python_container() {
    let call = |name: &str, container: &str| ChatPartDto {
      kind: "tool".into(),
      text: String::new(),
      tool: Some(ChatToolCallDto {
        name: name.into(),
        input: String::new(),
        arguments: serde_json::json!({ "container_id": container }),
        status: "done".into(),
        output: None,
        call_id: String::new(),
        duration_ms: None,
        images: vec![],
      }),
    };
    let msg = |parts: Vec<ChatPartDto>| ChatMessageDto {
      role: "assistant".into(),
      content: "x".into(),
      sources: vec![],
      tool_calls: vec![],
      reasoning: String::new(),
      parts,
      created_at: String::new(),
    };
    let transcript = vec![
      msg(vec![call(PYTHON_TOOL, "cntr_old")]),
      msg(vec![
        call(PYTHON_TOOL, "cntr_new"),
        call("web_search", "cntr_x"),
      ]),
      msg(vec![]),
    ];
    assert_eq!(last_container(&transcript).as_deref(), Some("cntr_new"));
    assert_eq!(last_container(&[]), None);
  }
}
