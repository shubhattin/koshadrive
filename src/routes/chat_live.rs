//! A reply in progress, saved to `chats.liveTurn` so it survives a page
//! reload.
//!
//! The agent keeps running after the browser goes away (it lives in
//! `spawn_after_response`). While it runs, a writer task saves the partial
//! assistant message about once a second, plus a heartbeat during long tool
//! calls. A reloaded page reads it from `GET /api/chats/:id` and polls until
//! the final message replaces it. The final save writes the transcript and
//! clears `liveTurn` in one statement, so a reader never sees both.
//!
//! Stop works across instances the same way: `POST /api/chats/:id/stop` sets
//! `stopRequestedAt`; the writer reads it back on every save and flips the
//! turn's stop flag.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sea_orm::{ConnectionTrait, DbBackend, FromQueryResult, Statement};
use tokio::sync::watch;

use super::chat::ChatMessageDto;
use crate::utils::db::DbPool;

/// Most frequent save of the partial reply.
pub const SAVE_EVERY: Duration = Duration::from_millis(1200);
/// Save even when nothing changed (long tool calls). Also how quickly a Stop
/// from another tab or instance is noticed.
const HEARTBEAT: Duration = Duration::from_secs(3);
/// A live turn not saved for this long belongs to a reply that died
/// (function timeout or crash); readers ignore it.
const STALE_AFTER_SECS: i64 = 30;

/// Mark a reply as started: an empty live turn, and no pending Stop.
pub async fn start(db: &DbPool, chat_id: &str) -> Result<(), sea_orm::DbErr> {
  db.execute_raw(Statement::from_sql_and_values(
    DbBackend::Postgres,
    r#"UPDATE "chats"
       SET "liveTurn" = jsonb_build_object('message', NULL, 'updated_at', to_jsonb(now())),
           "stopRequestedAt" = NULL,
           "updatedAt" = now()
       WHERE "id" = $1"#,
    [chat_id.into()],
  ))
  .await?;
  Ok(())
}

/// Background writer for one reply. Send the latest partial message on the
/// returned channel; drop it when the reply ends. Sets `stop` once a Stop is
/// requested.
pub fn spawn_writer(
  db: DbPool,
  chat_id: String,
  stop: Arc<AtomicBool>,
) -> watch::Sender<Option<serde_json::Value>> {
  let (tx, mut rx) = watch::channel::<Option<serde_json::Value>>(None);
  tokio::spawn(async move {
    loop {
      // A new snapshot, or a heartbeat when nothing changed for a while.
      if let Ok(Err(_)) = tokio::time::timeout(HEARTBEAT, rx.changed()).await {
        break; // reply finished
      }
      let message = rx.borrow_and_update().clone();
      match save(&db, &chat_id, message).await {
        Ok(Some(true)) => stop.store(true, Ordering::Relaxed),
        Ok(Some(false)) => {}
        Ok(None) => break, // live turn already cleared: the reply was saved
        Err(e) => eprintln!("chat {chat_id}: saving live reply failed: {e}"),
      }
      tokio::time::sleep(SAVE_EVERY).await;
    }
  });
  tx
}

#[derive(FromQueryResult)]
struct StopRow {
  stop: bool,
}

/// Save the partial reply. `None` when there is no live turn any more.
async fn save(
  db: &DbPool,
  chat_id: &str,
  message: Option<serde_json::Value>,
) -> Result<Option<bool>, sea_orm::DbErr> {
  let message = message.unwrap_or(serde_json::Value::Null);
  // `liveTurn IS NOT NULL` keeps a late save from bringing back a reply that
  // has already been finalized.
  let row = StopRow::find_by_statement(Statement::from_sql_and_values(
    DbBackend::Postgres,
    r#"UPDATE "chats"
       SET "liveTurn" = "liveTurn"
         || jsonb_build_object('message', $2::jsonb, 'updated_at', to_jsonb(now()))
       WHERE "id" = $1 AND "liveTurn" IS NOT NULL
       RETURNING ("stopRequestedAt" IS NOT NULL) AS "stop""#,
    [chat_id.into(), message.into()],
  ))
  .one(db)
  .await?;
  Ok(row.map(|r| r.stop))
}

