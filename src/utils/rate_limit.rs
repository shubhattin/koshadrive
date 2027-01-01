//! Per-user request limiter: fixed one-minute windows, in memory.
//!
//! This only smooths bursts (scripts, runaway tabs), so it does not need to be
//! exact across instances; each server process counts on its own. The limits
//! that protect storage and AI spend are in Postgres ([`crate::utils::usage`]).
//!
//! Reads get a higher limit than writes: a tab following a live reply or an
//! indexing run polls about once a second.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use clerk_rs::validators::authorizer::ClerkJwt;

use crate::auth::error_response;
use crate::utils::limits::Limits;

const WINDOW: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
  Read,
  Write,
}

struct Counts {
  since: Instant,
  hits: HashMap<(String, Kind), i64>,
}

#[derive(Clone)]
pub struct RateLimiter {
  limits: Arc<Limits>,
  counts: Arc<Mutex<Counts>>,
}

impl RateLimiter {
  pub fn new(limits: Limits) -> Self {
    Self {
      limits: Arc::new(limits),
      counts: Arc::new(Mutex::new(Counts {
        since: Instant::now(),
        hits: HashMap::new(),
      })),
    }
  }

  /// Count one request; `Err(seconds)` says how long to wait.
  fn hit(&self, user_id: &str, kind: Kind, now: Instant) -> Result<(), u64> {
    let limit = match kind {
      Kind::Read => self.limits.reads_per_minute,
      Kind::Write => self.limits.writes_per_minute,
    };
    let Some(limit) = limit.filter(|_| !self.limits.is_unlimited(user_id)) else {
      return Ok(());
    };
    let Ok(mut counts) = self.counts.lock() else {
      return Ok(());
    };
    // One shared window for everyone: starting a new one drops all old
    // entries, so the map never outgrows one minute of users.
    if now.duration_since(counts.since) >= WINDOW {
      counts.since = now;
      counts.hits.clear();
    }
    let left = WINDOW.saturating_sub(now.duration_since(counts.since));
    let used = counts.hits.entry((user_id.to_string(), kind)).or_insert(0);
    if *used >= limit {
      return Err(left.as_secs().max(1));
    }
    *used += 1;
    Ok(())
  }
}

/// Middleware; must run inside the Clerk layer, which sets [`ClerkJwt`].
pub async fn enforce(State(limiter): State<RateLimiter>, req: Request, next: Next) -> Response {
  let kind = if req.method() == Method::GET {
    Kind::Read
  } else {
    Kind::Write
  };
  let verdict = match req.extensions().get::<ClerkJwt>() {
    Some(jwt) => limiter.hit(&jwt.sub, kind, Instant::now()),
    None => Ok(()), // `AuthUser` rejects the request with a 401
  };
  match verdict {
    Ok(()) => next.run(req).await,
    Err(wait) => {
      let mut res = error_response(
        StatusCode::TOO_MANY_REQUESTS,
        format!("Too many requests. Try again in {wait} seconds."),
      );
      if let Ok(v) = HeaderValue::from_str(&wait.to_string()) {
        res.headers_mut().insert(header::RETRY_AFTER, v);
      }
      res
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn limiter() -> RateLimiter {
    RateLimiter::new(Limits {
      writes_per_minute: Some(2),
      reads_per_minute: Some(3),
      unlimited_users: ["vip".to_string()].into(),
      ..Limits::default()
    })
  }

  #[test]
  fn counts_users_and_kinds_separately() {
    let l = limiter();
    let t = Instant::now();
    assert!(l.hit("a", Kind::Write, t).is_ok());
    assert!(l.hit("a", Kind::Write, t).is_ok());
    assert!(l.hit("a", Kind::Write, t).is_err());
    assert!(l.hit("a", Kind::Read, t).is_ok());
    assert!(l.hit("b", Kind::Write, t).is_ok());
    for _ in 0..10 {
      assert!(l.hit("vip", Kind::Write, t).is_ok());
    }
  }

  #[test]
  fn a_new_minute_starts_over() {
    let l = limiter();
    let t = Instant::now();
    while l.hit("a", Kind::Write, t).is_ok() {}
    let wait = l
      .hit("a", Kind::Write, t + Duration::from_secs(45))
      .unwrap_err();
    assert!((14..=15).contains(&wait), "{wait}");
    assert!(l.hit("a", Kind::Write, t + Duration::from_secs(61)).is_ok());
  }

  /// Same layer order as `app.rs`: the sign-in layer is added last, so it runs
  /// first and the limiter can see who is asking.
  #[tokio::test]
  async fn signed_in_requests_over_the_limit_get_a_429() {
    use axum::body::Body;
    use axum::middleware::from_fn_with_state;
    use tower::ServiceExt;

    async fn sign_in(mut req: Request, next: Next) -> Response {
      let jwt = serde_json::json!({
        "azp": null, "exp": 0, "iat": 0, "iss": "", "nbf": 0, "sid": null, "sub": "a", "act": null
      });
      req
        .extensions_mut()
        .insert(serde_json::from_value::<ClerkJwt>(jwt).unwrap());
      next.run(req).await
    }
    let app: axum::Router = axum::Router::new()
      .route("/", axum::routing::post(|| async { "ok" }))
      .route_layer(from_fn_with_state(limiter(), enforce))
      .route_layer(axum::middleware::from_fn(sign_in));
    let mut statuses = Vec::new();
    for _ in 0..3 {
      let req = Request::post("/").body(Body::empty()).unwrap();
      let res = app.clone().oneshot(req).await.unwrap();
      if res.status() == StatusCode::TOO_MANY_REQUESTS {
        assert!(res.headers().contains_key(header::RETRY_AFTER));
      }
      statuses.push(res.status().as_u16());
    }
    assert_eq!(statuses, [200, 200, 429]);
  }
}
