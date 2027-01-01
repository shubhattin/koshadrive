//! Caller identity from the self-hosted Better Auth server.
//!
//! Users and sessions live on that server (`PUBLIC_BETTER_AUTH_URL`), not
//! here. Its session cookie is shared with this app because both run on
//! subdomains of one domain (or on `localhost` in dev). [`require_user`]
//! forwards the request's `Cookie` header to `GET {auth}/api/auth/get-session`
//! and inserts [`AuthUser`] into the request, so handlers just take
//! `auth: AuthUser` and scope every query by `auth.user_id()`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

/// JSON error body for auth rejections.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ErrorBody {
  pub error: String,
}

/// JSON error response helper for route handlers.
pub fn error_response(status: StatusCode, message: impl Into<String>) -> Response {
  (
    status,
    Json(ErrorBody {
      error: message.into(),
    }),
  )
    .into_response()
}

/// Authenticated caller (cheap to clone), inserted by [`require_user`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthUser(Arc<str>);

impl AuthUser {
  /// `id` is the Better Auth user id.
  pub fn new(id: impl Into<Arc<str>>) -> Self {
    Self(id.into())
  }

  pub fn user_id(&self) -> &str {
    &self.0
  }
}

impl<S> FromRequestParts<S> for AuthUser
where
  S: Send + Sync,
{
  type Rejection = Response;

  async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
    // Absence means the route is not wrapped in `require_user` (mis-wired).
    parts
      .extensions
      .get::<AuthUser>()
      .cloned()
      .ok_or_else(|| error_response(StatusCode::UNAUTHORIZED, "not authenticated"))
  }
}

/// `get-session` body; the endpoint answers JSON `null` when signed out.
#[derive(Debug, Deserialize)]
struct Session {
  user: SessionUser,
}

#[derive(Debug, Deserialize)]
struct SessionUser {
  id: String,
  /// Set by Better Auth's admin plugin; absent without it.
  #[serde(default)]
  banned: Option<bool>,
}

/// How long a session is trusted without asking again. Following a live reply
/// polls every 1.5 s, which would otherwise all reach the auth server. A
/// session revoked there keeps working here for at most this long.
const SESSION_TTL: Duration = Duration::from_secs(30);
const SESSION_CACHE_MAX: usize = 10_000;

/// SHA-256 of a `Cookie` header; the cookie itself is not kept.
type CookieHash = [u8; 32];

/// Looks sessions up on the auth server, with a short cache of valid ones.
#[derive(Clone)]
pub struct Sessions {
  http: reqwest::Client,
  url: Arc<str>,
  valid: Arc<Mutex<HashMap<CookieHash, (Instant, AuthUser)>>>,
}

impl Sessions {
  /// `auth_url`: origin of the Better Auth server, without a trailing slash.
  pub fn new(auth_url: &str) -> Result<Self, String> {
    let http = reqwest::Client::builder()
      .timeout(Duration::from_secs(10))
      // The cookie must go to the auth server and nowhere else.
      .redirect(reqwest::redirect::Policy::none())
      .build()
      .map_err(|e| format!("failed to build the auth HTTP client: {e}"))?;
    Ok(Self {
      http,
      url: format!("{auth_url}/api/auth/get-session").into(),
      valid: Arc::default(),
    })
  }

  /// The user signed in with this `Cookie` header, if any.
  async fn user(&self, cookie: &str) -> Result<Option<AuthUser>, reqwest::Error> {
    // No session cookie: don't bother the auth server.
    if !cookie.contains("session_token") {
      return Ok(None);
    }
    let hash: CookieHash = Sha256::digest(cookie).into();
    if let Ok(valid) = self.valid.lock()
      && let Some((at, user)) = valid.get(&hash)
      && at.elapsed() < SESSION_TTL
    {
      return Ok(Some(user.clone()));
    }
    let session: Option<Session> = self
      .http
      .get(&*self.url)
      .header(header::COOKIE, cookie)
      .send()
      .await?
      .error_for_status()?
      .json()
      .await?;
    let user = session
      .map(|s| s.user)
      .filter(|u| !u.banned.unwrap_or(false))
      .map(|u| AuthUser::new(u.id));
    // Only valid sessions are cached: signing in works at once.
    if let (Some(user), Ok(mut valid)) = (&user, self.valid.lock()) {
      if valid.len() >= SESSION_CACHE_MAX {
        valid.retain(|_, (at, _)| at.elapsed() < SESSION_TTL);
      }
      if valid.len() < SESSION_CACHE_MAX {
        valid.insert(hash, (Instant::now(), user.clone()));
      }
    }
    Ok(user)
  }
}

/// Browsers attach the session cookie to requests other sites make, too. They
/// also say where a request came from (`Sec-Fetch-Site`), so anything that
/// changes data must come from our own pages. Sibling subdomains count as
/// other sites.
fn is_cross_site_write(method: &Method, headers: &HeaderMap) -> bool {
  if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
    return false;
  }
  headers
    .get("sec-fetch-site")
    .and_then(|v| v.to_str().ok())
    .is_some_and(|site| site != "same-origin" && site != "none")
}

