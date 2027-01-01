//! Limits against a real Postgres (counters, storage quota, upload checks).
//!
//! Needs an **empty, throwaway** database with pgvector. Skipped when
//! `TEST_DATABASE_URL` is unset:
//!
//! ```bash
//! TEST_DATABASE_URL=postgres://localhost/koshadrive_test cargo test --test limits_db
//! ```
//!
//! The upload tests also need a throwaway S3 server with a bucket `test`:
//! `TEST_S3_ENDPOINT`, `TEST_S3_KEY`, `TEST_S3_SECRET`.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use koshadrive::auth::{AuthUser, Sessions};
use koshadrive::entities::files;
use koshadrive::routes::files::{
  PresignUploadBody, complete_upload, presign_upload, remove_abandoned_uploads,
};
use koshadrive::routes::usage::{UsageDto, get_usage};
use koshadrive::state::AppState;
use koshadrive::utils::config::EnvConfig;
use koshadrive::utils::limits::{Limits, Metric};
use koshadrive::utils::usage::{self, UsageError};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ActiveModelTrait, EntityTrait, Set};

/// State over the test database; storage points at a closed port, so nothing
/// here can reach a real bucket.
async fn state(limits: Limits) -> Option<AppState> {
  state_with(limits, "http://127.0.0.1:9", "k", "s", true).await
}

/// Same, with the throwaway S3 server. An API key is set but must never be
/// used: these tests stop before any paid call.
async fn state_s3(limits: Limits, sign_size: bool) -> Option<AppState> {
  let var = |n: &str| std::env::var(n).ok();
  let (endpoint, key, secret) = (
    var("TEST_S3_ENDPOINT")?,
    var("TEST_S3_KEY")?,
    var("TEST_S3_SECRET")?,
  );
  state_with(limits, &endpoint, &key, &secret, sign_size).await
}

async fn state_with(
  limits: Limits,
  endpoint: &str,
  key: &str,
  secret: &str,
  sign_size: bool,
) -> Option<AppState> {
  let url = std::env::var("TEST_DATABASE_URL").ok()?;
  let db = koshadrive::utils::db::connect(&url).await.expect("connect");
  static MIGRATED: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();
  MIGRATED
    .get_or_init(|| async { Migrator::up(&db, None).await.expect("migrate") })
    .await;
  let s3 = koshadrive::utils::s3::create_client(endpoint, "us-east-1", key, secret).await;
  let config = EnvConfig {
    better_auth_url: auth_server().await,
    s3_bucket: "test".into(),
    s3_endpoint: endpoint.into(),
    aws_region: "auto".into(),
    max_upload_bytes: 1_000,
    sign_upload_size: sign_size,
    embedding_model: String::new(),
    chat_model: String::new(),
    web_search_model: String::new(),
    openrouter_api_key: Some("unused".into()),
    query_expansion_model: String::new(),
    ocr_enabled: false,
    ocr_model: String::new(),
    ocr_concurrency: 1,
    stt_model: String::new(),
    limits,
  };
  let (file_events, _) = tokio::sync::broadcast::channel(8);
  Some(AppState {
    db,
    sessions: Sessions::new(&config.better_auth_url).expect("sessions"),
    s3,
    config: Arc::new(config),
    file_events,
  })
}

/// A stand-in Better Auth server: the session token is the user id.
async fn auth_server() -> String {
  use axum::http::{HeaderMap, header::COOKIE};
  let get_session = |headers: HeaderMap| async move {
    let cookie = headers[COOKIE].to_str().unwrap_or_default();
    let id = cookie.rsplit('=').next().unwrap_or_default();
    Json(serde_json::json!({ "session": {}, "user": { "id": id } }))
  };
  let app = axum::Router::new().route("/api/auth/get-session", axum::routing::get(get_session));
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let url = format!("http://{}", listener.local_addr().unwrap());
  tokio::spawn(async move { axum::serve(listener, app).await });
  url
}

fn new_user() -> String {
  format!("test_{}", koshadrive::utils::id::new_id())
}

fn auth(id: &str) -> AuthUser {
  AuthUser::new(id)
}

async fn presign(state: &AppState, user: &str, size: i64) -> Response {
  let body = PresignUploadBody {
    name: "a.pdf".into(),
    mime_type: "application/pdf".into(),
    size,
    folder_id: None,
  };
  presign_upload(State(state.clone()), auth(user), Json(body)).await
}

