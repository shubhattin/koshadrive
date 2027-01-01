//! Query expansion for short searches: one fast LLM call turns a query like
//! `japan` into related keywords (`Japanese`, `Tokyo`, `Nippon`, …) that a
//! matching passage might literally contain. The terms then run as a keyword
//! (FTS) search, so a document that only says "McGraw Hill, Tokyo" is found
//! for "japan" without depending on where chunk boundaries fall.
//!
//! Why only short queries ([`should_expand`]): embeddings handle full
//! questions well, but a one-to-three-word query has little meaning for a
//! vector to match, and a passing mention inside a chunk scores near the
//! noise floor (measured: "japan" vs the chunk holding "McGraw Hill, Tokyo"
//! at 0.04–0.12 cosine). Longer queries only got paraphrased back, so they
//! skip the call and its latency.
//!
//! The call goes to OpenRouter's chat completions with
//! `provider.sort = "latency"` and reasoning off. Measured from India on
//! `deepseek/deepseek-v4.1-flash`: ~1.5s median, ~2s p90, ~40 output tokens.
//!
//! Reliability ([`expand`]): `provider.require_parameters` keeps routing off
//! providers that would ignore JSON mode. A failed attempt (HTTP / provider
//! error, or a reply without the terms JSON) is retried at once, and an
//! attempt still running after [`BACKUP_AFTER`] gets a backup request raced
//! against it. All of it fits in [`TOTAL_BUDGET`]; related matches load
//! below the main results, so that wait does not block the page.

use std::sync::LazyLock;
use std::time::Duration;

use serde::Deserialize;

const CHAT_URL: &str = "https://openrouter.ai/api/v1/chat/completions";

/// Queries with at most this many words are expanded.
pub const MAX_QUERY_WORDS: usize = 3;
/// …and at most this many characters.
pub const MAX_QUERY_CHARS: usize = 40;
/// Most related terms kept from one expansion.
pub const MAX_TERMS: usize = 8;
/// Longer "terms" are sentences, not keywords: dropped.
const MAX_TERM_CHARS: usize = 60;

const SYSTEM_PROMPT: &str = "You expand a document-search query into short keyword phrases that a matching passage might literally contain: synonyms, related places, people, organisations, abbreviations and alternative spellings. Give at most 8 phrases of 1-4 words each, in English, most useful first. Do not repeat the query itself. Reply with JSON only: {\"terms\": [\"...\"]}. Example: \"japan\" -> {\"terms\": [\"Tokyo\", \"Nippon\", \"Japanese\", \"Osaka\", \"Kyoto\", \"Mount Fuji\"]}";

/// Whole expansion, backup and retry included, gives up after this. Sized
/// for one slow attempt: a ~5s stalled DNS lookup (seen on a dev machine
/// after idle) plus a ~2s call still fits.
pub const TOTAL_BUDGET: Duration = Duration::from_secs(12);
/// An attempt still running after this gets a backup request raced against
/// it. Healthy calls finish in ~1.5s (p90 ~2s), so backups are rare.
pub const BACKUP_AFTER: Duration = Duration::from_secs(4);

/// Shared client with pooled keep-alive connections. [`expand`] enforces
/// [`TOTAL_BUDGET`]; the client timeout is only a backstop.
static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
  reqwest::Client::builder()
    .connect_timeout(Duration::from_secs(5))
    .timeout(TOTAL_BUDGET)
    .pool_idle_timeout(Duration::from_secs(90))
    .build()
    .unwrap_or_else(|_| reqwest::Client::new())
});

/// OpenRouter key + model, from [`EnvConfig::query_expansion_settings`](crate::utils::config::EnvConfig::query_expansion_settings).
#[derive(Clone, Debug)]
pub struct ExpansionSettings {
  pub api_key: String,
  pub model: String,
}

/// Whether `query` is short enough to benefit from expansion.
pub fn should_expand(query: &str) -> bool {
  let query = query.trim();
  let words = query.split_whitespace().count();
  (1..=MAX_QUERY_WORDS).contains(&words) && query.chars().count() <= MAX_QUERY_CHARS
}

#[derive(Deserialize)]
struct ChatResponse {
  choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
  message: ChatMessage,
}

#[derive(Deserialize)]
struct ChatMessage {
  content: Option<String>,
}

#[derive(Deserialize)]
struct Terms {
  terms: Vec<serde_json::Value>,
}

