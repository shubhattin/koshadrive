//! Shared application state (extractable via `State<AppState>`).
//!
//! - `db`: SeaORM Postgres pool.
//! - `sessions`: looks callers up on the Better Auth server ([`crate::auth`]).
//! - `s3`: configured R2 (S3-compatible) client.
//! - `config`: validated env config ([`crate::utils::config::EnvConfig`]).
//! - `file_events`: in-process broadcast channel for live indexing & cross-device
//!   SSE sync on single-instance hosts (VPS / Docker / local).

use crate::auth::Sessions;
use crate::utils::config::EnvConfig;
use crate::utils::db::DbPool;
use crate::utils::s3::S3Client;
use serde::Serialize;
use std::sync::Arc;
use tokio::sync::broadcast;

/// Live file-indexing status payload sent on `event: file-status`.
#[derive(Clone, Debug, Serialize)]
pub struct FileStatusPayload {
  pub file_id: String,
  pub indexing_status: String,
  pub stage: Option<String>,
  pub indexing_error: Option<String>,
}

/// Cross-device mutation notice sent on `event: drive-changed`.
#[derive(Clone, Debug, Serialize)]
pub struct DriveChangedPayload {
  /// `"files"`, `"folders"`, or `"both"`.
  pub scope: &'static str,
}

/// Per-user SSE event broadcast across open clients on a single VPS instance.
#[derive(Clone, Debug)]
pub enum DriveEvent {
  FileStatus {
    user_id: String,
    payload: FileStatusPayload,
  },
  DriveChanged {
    user_id: String,
    payload: DriveChangedPayload,
  },
}

impl DriveEvent {
  pub fn user_id(&self) -> &str {
    match self {
      DriveEvent::FileStatus { user_id, .. } | DriveEvent::DriveChanged { user_id, .. } => user_id,
    }
  }
}

#[derive(Clone)]
pub struct AppState {
  pub db: DbPool,
  pub sessions: Sessions,
  pub s3: S3Client,
  pub config: Arc<EnvConfig>,
  pub file_events: broadcast::Sender<DriveEvent>,
}

impl AppState {
  /// Broadcast a live file status / stage update to any listening SSE clients.
  /// Non-blocking and a no-op when nobody is subscribed.
  pub fn emit_file_event(
    &self,
    user_id: impl Into<String>,
    file_id: impl Into<String>,
    indexing_status: impl Into<String>,
    stage: Option<&str>,
    indexing_error: Option<String>,
  ) {
    let _ = self.file_events.send(DriveEvent::FileStatus {
      user_id: user_id.into(),
      payload: FileStatusPayload {
        file_id: file_id.into(),
        indexing_status: indexing_status.into(),
        stage: stage.map(str::to_string),
        indexing_error,
      },
    });
  }

  /// Broadcast a cross-device drive mutation (`"files"`, `"folders"`, `"both"`)
  /// so other tabs/devices logged into the same account refresh live.
  pub fn emit_drive_changed(&self, user_id: impl Into<String>, scope: &'static str) {
    let _ = self.file_events.send(DriveEvent::DriveChanged {
      user_id: user_id.into(),
      payload: DriveChangedPayload { scope },
    });
  }
}
