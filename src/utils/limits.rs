//! Per-user limits and the server-wide AI budget, read from the environment.
//!
//! Every limit has a default, can be set to a number, or to `unlimited`.
//! `0` switches the feature off for everyone. Counting lives in
//! [`crate::utils::usage`]; the per-minute request limiter in
//! [`crate::utils::rate_limit`].

use std::collections::HashSet;

use chrono::{DateTime, Datelike, Months, NaiveDate, NaiveTime, Utc};

/// `None` = unlimited.
pub type Limit = Option<i64>;

/// Something counted per user and period. The key is stored in
/// `usage_counters.metric`, so renaming one resets its counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Metric {
  ChatMessages,
  /// Model tokens used by chat (input + output, tools included).
  ChatTokens,
  /// Replies that searched the web.
  WebSearches,
  /// Replies that ran Python.
  PythonRuns,
  /// Pages read into the search index (OCR included).
  IndexPages,
  Searches,
  /// LLM-suggested "related matches" that accompany a search.
  RelatedSearches,
  VoiceClips,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
  Day,
  Month,
}

impl Window {
  pub fn as_str(self) -> &'static str {
    match self {
      Window::Day => "day",
      Window::Month => "month",
    }
  }

  /// Key of the UTC period `now` falls in.
  pub fn period(self, now: DateTime<Utc>) -> String {
    match self {
      Window::Day => now.format("%Y-%m-%d").to_string(),
      Window::Month => now.format("%Y-%m").to_string(),
    }
  }

  /// When that period ends and the counter starts over.
  pub fn resets_at(self, now: DateTime<Utc>) -> DateTime<Utc> {
    let today = now.date_naive();
    let next = match self {
      Window::Day => today.succ_opt(),
      Window::Month => {
        NaiveDate::from_ymd_opt(today.year(), today.month(), 1).map(|d| d + Months::new(1))
      }
    };
    next.unwrap_or(today).and_time(NaiveTime::MIN).and_utc()
  }
}

impl Metric {
  /// The meters shown to the user, in display order.
  pub const VISIBLE: [Metric; 7] = [
    Metric::ChatMessages,
    Metric::ChatTokens,
    Metric::WebSearches,
    Metric::PythonRuns,
    Metric::IndexPages,
    Metric::Searches,
    Metric::VoiceClips,
  ];

  pub fn key(self) -> &'static str {
    match self {
      Metric::ChatMessages => "chat_messages",
      Metric::ChatTokens => "chat_tokens",
      Metric::WebSearches => "web_searches",
      Metric::PythonRuns => "python_runs",
      Metric::IndexPages => "index_pages",
      Metric::Searches => "searches",
      Metric::RelatedSearches => "related_searches",
      Metric::VoiceClips => "voice_clips",
    }
  }

  pub fn window(self) -> Window {
    match self {
      Metric::IndexPages => Window::Month,
      _ => Window::Day,
    }
  }

  /// Plural noun for messages: "You've used all 20 chat messages …".
  fn noun(self) -> &'static str {
    match self {
      Metric::ChatMessages => "chat messages",
      Metric::ChatTokens => "AI tokens",
      Metric::WebSearches => "web search replies",
      Metric::PythonRuns => "Python replies",
      Metric::IndexPages => "indexing pages",
      Metric::Searches => "AI searches",
      Metric::RelatedSearches => "related searches",
      Metric::VoiceClips => "voice clips",
    }
  }

  /// User-facing text for a used-up limit.
  pub fn exceeded_message(self, limit: i64, resets_at: DateTime<Utc>) -> String {
    if limit == 0 {
      return format!("This server has {} turned off.", self.noun());
    }
    let when = match self.window() {
      Window::Day => "today. They reset at midnight UTC".to_string(),
      Window::Month => format!("this month. They reset on {}", resets_at.format("%-d %B")),
    };
    format!("You've used all {limit} {} for {when}.", self.noun())
  }
}

#[derive(Clone, Debug)]
pub struct Limits {
  /// Total bytes of one user's files.
  pub storage_bytes: Limit,
  pub chat_messages: Limit,
  pub chat_tokens: Limit,
  pub web_searches: Limit,
  pub python_runs: Limit,
  pub index_pages: Limit,
  pub searches: Limit,
  pub voice_clips: Limit,
  /// AI tokens per day across **all** users; AI pauses when it is spent.
  pub global_ai_tokens: Limit,
  /// Non-`GET` requests per user and minute.
  pub writes_per_minute: Limit,
  /// `GET` requests per user and minute.
  pub reads_per_minute: Limit,
  /// Better Auth user ids exempt from the per-user limits (not the global one).
  pub unlimited_users: HashSet<String>,
}

impl Default for Limits {
  fn default() -> Self {
    Self {
      storage_bytes: Some(1024 * 1024 * 1024),
      chat_messages: Some(20),
      chat_tokens: Some(500_000),
      web_searches: Some(5),
      python_runs: Some(5),
      index_pages: Some(300),
      searches: Some(200),
      voice_clips: Some(20),
      global_ai_tokens: Some(20_000_000),
      writes_per_minute: Some(120),
      reads_per_minute: Some(300),
      unlimited_users: HashSet::new(),
    }
  }
}

