//! The board's rules (the engine's board.rs and board/) that need nothing above them, which the
//! engine's board.rs re-exports so its callers write `board::rule` as before: a session's excerpt
//! while it waits on your answer (`asks_you`, of the excerpts in board/sessions.rs), and a hosted
//! (ACP) session's live state laid over its status (`apply_hosted_status`, `went_on_by_itself`, of
//! the overlays in board/overlays.rs). acp.rs lays them on the sessions it runs, and is to go below
//! the engine.

use crate::model::{Need, Session, Status};
use crate::util::one_line;

/// A session's excerpt while it waits on your answers to its questions: the first of them, as
/// the windows know it (`lanes.ts` reads the start).
pub fn asks_you(question: &str) -> String {
    format!("Asks you · {}", one_line(question, 160))
}

/// What a hosted (ACP) session reports about its current turn, for `apply_hosted_status`.
pub struct HostedStatus<'a> {
    pub permission: Option<(i64, &'a str)>,
    pub asks_aside: bool,
    pub running: bool,
    pub since: i64,
    pub tool: Option<&'a str>,
    pub cut_off_at: Option<i64>,
    pub not_cut_off_at: Option<i64>,
    pub cut_off_prompt_ms: i64,
    pub alive: bool,
    pub error: Option<&'a str>,
    pub seen_at: i64,
}

/// Whether a hosted session's records say its agent is taking a turn by itself (a background
/// command's notification woke it) after Codealong's last turn for it ended at `since`: working
/// or stalled, begun or written to since then, while its process lives. A lagging read of
/// Codealong's own turn has nothing after `since`. That turn's error is then behind the session,
/// and `acp.rs` drops it, so the session doesn't show it again once its own turn ends.
pub fn went_on_by_itself(s: &Session, alive: bool, since: i64) -> bool {
    alive && (s.status == Status::Working || s.stalled_since.is_some()) && s.status_since.unwrap_or(0).max(s.last_activity) > since
}

/// Whether a hosted turn's error is the lost connection its harness recorded, by its words. That
/// one reads as a finished turn that says so beside it, as it does in a session of a terminal,
/// rather than as an error for you or the session it helps: Codealong carries it on
/// (reconnect.rs). The record's words are cut to a line (`util::one_line`), so a long one is
/// matched up to where it was cut.
fn says_lost_connection(s: &Session, error: &str) -> bool {
    s.connection_lost.is_some() && s.api_error.as_ref().map(|a| a.said.trim_end_matches('…')).is_some_and(|said| !said.is_empty() && error.contains(said))
}

