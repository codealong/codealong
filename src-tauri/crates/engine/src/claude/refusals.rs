//! What Claude Code records when Anthropic's safety classifiers stop a reply (2.1.281 to 2.1.358).
//! The reply's lines have `message.stop_reason: "refusal"` (and the classifier's `stop_details`),
//! whatever it had said by then. What comes next says how the turn went:
//!
//! - It's told to go on, once: a `system` / `informational` line ("Opus 5.6's safeguards stopped
//!   the response above · continuing once with that noted"), then a `user` line, `isMeta`, with
//!   `refusalRetry: true` and the reply's id in `refusedMessageId` (neither in 2.1.281), whose text
//!   says a safety classifier stopped it (`retry_words`).
//! - Stopped again, it goes on with another model: a `system` / `model_refusal_fallback` line with
//!   the `originalModel` and the `fallbackModel` it switched to. That second stop has no reply line
//!   of its own.
//! - Or the turn is over: an API error of Claude Code's own, `stop_reason: "refusal"` as well
//!   ("API Error: Opus 5.6 can't help with this. Start a new session to continue."), after a
//!   `system` / `model_refusal_no_fallback` line. `apiError: "dlp_request_denied"` and
//!   `"safety_monitor_blocked"` (2.1.303's code) end one too.
//!
//! Only the last ends the turn and flags the session (`ended`): one that got past it works on, and
//! what its user, its helpers and Codealong send it has to reach it. A stopped reply with nothing
//! after it is a process gone partway through its turn (transcript.rs `turn_step`).

use serde_json::Value;

use crate::model::ApiError;
use crate::util::{parse_rfc3339_ms, truncate};

use super::transcript::str_of;

/// What a line has to hold for `ended` or `Refusals::step` to say anything of it, to skip reading
/// the rest of a long record as JSON. `"refusal` is `stop_reason`'s and the fallback's `trigger`,
/// and starts `"refusalRetry"`.
pub(super) const ENDED_MARKERS: [&str; 3] = ["\"refusal\"", "\"dlp_request_denied\"", "\"safety_monitor_blocked\""];
const REFUSAL_MARKER: &str = "\"refusal";

/// How the message that tells it to go on starts, for a version that doesn't mark the line.
const RETRY: &str = "Your response above was stopped by a safety classifier";

/// How much of what a refusal says is kept: Claude Code's whole error, its links and ids included,
/// is under 400 characters.
const SAID_MAX: usize = 800;

fn is(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool) == Some(true)
}

/// Whether a line is a reply the classifiers stopped, or the error that ends a turn over one. A
/// quoted warning, a tool result or a subagent's old inline reply isn't this session's.
pub(super) fn refused(v: &Value) -> bool {
    v.get("type").and_then(Value::as_str) == Some("assistant")
        && !is(v, "isSidechain")
        && (v.pointer("/message/stop_reason").and_then(Value::as_str) == Some("refusal") || denied(v))
}

fn denied(v: &Value) -> bool {
    matches!(v.get("apiError").and_then(Value::as_str), Some("dlp_request_denied" | "safety_monitor_blocked"))
}

/// Whether a line says a refusal ended the turn, which flags the session (`Session::flagged`).
pub(super) fn ended(v: &Value) -> bool {
    refused(v) && (is(v, "isApiErrorMessage") || denied(v))
}

/// What Claude Code told the agent when it had it go on after a refusal, on that line.
pub(super) fn retry_words(v: &Value) -> Option<&str> {
    if v.get("type").and_then(Value::as_str) != Some("user") || !is(v, "isMeta") || is(v, "isSidechain") {
        return None;
    }
    let text = v.pointer("/message/content")?.as_str()?.trim();
    (is(v, "refusalRetry") || text.starts_with(RETRY)).then_some(text)
}