/// Route layer: signed-in users only.
pub async fn require_user(
  State(sessions): State<Sessions>,
  mut req: Request,
  next: Next,
) -> Response {
  if is_cross_site_write(req.method(), req.headers()) {
    return error_response(StatusCode::FORBIDDEN, "cross-site request refused");
  }
  // HTTP/2 may split cookies over several header lines.
  let cookie = req
    .headers()
    .get_all(header::COOKIE)
    .iter()
    .filter_map(|v| v.to_str().ok())
    .collect::<Vec<_>>()
    .join("; ");
  match sessions.user(&cookie).await {
    Ok(Some(user)) => {
      req.extensions_mut().insert(user);
      next.run(req).await
    }
    Ok(None) => error_response(StatusCode::UNAUTHORIZED, "not authenticated"),
    Err(e) => {
      eprintln!("session lookup on the auth server failed: {e}");
      error_response(
        StatusCode::BAD_GATEWAY,
        "The sign-in service is not reachable right now. Try again in a moment.",
      )
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use axum::Router;
  use axum::body::{Body, to_bytes};
  use axum::routing::{get, post};
  use std::sync::atomic::{AtomicUsize, Ordering};
  use tower::ServiceExt;

  /// A stand-in auth server that knows a few cookies, and an app behind it.
  async fn app() -> (Router, Arc<AtomicUsize>) {
    let lookups = Arc::new(AtomicUsize::new(0));
    let counter = lookups.clone();
    let get_session = move |headers: HeaderMap| {
      counter.fetch_add(1, Ordering::SeqCst);
      async move {
        let cookie = headers[header::COOKIE].to_str().unwrap().to_string();
        let user = |v: serde_json::Value| Json(serde_json::json!({ "session": {}, "user": v }));
        match cookie.rsplit('=').next().unwrap() {
          "ada" => user(serde_json::json!({ "id": "u_ada", "name": "Ada" })).into_response(),
          "bad" => user(serde_json::json!({ "id": "u_bad", "banned": true })).into_response(),
          "down" => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
          _ => Json(serde_json::Value::Null).into_response(),
        }
      }
    };
    let server = Router::new().route("/api/auth/get-session", get(get_session));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, server).await });
    let app = Router::new()
      .route(
        "/",
        get(|auth: AuthUser| async move { auth.user_id().to_string() }),
      )
      .route("/", post(|| async { "done" }))
      .route_layer(axum::middleware::from_fn_with_state(
        Sessions::new(&url).unwrap(),
        require_user,
      ));
    (app, lookups)
  }

  async fn call(app: &Router, method: &str, headers: &[(&str, &str)]) -> (u16, String) {
    let mut req = Request::builder().method(method).uri("/");
    for (k, v) in headers {
      req = req.header(*k, *v);
    }
    let res = app
      .clone()
      .oneshot(req.body(Body::empty()).unwrap())
      .await
      .unwrap();
    let status = res.status().as_u16();
    let body = to_bytes(res.into_body(), 1 << 16).await.unwrap();
    (status, String::from_utf8_lossy(&body).into_owned())
  }

  const TOKEN: &str = "__Secure-better-auth.session_token=";

  #[tokio::test]
  async fn the_cookie_decides_who_is_calling() {
    let (app, lookups) = app().await;
    let with = |who: &str| format!("theme=dark; {TOKEN}{who}");
    let ada = with("ada");
    let (status, body) = call(&app, "GET", &[("cookie", &ada)]).await;
    assert_eq!((status, body.as_str()), (200, "u_ada"));
    for (who, want) in [("nobody", 401), ("bad", 401), ("down", 502)] {
      let cookie = with(who);
      assert_eq!(
        call(&app, "GET", &[("cookie", &cookie)]).await.0,
        want,
        "{who}"
      );
    }
    // No session cookie: refused without asking the auth server.
    let before = lookups.load(Ordering::SeqCst);
    assert_eq!(call(&app, "GET", &[]).await.0, 401);
    assert_eq!(call(&app, "GET", &[("cookie", "theme=dark")]).await.0, 401);
    assert_eq!(lookups.load(Ordering::SeqCst), before);
  }

  #[tokio::test]
  async fn only_valid_sessions_are_cached() {
    let (app, lookups) = app().await;
    let ada = format!("{TOKEN}ada");
    let nobody = format!("{TOKEN}nobody");
    for _ in 0..5 {
      assert_eq!(call(&app, "GET", &[("cookie", &ada)]).await.0, 200);
    }
    assert_eq!(lookups.load(Ordering::SeqCst), 1);
    for _ in 0..2 {
      assert_eq!(call(&app, "GET", &[("cookie", &nobody)]).await.0, 401);
    }
    assert_eq!(lookups.load(Ordering::SeqCst), 3);
  }

  #[tokio::test]
  async fn writes_from_other_sites_are_refused() {
    let (app, _) = app().await;
    let ada = format!("{TOKEN}ada");
    for (site, want) in [
      ("same-origin", 200),
      ("same-site", 403),
      ("cross-site", 403),
    ] {
      let headers = [("cookie", ada.as_str()), ("sec-fetch-site", site)];
      assert_eq!(call(&app, "POST", &headers).await.0, want, "{site}");
      assert_eq!(call(&app, "GET", &headers).await.0, 200, "{site}");
    }
    // Not a browser.
    assert_eq!(call(&app, "POST", &[("cookie", &ada)]).await.0, 200);
  }
}
