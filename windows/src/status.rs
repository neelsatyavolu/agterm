//! A tab's agent status from a few signals, a smaller version of the Mac's `StatusRules`
//! (Sources/AgTermCore/Status.swift): needs you when a choice is on screen, working while the agent
//! keeps printing (not just echoing your typing), idle otherwise, and done once it went quiet
//! while you were in another tab.

use crate::wire::Status;
use std::time::{Duration, Instant};

/// Output this recent counts as work.
pub const OUTPUT_WINDOW: Duration = Duration::from_secs(3);
/// Output this soon after a keystroke or resize is echo or a redraw, not work.
pub const ECHO_WINDOW: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, Default)]
pub struct Signals {
    pub last_output: Option<Instant>,
    pub last_input: Option<Instant>,
    pub last_resize: Option<Instant>,
    /// Last time the tab was judged to be working.
    pub last_working: Option<Instant>,
    /// Last time the tab was on screen.
    pub last_seen: Option<Instant>,
    pub focused: bool,
    /// A choice is on screen, or the agent says it's waiting for you.
    pub needs_answer: bool,
    /// The agent's own word (Claude Code's session file, or its report to the terminal), when it has one.
    pub agent_busy: Option<bool>,
}

fn within(t: Option<Instant>, now: Instant, window: Duration) -> bool {
    t.is_some_and(|t| now.saturating_duration_since(t) < window)
}

pub fn is_working(s: &Signals, now: Instant) -> bool {
    if s.needs_answer {
        return false;
    }
    if let Some(busy) = s.agent_busy {
        return busy;
    }
    let Some(out) = s.last_output.filter(|_| within(s.last_output, now, OUTPUT_WINDOW)) else { return false };
    let echo = |t: Option<Instant>| t.is_some_and(|t| out >= t && out.duration_since(t) < ECHO_WINDOW);
    // Output only right after your keystrokes or a resize is echo or a redraw.
    if echo(s.last_input) || echo(s.last_resize) {
        return within(s.last_working, now, OUTPUT_WINDOW);
    }
    true
}

pub fn status(s: &Signals, now: Instant) -> Status {
    if s.needs_answer {
        return Status::NeedsYou;
    }
    if is_working(s, now) {
        return Status::Working;
    }
    let after_seen = match (s.last_working, s.last_seen) {
        (Some(w), Some(seen)) => w > seen,
        (Some(_), None) => true,
        _ => false,
    };
    if !s.focused && after_seen {
        return Status::Done;
    }
    Status::Idle
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_beats_everything() {
        let now = Instant::now();
        let s = Signals { needs_answer: true, last_output: Some(now), ..Default::default() };
        assert_eq!(status(&s, now), Status::NeedsYou);
    }

    #[test]
    fn recent_output_is_work_but_echo_is_not() {
        let t0 = Instant::now();
        let now = t0 + Duration::from_secs(1);
        let working = Signals { last_output: Some(t0), last_input: Some(t0 - Duration::from_secs(5)), ..Default::default() };
        assert_eq!(status(&working, now), Status::Working);
        let echo = Signals { last_output: Some(t0), last_input: Some(t0 - Duration::from_millis(100)), ..Default::default() };
        assert_eq!(status(&echo, now), Status::Idle);
        let old = Signals { last_output: Some(t0), ..Default::default() };
        assert_eq!(status(&old, t0 + Duration::from_secs(10)), Status::Idle);
    }

    #[test]
    fn quiet_after_work_in_background_is_done() {
        let t0 = Instant::now();
        let s = Signals { last_working: Some(t0), last_seen: Some(t0 - Duration::from_secs(1)), ..Default::default() };
        assert_eq!(status(&s, t0 + Duration::from_secs(10)), Status::Done);
        let focused = Signals { focused: true, ..s };
        assert_eq!(status(&focused, t0 + Duration::from_secs(10)), Status::Idle);
    }

    #[test]
    fn agent_busy_flag_wins() {
        let now = Instant::now();
        assert_eq!(status(&Signals { agent_busy: Some(true), ..Default::default() }, now), Status::Working);
        let quiet = Signals { agent_busy: Some(false), last_output: Some(now), ..Default::default() };
        assert!(!is_working(&quiet, now));
    }
}