/// Lays a hosted ACP worker's live state (`acp.rs::overlay`) onto its session's status.
pub fn apply_hosted_status(s: &mut Session, h: HostedStatus<'_>) {
    // Clear a harness-inferred `s.cut_off` (e.g. open Codex rollout) only for a turn started at or
    // before the pause/cancel boundary (`turn_at <= at`), preserving any later turn's cut-off.
    let turn_at = s.turn_started_at.unwrap_or(s.last_prompt_at).max(s.last_prompt_at);
    let stale_cut = !s.live
        && h.cut_off_at.is_none()
        && h.not_cut_off_at.is_some_and(|at| turn_at <= at)
        && s.cut_off.take().is_some();
    if let Some((asked_at, label)) = h.permission {
        s.status = Status::Needs;
        s.status_since = Some(asked_at);
        s.excerpt = Some(label.to_string());
        s.stalled_since = None;
        s.asks = false;
    } else if s.status == Status::Needs && s.need() == Some(Need::Question) && h.asks_aside {
        s.stalled_since = None;
    } else if h.running {
        s.status = Status::Working;
        s.status_since = Some(h.since);
        s.stalled_since = None;
        s.asks = false;
        if let Some(t) = h.tool {
            s.excerpt = Some(format!("`{}`", t.replace('`', "")));
        }
    } else if h.cut_off_at.is_some_and(|at| !s.live && s.last_prompt_at <= at + h.cut_off_prompt_ms) {
        s.cut_off = Some(s.last_activity);
        s.status = if s.last_activity > h.seen_at { Status::Error } else { Status::Idle };
        s.status_since = Some(s.last_activity);
        s.stalled_since = None;
        s.asks = false;
    } else if went_on_by_itself(s, h.alive, h.since) {
        // Turn taken by the agent itself after Codealong's last turn ended; keep its status.
    } else if let Some(e) = h.error.filter(|e| !says_lost_connection(s, e)) {
        s.status = Status::Error;
        s.excerpt = Some(e.to_string());
    } else if (matches!(s.status, Status::Stopped | Status::Working | Status::Needs)
        || (stale_cut && s.status == Status::Error && s.limit.is_none() && s.api_error.is_none() && s.connection_lost.is_none() && s.signed_out.is_none()))
        && !s.waits_in_background()
    {
        let ended = h.since.max(s.last_activity);
        s.status = if ended > h.seen_at { Status::Unread } else { Status::Idle };
        s.status_since = Some(ended);
        s.stalled_since = None;
        // Preserve the harness's own `turn_open` observation while the session is live (whether
        // via ACP or a still-running harness process/registry) so an autonomous turn whose ACP
        // form was just drained or whose adapter exited keeps `wait_turn_stopped` waiting until
        // the harness records its interrupt.
        if !s.live {
            s.turn_open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_its_first_line_after_asks_you() {
        assert_eq!(asks_you("Keep settings?\n(extra)"), "Asks you · Keep settings?");
    }

    #[test]
    fn a_hosted_sessions_live_state_lays_over_its_status() {
        // Hosted status: permission -> Needs, running -> Working, ended after seen -> Unread, error -> Error.
        let mut h = crate::fixtures::session("h");
        h.last_activity = 500;
        apply_hosted_status(
            &mut h,
            HostedStatus { permission: Some((510, "Allow Read")), asks_aside: false, running: true, since: 500, tool: Some("Read"), cut_off_at: None, not_cut_off_at: None, cut_off_prompt_ms: 0, alive: true, error: None, seen_at: 400 },
        );
        assert_eq!(h.status, Status::Needs);
        assert_eq!(h.excerpt.as_deref(), Some("Allow Read"));
        apply_hosted_status(
            &mut h,
            HostedStatus { permission: None, asks_aside: false, running: true, since: 520, tool: Some("Bash"), cut_off_at: None, not_cut_off_at: None, cut_off_prompt_ms: 0, alive: true, error: None, seen_at: 400 },
        );
        assert_eq!(h.status, Status::Working);
        assert_eq!(h.excerpt.as_deref(), Some("`Bash`"));
        apply_hosted_status(
            &mut h,
            HostedStatus { permission: None, asks_aside: false, running: false, since: 530, tool: None, cut_off_at: None, not_cut_off_at: None, cut_off_prompt_ms: 0, alive: false, error: None, seen_at: 400 },
        );
        assert_eq!(h.status, Status::Unread);
        assert_eq!(h.status_since, Some(530));
        // Ended worker with an error over a Working session must land in Status::Error (not Unread/Idle).
        h.status = Status::Working;
        apply_hosted_status(
            &mut h,
            HostedStatus { permission: None, asks_aside: false, running: false, since: 540, tool: None, cut_off_at: None, not_cut_off_at: None, cut_off_prompt_ms: 0, alive: false, error: Some("Its agent stopped."), seen_at: 400 },
        );
        assert_eq!(h.status, Status::Error);
        assert_eq!(h.excerpt.as_deref(), Some("Its agent stopped."));
    }

    /// A turn a lost connection ended, which its harness recorded and its adapter reports too, is
    /// told of once and left to be carried on; any other error of the adapter's still shows.
    #[test]
    fn a_hosted_turn_a_lost_connection_ended_reads_as_finished() {
        let ended = |said: &str, error: &str| {
            let mut s = crate::fixtures::session("h");
            s.status = Status::Unread;
            s.connection_lost = Some(crate::model::ConnectionLost { at: 500, continues: false });
            s.api_error = Some(crate::model::ApiError { at: 500, said: said.into() });
            let h = HostedStatus { permission: None, asks_aside: false, running: false, since: 510, tool: None, cut_off_at: None, not_cut_off_at: None, cut_off_prompt_ms: 0, alive: true, error: Some(error), seen_at: 400 };
            apply_hosted_status(&mut s, h);
            s.status
        };
        let failed = "workspace routing discovery failed";
        assert_eq!(ended(failed, failed), Status::Unread);
        assert_eq!(ended(failed, "Internal error: workspace routing discovery failed"), Status::Unread);
        assert_eq!(ended(failed, "Its agent stopped."), Status::Error);
        let long = format!("error sending request for url ({})", "x".repeat(300));
        assert_eq!(ended(&crate::util::one_line(&long, 200), &long), Status::Unread, "the record's words cut short");
        assert_eq!(ended("", "Its agent stopped."), Status::Error, "a record with no words says nothing of the adapter's");
    }
}
