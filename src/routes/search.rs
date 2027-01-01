//! Hybrid document search: Postgres FTS (`tsvector`) + vector cosine.
//!
//! The query is embedded with OpenAI (`text-embedding-3-large`, requested at
//! 1536 dims) and one SQL query blends both signals with equal weights:
//! `score = 0.5 * ts_rank + 0.5 * (1 - cosine_distance)`.
//! Rows match when **either** signal hits, so fresh chunks (embedding NULL)
//! are still findable via FTS. Without `OPENAI_API_KEY` (or when the
//! embed call fails) the endpoint degrades to FTS-only and says so
//! (`mode: "fts"`) instead of erroring.
//!
//! `POST /api/search/related` is a second, independent request the UI fires
//! alongside the main one for short queries: an LLM expands the query into
//! related keywords ([`crate::utils::query_expansion`]) and those run as a
//! keyword search, so "japan" also finds a passage that only says "Tokyo".
//! It never fails the search: no key / a provider error → no related hits.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use sea_orm::{DbBackend, FromQueryResult, Statement};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::auth::{AuthUser, ErrorBody, error_response};
use crate::state::AppState;
use crate::utils::limits::Metric;
use crate::utils::usage;

/// FTS weight in the blended score (vector weight is `1 - FTS_WEIGHT`).
pub const FTS_WEIGHT: f64 = 0.5;

/// Default minimum cosine similarity for a semantic match.
///
/// Measured against the dev corpus: paraphrases of indexed text score
/// 0.32–0.63, while queries unrelated to the corpus peak at 0.06–0.19. 30%
/// sits in that gap. The old 0.50 floor excluded correct answers that landed
/// just under it (e.g. 0.499 for "which programming language is taught in the
/// first semester") and put "japan" → "McGraw Hill, Tokyo" at 0.35 out of
/// reach entirely.
pub const DEFAULT_THRESHOLD: f64 = 0.3;
/// Default / max hits per search.
pub const DEFAULT_LIMIT: i64 = 10;
pub const MAX_LIMIT: i64 = 50;

/// `POST /api/search` body.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SearchBody {
  /// 1–500 chars (trimmed).
  pub query: String,
  /// Max hits (default 10, max 50).
  pub limit: Option<i64>,
  /// Hits to skip for pagination (default 0).
  pub offset: Option<i64>,
  /// Search mode: `hybrid` (default, keyword + AI), `fts` (keyword only),
  /// `vector` (AI similarity only). Aliases: `keyword` → `fts`, `ai` /
  /// `semantic` / `embedding` → `vector`.
  pub mode: Option<String>,
  /// Minimum vector similarity (0..1) for AI matches. Default
  /// [`DEFAULT_THRESHOLD`].
  /// Applies when vectors participate (hybrid + vector modes).
  pub threshold: Option<f64>,
  /// Limit hits to this folder and its subfolders. Omitted → whole library.
  pub folder_id: Option<String>,
  /// Limit hits to these file ids (max 20). Empty or omitted → no file-id limit.
  pub file_ids: Option<Vec<String>>,
}

/// One ranked chunk hit (cites file + page range for PDF/DOCX).
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SearchHit {
  pub chunk_id: i32,
  pub file_id: String,
  pub file_name: String,
  pub mime_type: String,
  pub chunk_index: i32,
  pub content: String,
  pub page_start: Option<i32>,
  pub page_end: Option<i32>,
  pub fts_rank: f32,
  pub vec_score: Option<f32>,
  pub score: f32,
  /// Related-search hits only: the expanded term this chunk matched
  /// (e.g. `Tokyo` for the query `japan`). `null` on main search hits.
  #[serde(default)]
  pub matched_term: Option<String>,
}

/// `POST /api/search` response.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SearchResponse {
  pub query: String,
  /// Effective mode: `"hybrid"`, `"fts"` (keyword only), or `"vector"` (AI only).
  pub mode: String,
  /// Embedding model used, when vectors participated.
  pub embedding_model: Option<String>,
  pub results: Vec<SearchHit>,
}