/// End the reply: save the new transcript (when there is one) and clear the
/// live turn in the same statement.
pub async fn finish(
  db: &DbPool,
  chat_id: &str,
  transcript: Option<serde_json::Value>,
) -> Result<(), sea_orm::DbErr> {
  let transcript: sea_orm::Value = match transcript {
    Some(value) => value.into(),
    None => sea_orm::Value::Json(None),
  };
  db.execute_raw(Statement::from_sql_and_values(
    DbBackend::Postgres,
    r#"UPDATE "chats"
       SET "messages" = COALESCE($2::jsonb, "messages"),
           "liveTurn" = NULL,
           "stopRequestedAt" = NULL,
           "updatedAt" = now()
       WHERE "id" = $1"#,
    [chat_id.into(), transcript],
  ))
  .await?;
  Ok(())
}

/// Note that the reply waits for the browser to run tool call `call_id`.
/// `liveTurn.tools` maps each call to `null` while it runs, then its result.
pub async fn expect_tool(db: &DbPool, chat_id: &str, call_id: &str) -> Result<(), sea_orm::DbErr> {
  db.execute_raw(Statement::from_sql_and_values(
    DbBackend::Postgres,
    r#"UPDATE "chats"
       SET "liveTurn" = jsonb_set("liveTurn", '{tools}',
         COALESCE("liveTurn"->'tools', '{}'::jsonb) || jsonb_build_object($2::text, NULL))
       WHERE "id" = $1 AND "liveTurn" IS NOT NULL"#,
    [chat_id.into(), call_id.into()],
  ))
  .await
  .map(|_| ())
}

/// Whether this live turn is still waiting for `call_id`.
pub fn awaits_tool(live_turn: Option<&serde_json::Value>, call_id: &str) -> bool {
  live_turn
    .and_then(|t| t.get("tools")?.get(call_id))
    .is_some_and(serde_json::Value::is_null)
}

/// Save the browser's result for `call_id`, once. `false` when nothing waits
/// for it (answered already, or the reply ended).
pub async fn deliver_tool(
  db: &DbPool,
  chat_id: &str,
  call_id: &str,
  result: serde_json::Value,
) -> Result<bool, sea_orm::DbErr> {
  let res = db
    .execute_raw(Statement::from_sql_and_values(
      DbBackend::Postgres,
      r#"UPDATE "chats"
         SET "liveTurn" = jsonb_set("liveTurn", ARRAY['tools', $2::text], $3::jsonb)
         WHERE "id" = $1 AND jsonb_typeof("liveTurn"->'tools'->$2::text) = 'null'"#,
      [chat_id.into(), call_id.into(), result.into()],
    ))
    .await?;
  Ok(res.rows_affected() > 0)
}

/// The browser's result for `call_id`, once it has arrived.
pub async fn tool_result(
  db: &DbPool,
  chat_id: &str,
  call_id: &str,
) -> Result<Option<serde_json::Value>, sea_orm::DbErr> {
  let row = db
    .query_one_raw(Statement::from_sql_and_values(
      DbBackend::Postgres,
      r#"SELECT "liveTurn"->'tools'->$2::text AS "result" FROM "chats"
         WHERE "id" = $1 AND jsonb_typeof("liveTurn"->'tools'->$2::text) = 'object'"#,
      [chat_id.into(), call_id.into()],
    ))
    .await?;
  row.map(|r| r.try_get("", "result")).transpose()
}

/// Ask the running reply to stop. `false` when no reply is running.
pub async fn request_stop(db: &DbPool, chat_id: &str) -> Result<bool, sea_orm::DbErr> {
  let res = db
    .execute_raw(Statement::from_sql_and_values(
      DbBackend::Postgres,
      r#"UPDATE "chats" SET "stopRequestedAt" = now()
         WHERE "id" = $1 AND "liveTurn" IS NOT NULL"#,
      [chat_id.into()],
    ))
    .await?;
  Ok(res.rows_affected() > 0)
}

/// The reply in progress, if one is running and still alive. A reply that
/// has started but not written anything yet comes back as an empty
/// assistant message.
pub fn fresh_message(raw: Option<&serde_json::Value>) -> Option<ChatMessageDto> {
  let raw = raw?;
  let updated = raw.get("updated_at")?.as_str()?;
  let updated = chrono::DateTime::parse_from_rfc3339(updated).ok()?;
  let age = chrono::Utc::now().signed_duration_since(updated);
  if age.num_seconds() > STALE_AFTER_SECS {
    return None;
  }
  let message = raw.get("message").filter(|m| !m.is_null());
  Some(
    message
      .and_then(|m| serde_json::from_value(m.clone()).ok())
      .unwrap_or_else(|| ChatMessageDto {
        role: "assistant".to_string(),
        content: String::new(),
        sources: vec![],
        tool_calls: vec![],
        reasoning: String::new(),
        parts: vec![],
        created_at: updated.to_rfc3339(),
      }),
  )
}

