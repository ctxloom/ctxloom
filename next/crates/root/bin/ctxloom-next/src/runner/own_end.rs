//! How the program of a worker at her terminal came to its end, as her command tells it: the exit code is the program's own, 128 and the
//! signal if it was stopped or killed, and one line of why it ended and how to resume, at every end but her own closing of the terminal.

use run_v2::domain::RunEvent;
use words_v2::domain::Ending;
use worker_cli::OwnEnd;

use super::run_life::Done;

/// What the run's end said of the program's exit: its code and the signal that ended it.
fn exit_of(done: &Done) -> (i32, i32) {
    done.events
        .iter()
        .find_map(|e| match e {
            RunEvent::RunEnded(ended) => Some((ended.code, ended.signal)),
            _ => None,
        })
        .unwrap_or_default()
}

fn clamp(code: i32) -> u8 {
    u8::try_from(code.clamp(0, 255)).unwrap_or(1)
}

/// `done`, the end of the run of `worker`, as her command says it.
pub fn end_of(worker: &str, done: &Done) -> OwnEnd {
    let resume = format!("resume it with: ctxloom worker resume {worker}");
    // Her own closing of the terminal ends the command with the hang-up, and says nothing: nobody reads it.
    if done.signalled == Some(libc::SIGHUP) {
        return OwnEnd {
            code: clamp(128 + libc::SIGHUP),
            said: String::new(),
        };
    }
    let (code, signal) = exit_of(done);
    let reasons = done.reasons.join("; ");
    let with = |text: &str| {
        if reasons.is_empty() {
            text.to_owned()
        } else {
            format!("{text} ({reasons})")
        }
    };
    if let Some(signal) = done.signalled {
        return OwnEnd {
            code: clamp(128 + signal),
            said: format!("{worker} was stopped by signal {signal}; {resume}"),
        };
    }
    match done.ending() {
        Some(Ending::Exited) => OwnEnd {
            code: clamp(code),
            said: format!("the program of {worker} ended with code {code}; {resume}"),
        },
        Some(Ending::Killed) => OwnEnd {
            code: clamp(128 + signal),
            said: format!("the program of {worker} was ended by signal {signal}; {resume}"),
        },
        Some(Ending::Stopped) => OwnEnd {
            code: clamp(128 + libc::SIGTERM),
            said: format!("{worker} was stopped; {resume}"),
        },
        Some(Ending::Cleared) => OwnEnd {
            code: 0,
            said: format!("{worker} was cleared; the next resume starts empty: {resume}"),
        },
        Some(Ending::CouldNotStart) => OwnEnd {
            code: 1,
            said: format!(
                "{}; {resume}",
                with(&format!("the program of {worker} could not be started"))
            ),
        },
        Some(Ending::Limit) => OwnEnd {
            code: 1,
            said: format!("the program of {worker} reached its usage limit; {resume}"),
        },
        Some(other) => OwnEnd {
            code: 1,
            said: format!("{worker} ended ({other:?}); {resume}"),
        },
        None => OwnEnd {
            code: 1,
            said: format!("{}; {resume}", with(&format!("{worker} ended"))),
        },
    }
}