/// The model it was switched to so that it could go on, and what Claude Code says of that.
pub(super) fn fallback(v: &Value) -> Option<(&str, &str)> {
    let system = v.get("type").and_then(Value::as_str) == Some("system") && v.get("subtype").and_then(Value::as_str) == Some("model_refusal_fallback");
    let to = v.get("fallbackModel").and_then(Value::as_str).filter(|_| system && !is(v, "isSidechain"))?;
    Some((to, v.get("content").and_then(Value::as_str).unwrap_or_default().trim()))
}

/// The refusal that ended the turn on an assistant line (`TranscriptInfo::blocked`), in Claude
/// Code's words, or the classifier's where its error has none.
pub(super) fn blocked_of(v: &Value) -> Option<ApiError> {
    if !ended(v) {
        return None;
    }
    let texts = v.pointer("/message/content").and_then(Value::as_array);
    let error = texts.and_then(|parts| parts.iter().find_map(|p| p.get("text")?.as_str()));
    let said = error.or_else(|| v.pointer("/message/stop_details/explanation").and_then(Value::as_str)).unwrap_or_default().trim();
    let said = said.strip_prefix("API Error: ").unwrap_or(said);
    Some(ApiError { at: str_of(v, "timestamp").as_deref().and_then(parse_rfc3339_ms).unwrap_or(0), said: truncate(said, SAID_MAX) })
}

/// The replies stopped since your last prompt that it was told to go on after.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Refusals {
    pub times: u32,
    /// The model it goes on with since (`fallback`).
    pub switched_to: Option<String>,
    /// The latest reply counted: each has a line for each of its parts.
    pub(super) reply: Option<String>,
    /// It was told to go on, and hasn't replied since: a fallback now is over a second stop.
    pub(super) going_on: bool,
}

impl Refusals {
    /// Whether a line can say anything to `step`.
    pub(super) fn may_hold(line: &str) -> bool {
        line.contains(REFUSAL_MARKER) || line.contains(RETRY)
    }

    /// Takes in one line of the record.
    pub(super) fn step(&mut self, v: &Value) {
        if let Some((to, _)) = fallback(v) {
            self.times += u32::from(self.going_on || self.times == 0);
            self.switched_to = Some(to.to_string());
            self.going_on = false;
        } else if retry_words(v).is_some() {
            self.going_on = true;
        } else if refused(v) && !ended(v) {
            let reply = v.pointer("/message/id").and_then(Value::as_str);
            if reply.is_none() || self.reply.as_deref() != reply {
                self.times += 1;
            }
            self.reply = reply.map(String::from);
            self.going_on = false;
        }
    }

