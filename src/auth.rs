//! Clerk-backed caller identity.
//!
//! `ClerkLayer` validates the Bearer JWT and inserts [`ClerkJwt`] into request
//! extensions. This module reads that value in [`FromRequestParts`] and exposes
//! a cheap-to-clone [`AuthUser`] extractor, so handlers just take `auth: AuthUser` and use
//! `auth.user_id` (the Clerk `sub` claim) for per-user scoping.

use axum::Json;
use axum::extract::FromRequestParts;
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::IntoResponse;
use clerk_rs::validators::authorizer::ClerkJwt;
use serde::{Deserialize, Serialize};
use std::ops::Deref;
use std::sync::Arc;
use utoipa::ToSchema;

/// JSON error body for auth rejections.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ErrorBody {
  pub error: String,
}

/// Authenticated caller (one allocation per request, cheap `Arc` clone).
#[derive(Clone, Debug)]
pub struct AuthUserInner {
  /// Clerk user id (`sub` claim).
  pub user_id: String,
}

/// Extractor for the authenticated caller. Inserted-source is [`ClerkJwt`]
/// (placed in extensions by `ClerkLayer`); handlers take this directly.
#[derive(Clone, Debug)]
pub struct AuthUser(pub Arc<AuthUserInner>);

impl Deref for AuthUser {
  type Target = AuthUserInner;

  fn deref(&self) -> &Self::Target {
    &self.0
  }
}

impl AuthUser {
  pub fn user_id(&self) -> &str {
    &self.0.user_id
  }
}

/// JSON error response helper for route handlers.
pub fn error_response(status: StatusCode, message: impl Into<String>) -> axum::response::Response {
  (
    status,
    Json(ErrorBody {
      error: message.into(),
    }),
  )
    .into_response()
}

impl<S> FromRequestParts<S> for AuthUser
where
  S: Send + Sync,
{
  type Rejection = (StatusCode, Json<ErrorBody>);

  async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
    // `ClerkLayer` inserts `ClerkJwt` on success; its absence means the layer
    // did not run (mis-wired route) or auth failed upstream.
    let jwt = parts.extensions.get::<ClerkJwt>().cloned().ok_or_else(|| {
      (
        StatusCode::UNAUTHORIZED,
        Json(ErrorBody {
          error: "not authenticated".to_string(),
        }),
      )
    })?;
    Ok(Self(Arc::new(AuthUserInner { user_id: jwt.sub })))
  }
}