/// Ask the model for related keywords. `Ok(vec![])` means it had nothing
/// useful; `Err` means every attempt failed or [`TOTAL_BUDGET`] ran out.
pub async fn expand(settings: &ExpansionSettings, query: &str) -> Result<Vec<String>, String> {
  let run = with_backup(BACKUP_AFTER, || attempt(settings, query));
  tokio::time::timeout(TOTAL_BUDGET, run)
    .await
    .unwrap_or_else(|_| {
      Err(format!(
        "query expansion timed out after {}s",
        TOTAL_BUDGET.as_secs()
      ))
    })
}

/// Runs `attempt` once; a second run starts when the first fails, or when it
/// is still running after `backup_after`. The first success wins; at most
/// two runs.
async fn with_backup<T, F, Fut>(backup_after: Duration, attempt: F) -> Result<T, String>
where
  F: Fn() -> Fut,
  Fut: std::future::Future<Output = Result<T, String>>,
{
  let first = attempt();
  tokio::pin!(first);
  let first_err = tokio::select! {
    result = &mut first => match result {
      Ok(value) => return Ok(value),
      Err(e) => e,
    },
    () = tokio::time::sleep(backup_after) => {
      let backup = attempt();
      tokio::pin!(backup);
      return tokio::select! {
        result = &mut first => match result {
          Ok(value) => Ok(value),
          Err(e) => backup.await.map_err(|b| format!("{e}; backup: {b}")),
        },
        result = &mut backup => match result {
          Ok(value) => Ok(value),
          Err(b) => first.await.map_err(|e| format!("{e}; backup: {b}")),
        },
      };
    }
  };
  attempt()
    .await
    .map_err(|e| format!("{first_err}; retry: {e}"))
}

/// A single chat call. A reply without the terms JSON is an `Err`, so it
/// gets retried like a provider error.
async fn attempt(settings: &ExpansionSettings, query: &str) -> Result<Vec<String>, String> {
  let body = serde_json::json!({
    "model": settings.model,
    "messages": [
      { "role": "system", "content": SYSTEM_PROMPT },
      { "role": "user", "content": query },
    ],
    "max_tokens": 150,
    "temperature": 0,
    "response_format": { "type": "json_object" },
    "reasoning": { "enabled": false },
    // `require_parameters`: only providers that honour every field above
    // (JSON mode especially), so no reply arrives as prose.
    "provider": { "sort": "latency", "require_parameters": true },
  });
  let resp = HTTP
    .post(CHAT_URL)
    .bearer_auth(&settings.api_key)
    .json(&body)
    .send()
    .await
    .map_err(|e| format!("query expansion request failed: {e}"))?;
  let status = resp.status();
  let text = resp
    .text()
    .await
    .map_err(|e| format!("query expansion response unreadable: {e}"))?;
  if !status.is_success() {
    let short: String = text.chars().take(300).collect();
    return Err(format!("query expansion HTTP {}: {short}", status.as_u16()));
  }
  let parsed: ChatResponse =
    serde_json::from_str(&text).map_err(|e| format!("unexpected expansion response: {e}"))?;
  let content = parsed
    .choices
    .into_iter()
    .next()
    .and_then(|c| c.message.content)
    .unwrap_or_default();
  parse_terms(&content, query).ok_or_else(|| {
    let short: String = content.chars().take(120).collect();
    format!("query expansion reply had no terms JSON: {short:?}")
  })
}