#[derive(Debug, FromQueryResult)]
struct SearchRow {
  chunk_id: i32,
  file_id: String,
  chunk_index: i32,
  content: String,
  page_start: Option<i32>,
  page_end: Option<i32>,
  file_name: String,
  mime_type: String,
  fts_rank: f64,
  vec_score: Option<f64>,
  score: f64,
}

/// `POST /api/search/related` body.
#[derive(Debug, Deserialize, ToSchema)]
pub struct RelatedSearchBody {
  /// The user's query, 1–500 chars (trimmed). Only short queries (see
  /// `query_expansion::should_expand`) are expanded; others get no hits.
  pub query: String,
  /// Max hits (default 5, max 20).
  pub limit: Option<i64>,
  /// Same scope as the main search.
  pub folder_id: Option<String>,
  pub file_ids: Option<Vec<String>>,
}

/// `POST /api/search/related` response.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct RelatedSearchResponse {
  pub query: String,
  /// Whether the query was expanded at all (short query, key configured,
  /// model answered).
  pub expanded: bool,
  /// Related terms the model suggested (empty when not expanded).
  pub terms: Vec<String>,
  /// Keyword hits for those terms, excluding chunks that already contain
  /// the query's own words (the main search shows those). Each hit's
  /// `matched_term` says which term found it.
  pub results: Vec<SearchHit>,
}

#[derive(Debug, FromQueryResult)]
struct RelatedRow {
  chunk_id: i32,
  file_id: String,
  chunk_index: i32,
  content: String,
  page_start: Option<i32>,
  page_end: Option<i32>,
  file_name: String,
  mime_type: String,
  fts_rank: f64,
  matched_term: String,
}

/// Default / max hits for the related (expanded) search.
pub const RELATED_DEFAULT_LIMIT: i64 = 5;
pub const RELATED_MAX_LIMIT: i64 = 20;

/// Search routes with OpenAPI path registration.
pub fn openapi_router() -> OpenApiRouter<AppState> {
  OpenApiRouter::new()
    .routes(routes!(search))
    .routes(routes!(related))
}

/// Validate a request's folder / file-id limits into a [`DocScope`]
/// (folder must be the caller's; at most 20 file ids).
async fn parse_scope(
  state: &AppState,
  user_id: &str,
  folder_id: Option<String>,
  file_ids: Option<Vec<String>>,
) -> Result<crate::utils::scope::DocScope, Response> {
  let mut seen = std::collections::HashSet::new();
  let file_ids: Vec<String> = file_ids
    .unwrap_or_default()
    .into_iter()
    .map(|id| id.trim().to_string())
    .filter(|id| !id.is_empty() && seen.insert(id.clone()))
    .collect();
  if file_ids.len() > 20 {
    return Err(error_response(
      StatusCode::BAD_REQUEST,
      "select at most 20 files",
    ));
  }
  let folder_id = folder_id
    .map(|id| id.trim().to_string())
    .filter(|id| !id.is_empty());
  if let Some(ref fid) = folder_id {
    let stmt = Statement::from_sql_and_values(
      DbBackend::Postgres,
      r#"SELECT 1 AS "ok" FROM "folders" WHERE "id" = $1 AND "userId" = $2"#,
      vec![fid.clone().into(), user_id.to_string().into()],
    );
    #[derive(Debug, FromQueryResult)]
    struct OkRow {
      #[allow(dead_code)]
      ok: i32,
    }
    match OkRow::find_by_statement(stmt).one(&state.db).await {
      Ok(Some(_)) => {}
      Ok(None) => return Err(error_response(StatusCode::NOT_FOUND, "folder not found")),
      Err(_) => {
        return Err(error_response(
          StatusCode::INTERNAL_SERVER_ERROR,
          "database error",
        ));
      }
    }
  }
  Ok(crate::utils::scope::DocScope {
    file_ids: if file_ids.is_empty() {
      None
    } else {
      Some(file_ids)
    },
    folder_id,
  })
}