    /// These, with those of the same turn from before the part of the record they were read in.
    pub(super) fn after(self, before: Refusals) -> Refusals {
        Refusals { times: before.times + self.times, switched_to: self.switched_to.or(before.switched_to), ..self }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::json;

    /// A reply the classifiers stopped, one line of it.
    pub(in crate::claude) fn stopped(id: &str) -> Value {
        json!({ "type": "assistant", "timestamp": "2026-12-20T10:00:00.000Z", "message": { "id": id, "model": "claude-opus-5-6", "stop_reason": "refusal", "stop_details": { "type": "refusal", "category": "cyber", "explanation": "Cyber safeguards flagged this message." }, "content": [{ "type": "thinking", "thinking": "" }] } })
    }

    /// Claude Code telling it to go on.
    pub(in crate::claude) fn retry() -> Value {
        json!({ "type": "user", "isMeta": true, "refusalRetry": true, "timestamp": "2026-12-20T10:00:02.000Z", "message": { "role": "user", "content": "Your response above was stopped by a safety classifier — this is not a tool or API error. Do not produce that content again, even reworded." } })
    }

    /// The switch to another model once the retry was stopped too.
    pub(in crate::claude) fn switched() -> Value {
        json!({ "type": "system", "subtype": "model_refusal_fallback", "timestamp": "2026-12-20T10:00:04.000Z", "trigger": "refusal", "direction": "retry", "originalModel": "claude-opus-5-6", "fallbackModel": "claude-opus-4-8", "content": "Opus 5.6's safeguards flagged this message. Switched to Opus 4.8." })
    }

    /// The error a refusal ends the turn on.
    pub(in crate::claude) fn over() -> Value {
        json!({ "type": "assistant", "timestamp": "2026-12-20T10:00:06.000Z", "error": "invalid_request", "isApiErrorMessage": true, "message": { "id": "e1", "model": "<synthetic>", "stop_reason": "refusal", "content": [{ "type": "text", "text": "API Error: Opus 5.6 can't help with this. Start a new session to continue.\n\nLearn more: https://www.anthropic.com/legal/aup" }] } })
    }

    fn after(lines: &[Value]) -> Refusals {
        let mut r = Refusals::default();
        for v in lines {
            let line = v.to_string();
            assert!(Refusals::may_hold(&line) || r == { let mut same = r.clone(); same.step(v); same }, "read past: {line}");
            r.step(v);
        }
        r
    }

    #[test]
    fn a_refusal_it_goes_on_after_is_counted_and_only_one_that_ends_the_turn_flags() {
        // Two lines of one reply are one refusal; the switch after its retry is over a second.
        let r = after(&[stopped("m1"), stopped("m1"), retry()]);
        assert_eq!((r.times, r.switched_to.as_deref()), (1, None));
        let r = after(&[stopped("m1"), retry(), switched()]);
        assert_eq!((r.times, r.switched_to.as_deref()), (2, Some("claude-opus-4-8")));
        // Switched at once, with no retry between, it's the one refusal.
        assert_eq!(after(&[stopped("m1"), switched()]).times, 1);
        assert_eq!(after(&[stopped("m1"), retry(), stopped("m2"), over()]).times, 2);

        assert!(ended(&over()));
        for v in [stopped("m1"), retry(), switched()] {
            assert!(!ended(&v), "{v}");
        }
        for api_error in ["dlp_request_denied", "safety_monitor_blocked"] {
            assert!(ended(&json!({ "type": "assistant", "apiError": api_error, "message": { "content": [] } })));
        }
        for other in [
            json!({ "type": "assistant", "isSidechain": true, "isApiErrorMessage": true, "message": { "stop_reason": "refusal" } }),
            json!({ "type": "user", "message": { "stop_reason": "refusal" } }),
            json!({ "type": "assistant", "message": { "stop_reason": "end_turn", "content": [{ "type": "text", "text": "The safeguards flagged this session." }] } }),
            json!({ "type": "assistant", "isApiErrorMessage": true, "error": "rate_limit" }),
        ] {
            assert!(!refused(&other) && !ended(&other), "{other}");
        }
    }

    /// 2.1.281 marked the message only by its words, and a prompt of yours that quotes them isn't
    /// one.
    #[test]
    fn being_told_to_go_on_is_known_by_its_mark_or_its_words() {
        let mut v = retry();
        v.as_object_mut().unwrap().remove("refusalRetry");
        assert!(retry_words(&v).is_some_and(|w| w.starts_with(RETRY)));
        v.as_object_mut().unwrap().remove("isMeta");
        assert_eq!(retry_words(&v), None);
    }

    #[test]
    fn what_ended_the_turn_is_said_whole_without_claude_codes_prefix() {
        let said = blocked_of(&over()).unwrap();
        assert_eq!(said.said, "Opus 5.6 can't help with this. Start a new session to continue.\n\nLearn more: https://www.anthropic.com/legal/aup");
        assert_eq!(said.at, parse_rfc3339_ms("2026-12-20T10:00:06.000Z").unwrap());
        // With no words in the error, the classifier's own.
        let mut bare = over();
        bare["message"]["content"] = json!([]);
        bare["message"]["stop_details"] = json!({ "explanation": "Cyber safeguards flagged this message." });
        assert_eq!(blocked_of(&bare).unwrap().said, "Cyber safeguards flagged this message.");
        for goes_on in [stopped("m1"), retry(), switched()] {
            assert_eq!(blocked_of(&goes_on), None, "{goes_on}");
        }
    }
}