async fn json(res: Response) -> serde_json::Value {
  let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
    .await
    .unwrap();
  serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn parallel_requests_cannot_pass_the_limit() {
  let limits = Limits {
    chat_messages: Some(5),
    ..Limits::default()
  };
  let Some(state) = state(limits).await else {
    return;
  };
  let user = new_user();
  let tries = (0..40).map(|_| {
    usage::try_consume(
      &state.db,
      &state.config.limits,
      &user,
      Metric::ChatMessages,
      1,
    )
  });
  let results = futures::future::join_all(tries).await;
  assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 5);
  assert!(
    results
      .iter()
      .filter_map(|r| r.as_ref().err())
      .all(|e| matches!(e, UsageError::Exceeded { limit: 5, .. }))
  );

  // A refund frees exactly what it gives back.
  let charge = results.into_iter().find_map(Result::ok).unwrap();
  usage::refund(&state.db, &charge, 1).await;
  let limits = &state.config.limits;
  let again = || usage::try_consume(&state.db, limits, &user, Metric::ChatMessages, 1);
  assert!(again().await.is_ok());
  assert!(again().await.is_err());
  // Other users are unaffected.
  let other = new_user();
  assert!(
    usage::try_consume(&state.db, limits, &other, Metric::ChatMessages, 1)
      .await
      .is_ok()
  );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_charge_larger_than_the_rest_is_refused_whole() {
  let limits = Limits {
    index_pages: Some(300),
    ..Limits::default()
  };
  let Some(state) = state(limits).await else {
    return;
  };
  let user = new_user();
  let take = |n| {
    usage::try_consume(
      &state.db,
      &state.config.limits,
      &user,
      Metric::IndexPages,
      n,
    )
  };
  assert!(take(301).await.is_err()); // first row of the month
  assert!(take(290).await.is_ok());
  assert!(take(11).await.is_err());
  assert!(take(10).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn storage_quota_holds_under_parallel_uploads() {
  let limits = Limits {
    storage_bytes: Some(1_000),
    ..Limits::default()
  };
  let Some(state) = state(limits).await else {
    return;
  };
  let user = new_user();
  let all = futures::future::join_all((0..10).map(|_| presign(&state, &user, 300))).await;
  let ok = all
    .iter()
    .filter(|r| r.status() == StatusCode::CREATED)
    .count();
  assert_eq!(ok, 3);
  assert_eq!(usage::storage_used(&state.db, &user).await.unwrap(), 900);

  let refused = presign(&state, &user, 101).await;
  assert_eq!(refused.status(), StatusCode::PAYLOAD_TOO_LARGE);
  let message = json(refused).await["error"].as_str().unwrap().to_string();
  assert!(message.contains("you have 100 B left"), "{message}");
  let fits = json(presign(&state, &user, 100).await).await;
  // With SIGN_UPLOAD_SIZE the byte count is part of the signature.
  let url = fits["upload_url"].as_str().unwrap();
  assert!(url.contains("content-length"), "{url}");

  // Over the single-file limit: refused before the quota is looked at.
  let big = presign(&state, &new_user(), 1_001).await;
  assert_eq!(big.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test(flavor = "multi_thread")]
async fn usage_endpoint_reports_what_was_used() {
  let limits = Limits {
    chat_tokens: None,
    global_ai_tokens: Some(i64::MAX),
    ..Limits::default()
  };
  let Some(state) = state(limits).await else {
    return;
  };
  let user = new_user();
  assert_eq!(
    presign(&state, &user, 700).await.status(),
    StatusCode::CREATED
  );
  let limits = &state.config.limits;
  usage::try_consume(&state.db, limits, &user, Metric::Searches, 3)
    .await
    .unwrap();
  usage::add_chat_tokens(&state.db, &user, 1_234).await;
  let res = get_usage(State(state.clone()), auth(&user)).await;
  let dto: UsageDto = serde_json::from_value(json(res).await).unwrap();
  let meter = |key: &str| dto.meters.iter().find(|m| m.metric == key).unwrap();
  assert_eq!(dto.storage_used, 700);
  assert_eq!(dto.storage_limit, Some(500 << 20));
  assert_eq!(
    (meter("searches").used, meter("searches").limit),
    (3, Some(50))
  );
  assert_eq!(
    (meter("chat_tokens").used, meter("chat_tokens").limit),
    (1_234, None)
  );
  assert_eq!(meter("index_pages").window, "month");
  assert!(!dto.ai_paused);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_spent_server_budget_pauses_ai() {
  let limits = Limits {
    global_ai_tokens: Some(1),
    ..Limits::default()
  };
  let Some(state) = state(limits).await else {
    return;
  };
  usage::add_global_tokens(&state.db, 5).await;
  assert!(matches!(
    usage::require_ai_budget(&state).await,
    Err(UsageError::AiPaused)
  ));
}

/// Storage is unreachable here, so the sweep must keep the row: dropping it
/// would leave bytes in the bucket that nobody can see.
#[tokio::test(flavor = "multi_thread")]
async fn sweep_keeps_rows_whose_bytes_it_could_not_delete() {
  let Some(state) = state(Limits::default()).await else {
    return;
  };
  let user = new_user();
  let res = json(presign(&state, &user, 10).await).await;
  let id = res["file"]["id"].as_str().unwrap().to_string();
  let file = files::Entity::find_by_id(&id)
    .one(&state.db)
    .await
    .unwrap()
    .unwrap();
  let mut old: files::ActiveModel = file.into();
  old.created_at = Set((chrono::Utc::now() - chrono::Duration::hours(3)).into());
  old.update(&state.db).await.unwrap();
  remove_abandoned_uploads(&state, Some(&user)).await;
  assert!(
    files::Entity::find_by_id(&id)
      .one(&state.db)
      .await
      .unwrap()
      .is_some()
  );
}

async fn put(url: &str, len: usize) -> reqwest::StatusCode {
  reqwest::Client::new()
    .put(url)
    .header("content-type", "application/pdf")
    .body(vec![b'x'; len])
    .send()
    .await
    .unwrap()
    .status()
}

/// `(file id, upload url)` of a fresh presigned upload.
async fn start_upload(state: &AppState, user: &str, size: i64) -> (String, String) {
  let v = json(presign(state, user, size).await).await;
  let text = |p: &str| v.pointer(p).unwrap().as_str().unwrap().to_string();
  (text("/file/id"), text("/upload_url"))
}

async fn row(state: &AppState, id: &str) -> Option<files::Model> {
  files::Entity::find_by_id(id).one(&state.db).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signed_size_is_enforced_by_storage() {
  let Some(state) = state_s3(Limits::default(), true).await else {
    return;
  };
  let (_, url) = start_upload(&state, &new_user(), 64).await;
  assert!(!put(&url, 640).await.is_success());
  assert!(put(&url, 64).await.is_success());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_larger_body_than_declared_is_thrown_away() {
  let Some(state) = state_s3(Limits::default(), false).await else {
    return;
  };
  let user = new_user();
  let (id, url) = start_upload(&state, &user, 64).await;
  assert!(put(&url, 640).await.is_success()); // not signed: storage takes it
  let key = row(&state, &id).await.unwrap().s3_key;
  let res = complete_upload(State(state.clone()), auth(&user), Path(id.clone())).await;
  assert_eq!(res.status(), StatusCode::BAD_REQUEST);
  assert!(row(&state, &id).await.is_none());
  assert_eq!(usage::storage_used(&state.db, &user).await.unwrap(), 0);
  let head = state.s3.head_object().bucket("test").key(key).send().await;
  assert!(head.is_err(), "object should be deleted");
}

#[tokio::test(flavor = "multi_thread")]
async fn abandoned_uploads_are_swept() {
  let Some(state) = state_s3(Limits::default(), false).await else {
    return;
  };
  let user = new_user();
  let (old_id, url) = start_upload(&state, &user, 64).await;
  put(&url, 64).await;
  let (new_id, _) = start_upload(&state, &user, 64).await;
  let mut old: files::ActiveModel = row(&state, &old_id).await.unwrap().into();
  old.created_at = Set((chrono::Utc::now() - chrono::Duration::hours(3)).into());
  old.update(&state.db).await.unwrap();
  remove_abandoned_uploads(&state, Some(&user)).await;
  assert!(row(&state, &old_id).await.is_none());
  assert!(row(&state, &new_id).await.is_some());
}

/// Over the page limit: no AI call, the file stays, and it says why.
#[tokio::test(flavor = "multi_thread")]
async fn files_over_the_page_limit_are_stored_but_not_indexed() {
  let limits = Limits {
    index_pages: Some(1),
    ..Limits::default()
  };
  let Some(state) = state_s3(limits, true).await else {
    return;
  };
  let user = new_user();
  let text = "word ".repeat(1_000); // 5,000 characters: two pages
  let id = koshadrive::utils::id::new_id();
  let key = format!("{user}/{id}/a.txt");
  koshadrive::utils::s3::put_bytes(&state.s3, "test", &key, text.into_bytes(), "text/plain")
    .await
    .unwrap();
  files::ActiveModel {
    id: Set(id.clone()),
    name: Set("a.txt".into()),
    s3_key: Set(key),
    mime_type: Set("text/plain".into()),
    size: Set(5_000),
    user_id: Set(user.clone()),
    indexing_status: Set("pending".into()),
    ..Default::default()
  }
  .insert(&state.db)
  .await
  .unwrap();
  let run = koshadrive::utils::ingest::run_indexing_job(&state, &id, chrono::Utc::now()).await;
  assert!(run.is_err());
  let file = row(&state, &id).await.unwrap();
  assert_eq!(file.indexing_status, "failed");
  let why = file.indexing_error.unwrap();
  assert!(why.contains("needs 2 indexing pages"), "{why}");
  let used = usage::current(&state.db, &user).await.unwrap();
  assert_eq!(used.get("index_pages"), None);
}

/// The whole router: cookie → user → rate limit → handler.
#[tokio::test(flavor = "multi_thread")]
async fn requests_are_identified_then_rate_limited() {
  use axum::body::Body;
  use axum::http::{Request, header};
  use tower::ServiceExt;
  let limits = Limits {
    writes_per_minute: Some(2),
    ..Limits::default()
  };
  let Some(state) = state(limits).await else {
    return;
  };
  let app = koshadrive::app::router(state.clone());
  let call = |method: &str, uri: &str, user: Option<&str>| {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(user) = user {
      req = req.header(header::COOKIE, format!("better-auth.session_token={user}"));
    }
    let req = req
      .header(header::CONTENT_TYPE, "application/json")
      .body(Body::from(r#"{"name":"Notes"}"#))
      .unwrap();
    app.clone().oneshot(req)
  };
  // Every kind of route, event streams included, needs a session.
  for uri in [
    "/api/files",
    "/api/usage",
    "/api/chats",
    "/api/files/events",
  ] {
    let res = call("GET", uri, None).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{uri}");
  }
  let (user, other) = (new_user(), new_user());
  for want in [201, 201, 429] {
    let res = call("POST", "/api/folders", Some(&user)).await.unwrap();
    assert_eq!(res.status().as_u16(), want);
    assert_eq!(res.headers().contains_key(header::RETRY_AFTER), want == 429);
  }
  // Each user only sees their own folders.
  let mine = json(call("GET", "/api/folders", Some(&user)).await.unwrap()).await;
  assert_eq!(mine.as_array().unwrap().len(), 2);
  let theirs = json(call("GET", "/api/folders", Some(&other)).await.unwrap()).await;
  assert!(theirs.as_array().unwrap().is_empty());
}

/// `python` runs in the browser: a result is accepted once, only for a call the
/// running reply waits for, and live saves in between don't lose it.
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_result_reaches_the_waiting_reply_once() {
  use koshadrive::entities::chats;
  use koshadrive::routes::chat::{ToolResultBody, post_tool_result};
  use koshadrive::routes::chat_live as live;
  let Some(state) = state(Limits::default()).await else {
    return;
  };
  let (user, id) = (new_user(), koshadrive::utils::id::new_id());
  chats::ActiveModel {
    id: Set(id.clone()),
    user_id: Set(user.clone()),
    ..Default::default()
  }
  .insert(&state.db)
  .await
  .unwrap();
  let post = async |who: &str, call: &str| {
    let body = ToolResultBody {
      call_id: call.into(),
      ok: true,
      output: "42".into(),
      images: vec!["data:image/png;base64,bm90IGEgcG5n".into()], // not a PNG
    };
    post_tool_result(
      State(state.clone()),
      auth(who),
      Path(id.clone()),
      Json(body),
    )
    .await
    .status()
    .as_u16()
  };
  assert_eq!(post(&user, "call_1").await, 409); // no reply running
  live::start(&state.db, &id).await.unwrap();
  live::expect_tool(&state.db, &id, "call_1").await.unwrap();
  live::expect_tool(&state.db, &id, "call_2").await.unwrap();
  let read = async |call: &str| live::tool_result(&state.db, &id, call).await.unwrap();
  assert_eq!(read("call_1").await, None);
  assert_eq!(post(&user, "call_x").await, 409);
  assert_eq!(post(&new_user(), "call_1").await, 404); // someone else's chat
  assert_eq!(post(&user, "call_1").await, 204);
  assert_eq!(post(&user, "call_1").await, 409); // only once
  // The writer saves the partial reply meanwhile.
  let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
  let writer = live::spawn_writer(state.db.clone(), id.clone(), stop);
  writer
    .send(Some(serde_json::json!({ "role": "assistant" })))
    .unwrap();
  tokio::time::sleep(std::time::Duration::from_millis(400)).await;
  let result = read("call_1").await.unwrap();
  assert_eq!(result["output"], "42");
  assert!(result["images"].as_array().unwrap().is_empty());
  assert_eq!(read("call_2").await, None);
  live::finish(&state.db, &id, None).await.unwrap();
  assert_eq!(post(&user, "call_2").await, 409);
}