/// `POST /api/search` — hybrid search over the caller's indexed chunks.
///
/// Modes: `hybrid` (default, keyword + AI), `fts` (keyword only),
/// `vector` (AI similarity only). `threshold` (0..1, default
/// [`DEFAULT_THRESHOLD`]) is the
/// minimum vector cosine similarity for AI matches.
#[utoipa::path(
    post,
    path = "/api/search",
    operation_id = "search.query",
    tag = "search",
    security(("session" = [])),
    request_body = SearchBody,
    responses(
        (status = 200, description = "Ranked chunk hits", body = SearchResponse),
        (status = 400, description = "Invalid query", body = ErrorBody),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 429, description = "Daily AI search limit reached (`vector` mode only)", body = ErrorBody),
    )
)]
pub async fn search(
  State(state): State<AppState>,
  auth: AuthUser,
  Json(body): Json<SearchBody>,
) -> Response {
  let query = body.query.trim().to_string();
  if query.is_empty() || query.chars().count() > 500 {
    return error_response(StatusCode::BAD_REQUEST, "query must be 1-500 characters");
  }
  let limit = body.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
  let offset = body.offset.unwrap_or(0).max(0);

  // Normalize mode with friendly aliases for the UI selector.
  let requested = body
    .mode
    .as_deref()
    .unwrap_or("hybrid")
    .trim()
    .to_lowercase();
  let normalized = match requested.as_str() {
    "hybrid" | "combined" | "" => "hybrid",
    "fts" | "keyword" | "fulltext" | "full-text" => "fts",
    "vector" | "ai" | "semantic" | "embedding" | "embeddings" => "vector",
    other => {
      return error_response(
        StatusCode::BAD_REQUEST,
        format!("mode must be hybrid, fts, or vector (got {other})"),
      );
    }
  };
  let threshold: f64 = match body.threshold {
    Some(t) if t.is_finite() => t.clamp(0.0, 1.0),
    Some(_) => {
      return error_response(StatusCode::BAD_REQUEST, "threshold must be 0..1");
    }
    None => DEFAULT_THRESHOLD,
  };
  let doc_scope = match parse_scope(&state, auth.user_id(), body.folder_id, body.file_ids).await {
    Ok(scope) => scope,
    Err(resp) => return resp,
  };
  let want_fts = normalized != "vector";
  let want_vec = normalized != "fts";

  // Embed the query when vectors participate; otherwise FTS-only.
  // Hybrid degrades to FTS when embedding is unavailable; pure AI search
  // errors instead of silently returning keyword results.
  let mut mode = if want_vec {
    normalized.to_string()
  } else {
    "fts".to_string()
  };
  let mut embedding_model: Option<String> = None;
  let mut vec_literal: Option<String> = None;
  // Out of AI searches: hybrid falls back to keywords (which cost nothing and
  // are never limited), pure AI search says why it can't run.
  let mut embed_allowed = want_vec;
  if want_vec && state.config.openai_api_key.is_some() {
    let allowed = match usage::require_ai_budget(&state).await {
      Ok(()) => {
        let limits = &state.config.limits;
        usage::try_consume(&state.db, limits, auth.user_id(), Metric::Searches, 1)
          .await
          .map(|_| ())
      }
      Err(e) => Err(e),
    };
    if let Err(e) = allowed {
      if normalized == "vector" {
        return e.into_response();
      }
      embed_allowed = false;
      mode = "fts".to_string();
    }
  }
  if embed_allowed && let Some(api_key) = state.config.openai_api_key.clone() {
    let model = state.config.embedding_model.clone();
    match crate::utils::embeddings::embed_query(&api_key, &model, &query).await {
      Ok(vector) => {
        vec_literal = Some(format!(
          "[{}]",
          vector
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",")
        ));
        embedding_model = Some(model);
        mode = normalized.to_string();
      }
      Err(e) => {
        if normalized == "vector" {
          return error_response(
            StatusCode::BAD_GATEWAY,
            format!("AI search is unavailable right now: {e}"),
          );
        }
        eprintln!("query embedding failed, falling back to FTS: {e}");
        mode = "fts".to_string();
      }
    }
  } else if embed_allowed {
    if normalized == "vector" {
      return error_response(
        StatusCode::BAD_GATEWAY,
        "AI search is not configured on this server",
      );
    }
    mode = "fts".to_string();
  }
  let has_vec = vec_literal.is_some();

  // Threshold applies to the vector cosine similarity (vec_score).
  // - fts: keyword matches only, ordered by ts_rank.
  // - vector: AI matches only, vec_score >= threshold, ordered by vec_score.
  // - hybrid: keyword matches plus AI matches above threshold, blended score.
  let (sql, use_vec_filter) = if mode == "vector" {
    (
      r#"
SELECT
  c."id" AS "chunk_id",
  c."fileId" AS "file_id",
  c."chunkIndex" AS "chunk_index",
  c."content" AS "content",
  c."pageStart" AS "page_start",
  c."pageEnd" AS "page_end",
  f."name" AS "file_name",
  f."mimeType" AS "mime_type",
  ts_rank(c."tsv", plainto_tsquery('english', $1))::double precision AS "fts_rank",
  (1 - (c."embedding" <=> $3::vector))::double precision AS "vec_score",
  (1 - (c."embedding" <=> $3::vector))::double precision AS "score"
FROM "file_chunks" c
JOIN "files" f ON f."id" = c."fileId"
WHERE f."userId" = $4
  AND c."embedding" IS NOT NULL
  AND (1 - (c."embedding" <=> $3::vector))::double precision >= $7
ORDER BY "score" DESC
LIMIT $5
OFFSET $6
"#,
      true,
    )
  } else if mode == "hybrid" && has_vec {
    (
      r#"
SELECT
  c."id" AS "chunk_id",
  c."fileId" AS "file_id",
  c."chunkIndex" AS "chunk_index",
  c."content" AS "content",
  c."pageStart" AS "page_start",
  c."pageEnd" AS "page_end",
  f."name" AS "file_name",
  f."mimeType" AS "mime_type",
  ts_rank(c."tsv", plainto_tsquery('english', $1))::double precision AS "fts_rank",
  -- Reported only when the row actually cleared the vector threshold, so
  -- `vec_score IS NULL` means "this came in on keywords alone" and the UI can
  -- tell the two retrieval paths apart. Ranking below is unchanged.
  CASE WHEN c."embedding" IS NOT NULL
        AND (1 - (c."embedding" <=> $3::vector))::double precision >= $7
       THEN (1 - (c."embedding" <=> $3::vector))::double precision
       ELSE NULL END AS "vec_score",
  (
    COALESCE(ts_rank(c."tsv", plainto_tsquery('english', $1)), 0) * 0.5
    + COALESCE(
        CASE WHEN c."embedding" IS NOT NULL
              AND (1 - (c."embedding" <=> $3::vector))::double precision >= $7
             THEN (1 - (c."embedding" <=> $3::vector))::double precision
             ELSE NULL END,
        0
      ) * 0.5
  ) AS "score"
FROM "file_chunks" c
JOIN "files" f ON f."id" = c."fileId"
WHERE f."userId" = $4
  AND (
    c."tsv" @@ plainto_tsquery('english', $1)
    OR ($2 AND c."embedding" IS NOT NULL
      AND (1 - (c."embedding" <=> $3::vector))::double precision >= $7)
  )
ORDER BY "score" DESC
LIMIT $5
OFFSET $6
"#,
      true,
    )
  } else {
    (
      r#"
SELECT
  c."id" AS "chunk_id",
  c."fileId" AS "file_id",
  c."chunkIndex" AS "chunk_index",
  c."content" AS "content",
  c."pageStart" AS "page_start",
  c."pageEnd" AS "page_end",
  f."name" AS "file_name",
  f."mimeType" AS "mime_type",
  ts_rank(c."tsv", plainto_tsquery('english', $1))::double precision AS "fts_rank",
  NULL::double precision AS "vec_score",
  ts_rank(c."tsv", plainto_tsquery('english', $1))::double precision AS "score"
FROM "file_chunks" c
JOIN "files" f ON f."id" = c."fileId"
WHERE f."userId" = $4
  AND c."tsv" @@ plainto_tsquery('english', $1)
ORDER BY "score" DESC
LIMIT $5
OFFSET $6
"#,
      false,
    )
  };
  let _ = (want_fts, use_vec_filter);

  let stmt = Statement::from_sql_and_values(
    DbBackend::Postgres,
    &sql.replacen(
      "ORDER BY",
      &format!(
        "{}ORDER BY",
        crate::utils::scope::and_scope("$8", "$9", "$4")
      ),
      1,
    ),
    vec![
      query.clone().into(),
      has_vec.into(),
      vec_literal.into(),
      auth.user_id().to_string().into(),
      limit.into(),
      offset.into(),
      threshold.into(),
      doc_scope.file_ids_value(),
      doc_scope.folder_value(),
    ],
  );
  let rows: Vec<SearchRow> = match SearchRow::find_by_statement(stmt).all(&state.db).await {
    Ok(rows) => rows,
    Err(e) => {
      return error_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        format!("search failed: {e}"),
      );
    }
  };
  Json(SearchResponse {
    query,
    mode,
    embedding_model,
    results: rows
      .into_iter()
      .map(|r| SearchHit {
        chunk_id: r.chunk_id,
        file_id: r.file_id,
        file_name: r.file_name,
        mime_type: r.mime_type,
        chunk_index: r.chunk_index,
        content: r.content,
        page_start: r.page_start,
        page_end: r.page_end,
        fts_rank: r.fts_rank as f32,
        vec_score: r.vec_score.map(|v| v as f32),
        score: r.score as f32,
        matched_term: None,
      })
      .collect(),
  })
  .into_response()
}