#[cfg(test)]
mod tests {
  use super::*;

  fn at(secs_ago: i64) -> String {
    (chrono::Utc::now() - chrono::Duration::seconds(secs_ago)).to_rfc3339()
  }

  #[test]
  fn fresh_live_turn_is_returned() {
    let raw = serde_json::json!({
      "message": {
        "role": "assistant",
        "content": "Half an answ",
        "created_at": at(5),
      },
      "updated_at": at(2),
    });
    let message = fresh_message(Some(&raw)).expect("live");
    assert_eq!(message.content, "Half an answ");
  }

  #[test]
  fn started_reply_without_output_is_empty_message() {
    let raw = serde_json::json!({ "message": null, "updated_at": at(1) });
    let message = fresh_message(Some(&raw)).expect("live");
    assert_eq!(message.role, "assistant");
    assert!(message.content.is_empty());
  }

  #[test]
  fn stale_or_missing_live_turn_is_ignored() {
    let raw = serde_json::json!({ "message": null, "updated_at": at(120) });
    assert!(fresh_message(Some(&raw)).is_none());
    assert!(fresh_message(None).is_none());
    assert!(fresh_message(Some(&serde_json::json!({}))).is_none());
  }

  /// End to end against a real Postgres with the migrations applied:
  /// `LIVE_TEST_DATABASE_URL=postgres://… cargo test live_turn_roundtrip -- --ignored`
  #[tokio::test]
  #[ignore]
  async fn live_turn_roundtrip() {
    use crate::entities::chats;
    use sea_orm::EntityTrait;

    let url = std::env::var("LIVE_TEST_DATABASE_URL").expect("LIVE_TEST_DATABASE_URL");
    let db = crate::utils::db::connect(&url).await.unwrap();
    let id = format!("live-test-{}", crate::utils::id::new_id());
    db.execute_raw(Statement::from_sql_and_values(
      DbBackend::Postgres,
      r#"INSERT INTO "chats" ("id", "userId") VALUES ($1, 'u1')"#,
      [id.clone().into()],
    ))
    .await
    .unwrap();
    let live = |db: DbPool, id: String| async move {
      let row = chats::Entity::find_by_id(id)
        .one(&db)
        .await
        .unwrap()
        .unwrap();
      (fresh_message(row.live_turn.as_ref()), row)
    };

    // Nothing running yet: Stop is a no-op.
    assert!(!request_stop(&db, &id).await.unwrap());

    start(&db, &id).await.unwrap();
    let (message, _) = live(db.clone(), id.clone()).await;
    assert!(message.expect("started").content.is_empty());

    let stop = Arc::new(AtomicBool::new(false));
    let tx = spawn_writer(db.clone(), id.clone(), stop.clone());
    let partial = serde_json::json!({
      "role": "assistant", "content": "Half", "created_at": chrono::Utc::now().to_rfc3339(),
    });
    tx.send(Some(partial)).unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    let (message, _) = live(db.clone(), id.clone()).await;
    assert_eq!(message.expect("live").content, "Half");

    // Stop reaches the writer on its next save (heartbeat).
    assert!(request_stop(&db, &id).await.unwrap());
    tokio::time::sleep(HEARTBEAT + SAVE_EVERY + Duration::from_millis(500)).await;
    assert!(stop.load(Ordering::Relaxed), "writer saw the stop");

    // Final save: transcript in, live turn and stop flag out, in one write.
    drop(tx);
    let transcript =
      serde_json::json!([{ "role": "assistant", "content": "Done", "created_at": "x" }]);
    finish(&db, &id, Some(transcript)).await.unwrap();
    let (message, row) = live(db.clone(), id.clone()).await;
    assert!(message.is_none());
    assert!(row.live_turn.is_none() && row.stop_requested_at.is_none());
    assert_eq!(row.messages[0]["content"], "Done");

    // A late save after finishing must not bring the live turn back.
    assert_eq!(save(&db, &id, None).await.unwrap(), None);
    // finish without a transcript keeps the messages.
    finish(&db, &id, None).await.unwrap();
    let (_, row) = live(db.clone(), id.clone()).await;
    assert_eq!(row.messages[0]["content"], "Done");
  }
}
