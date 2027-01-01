//! OpenAPI document composition (paths collected via [`utoipa_axum::OpenApiRouter`] in route modules).

use utoipa::Modify;
use utoipa::OpenApi;
use utoipa::openapi::security::{ApiKey, ApiKeyValue, SecurityScheme};

use crate::auth::ErrorBody;
use crate::routes::chat::{
  ChatDto, ChatListItemDto, ChatListPageDto, ChatMessageDto, ChatPartDto, ChatSourceDto,
  ChatToolCallDto, RenameChatBody,
};
use crate::routes::files::{
  DownloadResponse, FileDto, MoveFileBody, PresignUploadBody, PresignUploadResponse, RenameFileBody,
};
use crate::routes::folders::{CreateFolderBody, FolderDto, MoveFolderBody, RenameFolderBody};
use crate::routes::search::{
  RelatedSearchBody, RelatedSearchResponse, SearchBody, SearchHit, SearchResponse,
};
use crate::routes::usage::{UsageDto, UsageMeterDto};

/// Root OpenAPI document; operation paths are registered by nested [`utoipa_axum::OpenApiRouter`]s.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Koshadrive API",
        version = "0.1.0",
        description = "File drive API: presigned R2 uploads, folders, files, hybrid document search."
    ),
    components(schemas(
        ErrorBody,
        FolderDto,
        CreateFolderBody,
        RenameFolderBody,
        MoveFolderBody,
        FileDto,
        PresignUploadBody,
        PresignUploadResponse,
        DownloadResponse,
        MoveFileBody,
        RenameFileBody,
        SearchBody,
        SearchHit,
        SearchResponse,
        RelatedSearchBody,
        RelatedSearchResponse,
        ChatDto,
        ChatListItemDto,
        ChatListPageDto,
        ChatMessageDto,
        ChatPartDto,
        ChatSourceDto,
        ChatToolCallDto,
        RenameChatBody,
        UsageDto,
        UsageMeterDto,
    )),
    modifiers(&SecurityAddon),
    tags(
        (name = "drive", description = "Folders and files (session cookie required)"),
        (name = "search", description = "Hybrid document search (session cookie required)"),
        (name = "chat", description = "AI chat sessions (session cookie required)"),
        (name = "voice", description = "Voice input transcription (session cookie required)"),
        (name = "usage", description = "Usage and limits (session cookie required)")
    )
)]
pub struct ApiDoc;

struct SecurityAddon;

impl Modify for SecurityAddon {
  fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
    if let Some(components) = openapi.components.as_mut() {
      components.add_security_scheme(
        "session",
        SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::new(
          "better-auth.session_token",
        ))),
      );
    }
  }
}

/// Build the merged OpenAPI spec (used by `gen-openapi` and optional runtime export).
pub fn openapi() -> utoipa::openapi::OpenApi {
  let (_, api) = crate::app::openapi_router().split_for_parts();
  api
}