/// `POST /api/search/related` — keyword hits for LLM-expanded related terms.
///
/// For short queries (1–3 words) the query is expanded into related
/// keywords (synonyms, places, people, abbreviations) and each term runs as
/// a phrase FTS match. Chunks that already contain the query's own words are
/// left out — the main `POST /api/search` shows those. A hit's
/// `matched_term` is the first suggested term it contains; hits rank by that
/// term's `ts_rank`. Not expanded (long query, no `OPENROUTER_API_KEY`,
/// provider error) → `expanded: false` and no hits, never an error.
#[utoipa::path(
    post,
    path = "/api/search/related",
    operation_id = "search.related",
    tag = "search",
    security(("session" = [])),
    request_body = RelatedSearchBody,
    responses(
        (status = 200, description = "Related-term keyword hits", body = RelatedSearchResponse),
        (status = 400, description = "Invalid query", body = ErrorBody),
        (status = 401, description = "Not authenticated", body = ErrorBody),
    )
)]
pub async fn related(
  State(state): State<AppState>,
  auth: AuthUser,
  Json(body): Json<RelatedSearchBody>,
) -> Response {
  let query = body.query.trim().to_string();
  if query.is_empty() || query.chars().count() > 500 {
    return error_response(StatusCode::BAD_REQUEST, "query must be 1-500 characters");
  }
  let limit = body
    .limit
    .unwrap_or(RELATED_DEFAULT_LIMIT)
    .clamp(1, RELATED_MAX_LIMIT);
  let doc_scope = match parse_scope(&state, auth.user_id(), body.folder_id, body.file_ids).await {
    Ok(scope) => scope,
    Err(resp) => return resp,
  };
  let not_expanded = |query: String| {
    Json(RelatedSearchResponse {
      query,
      expanded: false,
      terms: Vec::new(),
      results: Vec::new(),
    })
    .into_response()
  };
  if !crate::utils::query_expansion::should_expand(&query) {
    return not_expanded(query);
  }
  let Some(settings) = state.config.query_expansion_settings() else {
    return not_expanded(query);
  };
  // Related matches are a bonus: over the limit they are simply left out.
  if usage::require_ai_budget(&state).await.is_err()
    || usage::try_consume(
      &state.db,
      &state.config.limits,
      auth.user_id(),
      Metric::RelatedSearches,
      1,
    )
    .await
    .is_err()
  {
    return not_expanded(query);
  }
  let terms = match crate::utils::query_expansion::expand(&settings, &query).await {
    Ok(terms) => terms,
    Err(e) => {
      eprintln!("query expansion failed for a search, skipping related hits: {e}");
      return not_expanded(query);
    }
  };
  if terms.is_empty() {
    return not_expanded(query);
  }

  // Terms arrive as a JSON array (most useful first). `phraseto_tsquery`
  // keeps multi-word terms as phrases ("Land of the Rising Sun"); terms that
  // are only stop words produce an empty tsquery and are skipped.
  // `MATERIALIZED` builds the term queries once instead of once per chunk.
  let sql = format!(
    r#"
WITH "terms" AS MATERIALIZED (
  SELECT u."t" AS "term", phraseto_tsquery('english', u."t") AS "q", u."ord"
  FROM jsonb_array_elements_text($1::jsonb) WITH ORDINALITY AS u("t", "ord")
  WHERE numnode(phraseto_tsquery('english', u."t")) > 0
)
SELECT
  c."id" AS "chunk_id",
  c."fileId" AS "file_id",
  c."chunkIndex" AS "chunk_index",
  c."content" AS "content",
  c."pageStart" AS "page_start",
  c."pageEnd" AS "page_end",
  f."name" AS "file_name",
  f."mimeType" AS "mime_type",
  m."rank" AS "fts_rank",
  m."term" AS "matched_term"
FROM "file_chunks" c
JOIN "files" f ON f."id" = c."fileId"
CROSS JOIN LATERAL (
  SELECT t."term", ts_rank(c."tsv", t."q")::double precision AS "rank"
  FROM "terms" t
  WHERE c."tsv" @@ t."q"
  ORDER BY t."ord"
  LIMIT 1
) m
WHERE f."userId" = $2
  AND NOT (c."tsv" @@ plainto_tsquery('english', $3))
  {scope}
ORDER BY m."rank" DESC, c."id"
LIMIT $4
"#,
    scope = crate::utils::scope::and_scope("$5", "$6", "$2"),
  );
  let stmt = Statement::from_sql_and_values(
    DbBackend::Postgres,
    &sql,
    vec![
      sea_orm::Value::Json(Some(Box::new(serde_json::json!(terms)))),
      auth.user_id().to_string().into(),
      query.clone().into(),
      limit.into(),
      doc_scope.file_ids_value(),
      doc_scope.folder_value(),
    ],
  );
  let rows = match RelatedRow::find_by_statement(stmt).all(&state.db).await {
    Ok(rows) => rows,
    Err(e) => {
      return error_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        format!("related search failed: {e}"),
      );
    }
  };
  Json(RelatedSearchResponse {
    query,
    expanded: true,
    terms,
    results: rows
      .into_iter()
      .map(|r| SearchHit {
        chunk_id: r.chunk_id,
        file_id: r.file_id,
        file_name: r.file_name,
        mime_type: r.mime_type,
        chunk_index: r.chunk_index,
        content: r.content,
        page_start: r.page_start,
        page_end: r.page_end,
        fts_rank: r.fts_rank as f32,
        vec_score: None,
        score: r.fts_rank as f32,
        matched_term: Some(r.matched_term),
      })
      .collect(),
  })
  .into_response()
}
