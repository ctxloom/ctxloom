//! How a one-off request ended, as the person is told it: from what its run recorded (`Done`) and what only this process knows (a signal,
//! a refusal, what the program said). The words and the exit code are the command's (`worker-cli`); this only reads the record.

use std::time::{Duration, UNIX_EPOCH};

use run_v2::domain::RunEvent;
use words_v2::domain::Ending;
use worker_cli::{OneOffEnd, OneOffHow, StartRefusal};

use super::run_life::Done;

/// The code and the signal of the run's end.
fn exit_of(done: &Done) -> (i32, i32) {
    done.events
        .iter()
        .find_map(|e| match e {
            RunEvent::RunEnded(ended) => Some((ended.code, ended.signal)),
            _ => None,
        })
        .unwrap_or_default()
}

/// Why the request ended without an answer.
fn why(done: &Done) -> String {
    if let Some(text) = done.failed() {
        return format!("its agent's turn failed: {text}");
    }
    let said = done.reasons.join("; ");
    let (code, signal) = exit_of(done);
    match done.ending() {
        Some(Ending::CouldNotStart) => format!("its agent could not be started: {said}"),
        Some(Ending::Killed) => format!("its agent was ended by signal {signal}"),
        // What the program said as it went is told beside the code: an agent in a container that the runtime ended for want of memory says so.
        Some(Ending::Exited) if said.is_empty() => {
            format!("its agent ended with code {code} before it answered")
        }
        Some(Ending::Exited) => {
            format!("its agent ended with code {code} before it answered: {said}")
        }
        Some(Ending::Upgrade) => {
            "it was ended because ctxloom was upgraded while it ran, and the new version cannot talk to this one".to_owned()
        }
        Some(Ending::ServerDiffers) => {
            "a server of its role is not the one that was judged, so its agent was not started".to_owned()
        }
        Some(Ending::RunnerLost) => "its runner was lost before it answered".to_owned(),
        Some(Ending::Stopped) => "it was stopped before its agent answered".to_owned(),
        _ if said.is_empty() => "its agent ended before it answered".to_owned(),
        _ => format!("its agent ended before it answered: {said}"),
    }
}

/// `done` as the command says it.
pub fn end_of(run: &str, done: &Done) -> OneOffEnd {
    let answer = done.answer();
    let how = if let Some(signal) = done.signalled {
        OneOffHow::Signalled { signal }
    } else if let Some(refused) = &done.refused {
        OneOffHow::Refused(StartRefusal {
            why: refused.why.clone(),
            detail: refused.detail.clone(),
            advice: refused.advice.clone(),
        })
    } else if done.ending() == Some(Ending::AskUnanswered) {
        let asked = done.unanswered();
        OneOffHow::UnansweredAsk {
            call: asked.as_ref().map(|a| a.call.clone()).unwrap_or_default(),
            tool: asked.as_ref().map(|a| a.tool.clone()).unwrap_or_default(),
            input: asked.map(|a| a.input).unwrap_or_default(),
        }
    } else if done.ending() == Some(Ending::Limit) {
        OneOffHow::UsageLimit {
            lifts_at: done.limit_until().map(|at| {
                UNIX_EPOCH + Duration::from_secs(u64::try_from(at.as_second()).unwrap_or_default())
            }),
        }
    } else if answer.is_some() {
        OneOffHow::Answered
    } else {
        OneOffHow::Failed { why: why(done) }
    };
    OneOffEnd {
        run: run.to_owned(),
        how,
        answer: answer.unwrap_or_default(),
    }
}

#[cfg(test)]
#[path = "one_off_end.test.rs"]
mod tests;