impl Limits {
  /// Defaults overridden by `var(name)`; a malformed value is an error.
  pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
    let read = |name: &str, default: Limit| -> Result<Limit, String> {
      match var(name) {
        Some(raw) => parse_limit(name, &raw),
        None => Ok(default),
      }
    };
    let d = Self::default();
    Ok(Self {
      storage_bytes: read("LIMIT_STORAGE_BYTES", d.storage_bytes)?,
      chat_messages: read("LIMIT_CHAT_MESSAGES_PER_DAY", d.chat_messages)?,
      chat_tokens: read("LIMIT_CHAT_TOKENS_PER_DAY", d.chat_tokens)?,
      web_searches: read("LIMIT_WEB_SEARCHES_PER_DAY", d.web_searches)?,
      python_runs: read("LIMIT_PYTHON_RUNS_PER_DAY", d.python_runs)?,
      index_pages: read("LIMIT_INDEX_PAGES_PER_MONTH", d.index_pages)?,
      searches: read("LIMIT_SEARCHES_PER_DAY", d.searches)?,
      voice_clips: read("LIMIT_VOICE_CLIPS_PER_DAY", d.voice_clips)?,
      global_ai_tokens: read("LIMIT_GLOBAL_AI_TOKENS_PER_DAY", d.global_ai_tokens)?,
      writes_per_minute: read("LIMIT_WRITES_PER_MINUTE", d.writes_per_minute)?,
      reads_per_minute: read("LIMIT_READS_PER_MINUTE", d.reads_per_minute)?,
      unlimited_users: var("UNLIMITED_USER_IDS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect(),
    })
  }

  pub fn is_unlimited(&self, user_id: &str) -> bool {
    self.unlimited_users.contains(user_id)
  }

  /// The limit on `metric` for this user.
  pub fn for_user(&self, user_id: &str, metric: Metric) -> Limit {
    if self.is_unlimited(user_id) {
      return None;
    }
    match metric {
      Metric::ChatMessages => self.chat_messages,
      Metric::ChatTokens => self.chat_tokens,
      Metric::WebSearches => self.web_searches,
      Metric::PythonRuns => self.python_runs,
      Metric::IndexPages => self.index_pages,
      Metric::Searches | Metric::RelatedSearches => self.searches,
      Metric::VoiceClips => self.voice_clips,
    }
  }

  pub fn storage_for(&self, user_id: &str) -> Limit {
    if self.is_unlimited(user_id) {
      None
    } else {
      self.storage_bytes
    }
  }
}

fn parse_limit(name: &str, raw: &str) -> Result<Limit, String> {
  let raw = raw.trim();
  if raw.eq_ignore_ascii_case("unlimited") {
    return Ok(None);
  }
  match raw.parse::<i64>() {
    Ok(n) if n >= 0 => Ok(Some(n)),
    _ => Err(format!(
      "{name}: expected a whole number (0 = off) or `unlimited`, got `{raw}`"
    )),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn at(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
  }

  #[test]
  fn periods_roll_over_in_utc() {
    let now = at("2026-12-31T23:59:59Z");
    assert_eq!(Window::Day.period(now), "2026-12-31");
    assert_eq!(Window::Month.period(now), "2026-12");
    assert_eq!(Window::Day.resets_at(now), at("2027-01-01T00:00:00Z"));
    assert_eq!(Window::Month.resets_at(now), at("2027-01-01T00:00:00Z"));
    assert_eq!(
      Window::Month.resets_at(at("2027-01-31T10:00:00Z")),
      at("2027-02-01T00:00:00Z")
    );
  }

  #[test]
  fn env_overrides_defaults() {
    let limits = Limits::from_vars(|name| match name {
      "LIMIT_CHAT_MESSAGES_PER_DAY" => Some("7".into()),
      "LIMIT_STORAGE_BYTES" => Some("Unlimited".into()),
      "LIMIT_VOICE_CLIPS_PER_DAY" => Some("0".into()),
      "UNLIMITED_USER_IDS" => Some(" user_a, ,user_b ".into()),
      _ => None,
    })
    .unwrap();
    assert_eq!(limits.for_user("u", Metric::ChatMessages), Some(7));
    assert_eq!(limits.storage_for("u"), None);
    assert_eq!(limits.for_user("u", Metric::VoiceClips), Some(0));
    assert_eq!(limits.for_user("u", Metric::IndexPages), Some(300));
    assert_eq!(limits.for_user("user_b", Metric::IndexPages), None);
  }

  #[test]
  fn bad_values_are_rejected_with_the_variable_name() {
    for bad in ["-1", "1.5", "1GB", "lots"] {
      let err =
        Limits::from_vars(|n| (n == "LIMIT_STORAGE_BYTES").then(|| bad.to_string())).unwrap_err();
      assert!(err.contains("LIMIT_STORAGE_BYTES"), "{err}");
    }
  }

  #[test]
  fn messages_say_when_the_limit_resets() {
    let now = at("2027-01-15T10:00:00Z");
    assert_eq!(
      Metric::ChatMessages.exceeded_message(20, Window::Day.resets_at(now)),
      "You've used all 20 chat messages for today. They reset at midnight UTC."
    );
    assert_eq!(
      Metric::IndexPages.exceeded_message(300, Window::Month.resets_at(now)),
      "You've used all 300 indexing pages for this month. They reset on 1 February."
    );
  }
}