/// Pull clean, distinct keyword terms out of the model's JSON reply.
///
/// Tolerates code fences or prose around the object. Drops the query itself,
/// duplicates (case-insensitive), non-strings, overlong phrases and anything
/// without a letter or digit; keeps at most [`MAX_TERMS`]. `None` when the
/// reply holds no `{"terms": [...]}` object at all.
pub fn parse_terms(content: &str, query: &str) -> Option<Vec<String>> {
  let (start, end) = (content.find('{')?, content.rfind('}')?);
  if end <= start {
    return None;
  }
  let parsed = serde_json::from_str::<Terms>(&content[start..=end]).ok()?;
  let query_key = query.trim().to_lowercase();
  let mut seen = std::collections::HashSet::new();
  let mut out = Vec::new();
  for value in parsed.terms {
    let Some(raw) = value.as_str() else { continue };
    let term = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let key = term.to_lowercase();
    if term.is_empty()
      || term.chars().count() > MAX_TERM_CHARS
      || !term.chars().any(char::is_alphanumeric)
      || key == query_key
      || !seen.insert(key)
    {
      continue;
    }
    out.push(term);
    if out.len() == MAX_TERMS {
      break;
    }
  }
  Some(out)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_short_queries_expand() {
    assert!(should_expand("japan"));
    assert!(should_expand("  theory x theory "));
    assert!(!should_expand("theory x theory y"));
    assert!(!should_expand(
      "which programming language is taught in the first semester"
    ));
    assert!(!should_expand("   "));
    assert!(!should_expand(&"a".repeat(41)));
  }

  #[test]
  fn parses_and_cleans_terms() {
    let reply = "```json\n{\"terms\": [\"Japanese\", \"Tokyo\", \"japan\", \"tokyo\", \"  Nippon  \", 3, \"!!\", \"\"]}\n```";
    assert_eq!(
      parse_terms(reply, "Japan").unwrap(),
      vec!["Japanese", "Tokyo", "Nippon"]
    );
  }

  #[test]
  fn caps_terms_and_drops_sentences() {
    let many: Vec<String> = (0..12).map(|i| format!("\"term {i}\"")).collect();
    let reply = format!(
      "{{\"terms\": [\"{}\", {}]}}",
      "x ".repeat(40),
      many.join(",")
    );
    let terms = parse_terms(&reply, "q").unwrap();
    assert_eq!(terms.len(), MAX_TERMS);
    assert_eq!(terms[0], "term 0");
  }

  #[test]
  fn bad_replies_give_no_terms() {
    assert_eq!(parse_terms("no json here", "q"), None);
    assert_eq!(parse_terms("{\"words\": [\"a\"]}", "q"), None);
    assert_eq!(parse_terms("} {", "q"), None);
    // Valid JSON with nothing useful is an answer, not a failure.
    assert_eq!(parse_terms("{\"terms\": []}", "q"), Some(vec![]));
  }

  use std::sync::atomic::{AtomicUsize, Ordering};

  /// Fake attempt: run `n` (0-based) sleeps `delays[n]` ms, then returns
  /// `Ok(n)` or, when `fails[n]`, `Err("e{n}")`.
  async fn fake(runs: &AtomicUsize, delays: &[u64], fails: &[bool]) -> Result<usize, String> {
    let n = runs.fetch_add(1, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(delays[n])).await;
    if fails[n] {
      Err(format!("e{n}"))
    } else {
      Ok(n)
    }
  }

  const AFTER: Duration = Duration::from_millis(4000);

  #[tokio::test(start_paused = true)]
  async fn fast_success_needs_no_backup() {
    let runs = AtomicUsize::new(0);
    let r = with_backup(AFTER, || fake(&runs, &[1500], &[false])).await;
    assert_eq!(r, Ok(0));
    assert_eq!(runs.load(Ordering::SeqCst), 1);
  }

  #[tokio::test(start_paused = true)]
  async fn quick_failure_retries_at_once() {
    let runs = AtomicUsize::new(0);
    let start = tokio::time::Instant::now();
    let r = with_backup(AFTER, || fake(&runs, &[300, 1500], &[true, false])).await;
    assert_eq!(r, Ok(1));
    assert_eq!(start.elapsed(), Duration::from_millis(1800));
  }

  #[tokio::test(start_paused = true)]
  async fn slow_first_loses_to_backup() {
    let runs = AtomicUsize::new(0);
    let start = tokio::time::Instant::now();
    let r = with_backup(AFTER, || fake(&runs, &[20_000, 1500], &[false, false])).await;
    assert_eq!(r, Ok(1));
    assert_eq!(start.elapsed(), Duration::from_millis(5500));
  }

  #[tokio::test(start_paused = true)]
  async fn slow_first_still_wins_if_backup_fails() {
    let runs = AtomicUsize::new(0);
    let r = with_backup(AFTER, || fake(&runs, &[7000, 500], &[false, true])).await;
    assert_eq!(r, Ok(0));
  }

  #[tokio::test(start_paused = true)]
  async fn both_failing_reports_both() {
    let runs = AtomicUsize::new(0);
    let r = with_backup(AFTER, || fake(&runs, &[100, 100], &[true, true])).await;
    assert_eq!(r, Err("e0; retry: e1".to_string()));
    assert_eq!(runs.load(Ordering::SeqCst), 2);
  }
}
