//! Date / time context for the chat model.
//!
//! The model has no clock. Each chat gets one fixed line at the end of its
//! system prompt — the date and time of the user's **first** message, in the
//! user's timezone — so the prompt (and everything cached after it) stays the
//! same for the whole conversation. When the exact current time matters
//! later, the model calls the `get_current_time` tool instead.
//!
//! The browser sends its IANA timezone (`Asia/Kolkata`) with each message;
//! a missing or unknown name falls back to UTC. Converting a stored UTC
//! instant through the named zone is deterministic, so the start line never
//! changes between turns (unlike a fixed offset, which DST would shift).

use chrono::{DateTime, Utc};
use chrono_tz::Tz;

/// The user's timezone from an IANA name, or UTC when missing / unknown.
pub fn parse_tz(name: Option<&str>) -> Tz {
  name
    .map(str::trim)
    .filter(|n| !n.is_empty() && n.len() <= 64)
    .and_then(|n| n.parse::<Tz>().ok())
    .unwrap_or(Tz::UTC)
}

/// `Tuesday, 17 November 2026, 23:35 (Asia/Kolkata, UTC+05:30)`.
pub fn describe(at: DateTime<Utc>, tz: Tz) -> String {
  let local = at.with_timezone(&tz);
  format!(
    "{} ({}, UTC{})",
    local.format("%A, %-d %B %Y, %H:%M"),
    tz.name(),
    local.format("%:z")
  )
}

/// Last line of the system prompt: when the conversation started.
pub fn conversation_start_note(started: DateTime<Utc>, tz: Tz) -> String {
  format!(
    "The user's first message in this conversation was sent on {}. Use this for \"today\", \"this year\" and similar. It is not a live clock: call get_current_time only when the exact current date or time matters, e.g. the user asks for the time, or the conversation may have continued on a later day.",
    describe(started, tz)
  )
}

/// `get_current_time` tool output.
pub fn current_time_text(now: DateTime<Utc>, tz: Tz) -> String {
  format!(
    "Current date and time: {}\nUTC: {}",
    describe(now, tz),
    now.format("%Y-%m-%dT%H:%M:%SZ")
  )
}

#[cfg(test)]
mod tests {
  use super::*;
  use chrono::TimeZone;

  fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
  }

  #[test]
  fn unknown_or_missing_timezone_is_utc() {
    assert_eq!(parse_tz(None), Tz::UTC);
    assert_eq!(parse_tz(Some("  ")), Tz::UTC);
    assert_eq!(parse_tz(Some("Mars/Olympus")), Tz::UTC);
    assert_eq!(parse_tz(Some(" Asia/Kolkata ")), Tz::Asia__Kolkata);
  }

  #[test]
  fn describes_local_time_with_zone_and_offset() {
    // 18:05 UTC is 23:35 in India.
    assert_eq!(
      describe(at(2026, 11, 17, 18, 5), Tz::Asia__Kolkata),
      "Tuesday, 17 November 2026, 23:35 (Asia/Kolkata, UTC+05:30)"
    );
    // Local date can differ from the UTC date.
    assert!(
      describe(at(2026, 11, 17, 20, 0), Tz::Asia__Kolkata).starts_with("Wednesday, 18 November")
    );
  }

  #[test]
  fn named_zones_follow_daylight_saving() {
    assert!(describe(at(2026, 1, 15, 12, 0), Tz::America__New_York).ends_with("UTC-05:00)"));
    assert!(describe(at(2026, 7, 15, 12, 0), Tz::America__New_York).ends_with("UTC-04:00)"));
  }

  #[test]
  fn tool_output_has_local_and_utc() {
    let text = current_time_text(at(2026, 11, 17, 18, 5), Tz::Asia__Kolkata);
    assert!(text.contains("23:35 (Asia/Kolkata, UTC+05:30)"));
    assert!(text.contains("UTC: 2026-11-17T18:05:00Z"));
  }
}
