//! How a one-off request ended, as its own process says it: from the run's events and what ended the process. The words and the
//! exit code are the command's (`worker-cli`); this only reads the record.

use std::time::{Duration, UNIX_EPOCH};

use run::domain::{RunEvent, RunOver};
use runner_app::LIMIT_UNTIL;
use words::domain::{Ending, TurnEnd};
use worker_cli::{OneOffEnd, OneOffHow};

use super::life::Ended;

fn answered(events: &[RunEvent]) -> Option<String> {
    events.iter().rev().find_map(|e| match e {
        RunEvent::TurnEnded(t) if t.how == TurnEnd::Answered => Some(t.text.clone()),
        _ => None,
    })
}

/// The moment in `limit-until:N ...` at the head of the detail of a run's end by a usage limit.
fn lifts_at(over: &RunOver) -> Option<std::time::SystemTime> {
    let rest = over.detail.strip_prefix(LIMIT_UNTIL)?;
    let seconds: u64 = rest.split(' ').next()?.parse().ok()?;
    Some(UNIX_EPOCH + Duration::from_secs(seconds))
}

/// What the run's end says, for a request that ended without an answer.
fn why(over: &RunOver, events: &[RunEvent]) -> String {
    let failed = events.iter().rev().find_map(|e| match e {
        RunEvent::TurnEnded(t) if t.how == TurnEnd::Failed => Some(t.text.clone()),
        _ => None,
    });
    if let Some(text) = failed {
        return format!("its agent's turn failed: {text}");
    }
    match over.ending {
        Ending::CouldNotStart => format!("its agent could not be started: {}", over.detail),
        Ending::Killed => format!("its agent was ended by signal {}", over.signal),
        Ending::Exited => format!("its agent ended with code {} before it answered", over.code),
        Ending::Upgrade => {
            "it was ended because ctxloom was upgraded while it ran, and the new version cannot talk to this one".to_owned()
        }
        Ending::RecordDamaged => format!("its run record cannot be opened: {}", over.detail),
        Ending::OldAgentRuns => format!("an earlier agent still runs: {}", over.detail),
        _ => "its agent ended before it answered".to_owned(),
    }
}

/// `ended` as the command says it.
pub fn end_of(run: &str, ended: &Ended) -> OneOffEnd {
    let answer = answered(&ended.events).unwrap_or_default();
    let how = if let Some(signal) = ended.signalled {
        OneOffHow::Signalled { signal }
    } else if let Some(call) = &ended.unanswered {
        let asked = ended.events.iter().find_map(|e| match e {
            RunEvent::PermissionAsked(a) if &a.call == call => Some(a),
            _ => None,
        });
        OneOffHow::UnansweredAsk {
            tool: asked.map(|a| a.tool.clone()).unwrap_or_default(),
            input: asked
                .map(|a| String::from_utf8_lossy(&a.input).into_owned())
                .unwrap_or_default(),
        }
    } else if ended.over.ending == Ending::Limit {
        OneOffHow::UsageLimit {
            lifts_at: lifts_at(&ended.over),
        }
    } else if !answer.is_empty()
        || ended
            .events
            .iter()
            .any(|e| matches!(e, RunEvent::TurnEnded(t) if t.how == TurnEnd::Answered))
    {
        OneOffHow::Answered
    } else {
        OneOffHow::Failed {
            why: why(&ended.over, &ended.events),
        }
    };
    OneOffEnd {
        run: run.to_owned(),
        how,
        answer,
    }
}

#[cfg(test)]
#[path = "one_off.test.rs"]
mod tests;
