//! What `session show` says of a session's latest run (step 9, owner ruling
//! 2026-11-17): what the run was launched with, as its enqueue journaled it,
//! and how it failed, its last turn's class or a start that failed, in a
//! notice's words. Pure: the board's run fold in, the resource's fields out.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic, Report};
use daemon_board::RunFold;
use daemon_proto::v1;
use runs::TurnFailureClass;

/// What the run was launched with; none for a run that journaled no grant.
pub(crate) fn grant_of(run: &RunFold) -> Option<v1::SessionGrant> {
    run.state.grant.as_ref().map(|grant| v1::SessionGrant {
        mcp_servers: grant.mcp_servers.clone(),
        permissions: grant.permissions.clone(),
        withheld_servers: grant
            .withheld_servers
            .iter()
            .map(|w| v1::SessionWithheldServer {
                server: w.server.clone(),
                variable: w.variable.clone(),
            })
            .collect(),
    })
}

/// How a session's latest run failed, as the notice says it: each a code of
/// the crate's catalog and its args, never words.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Failed {
    /// A start of a child's engine that failed; why, as the run's end
    /// recorded its diagnostic.
    LaunchChild { cause: Report },
    /// A start of the session's engine that failed; why.
    Launch { cause: Report },
    /// A start that failed in a run recorded before its end carried a
    /// diagnostic: the words it was recorded with.
    LaunchUnrecorded { detail: String },
    /// A turn that ran into its engine's rate limit.
    RateLimited { harp: String },
    /// A turn whose credential the engine refused.
    CredentialRefused,
    /// A turn the engine failed.
    EngineError,
    /// A turn that was interrupted.
    Interrupted,
    /// A turn whose host was lost.
    RunnerLost,
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for Failed {
    fn code(&self) -> &str {
        match self {
            Failed::LaunchChild { .. } => code!("run-launch-failed-child"),
            Failed::Launch { .. } => code!("run-launch-failed"),
            Failed::LaunchUnrecorded { .. } => code!("run-launch-unrecorded"),
            Failed::RateLimited { .. } => code!("turn-rate-limited"),
            Failed::CredentialRefused => code!("turn-credential-refused"),
            Failed::EngineError => code!("turn-engine-error"),
            Failed::Interrupted => code!("turn-interrupted"),
            Failed::RunnerLost => code!("turn-runner-lost"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Failed::LaunchChild { cause } | Failed::Launch { cause } => {
                vec![("cause", Arg::nested(cause))]
            }
            Failed::LaunchUnrecorded { detail } => vec![("detail", detail.as_str().into())],
            Failed::RateLimited { harp } => vec![("harp", harp.as_str().into())],
            Failed::CredentialRefused
            | Failed::EngineError
            | Failed::Interrupted
            | Failed::RunnerLost => Vec::new(),
        }
    }
}

/// One value of every failure here, for the crate's catalog test.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(Failed::LaunchChild {
            cause: Report::new("run-ports-child-not-started").arg("program", "claude"),
        }),
        Box::new(Failed::Launch {
            cause: Report::new("run-ports-child-not-started").arg("program", "claude"),
        }),
        Box::new(Failed::LaunchUnrecorded {
            detail: "claude: program not found".to_string(),
        }),
        Box::new(Failed::RateLimited {
            harp: "brisk-copper-moth".to_string(),
        }),
        Box::new(Failed::CredentialRefused),
        Box::new(Failed::EngineError),
        Box::new(Failed::Interrupted),
        Box::new(Failed::RunnerLost),
    ]
}

/// `said` as the API says a notice: its code, its flattened args and its
/// display (the code and args; the catalog says the words where it is read).
fn notice(said: &Failed) -> v1::Notice {
    v1::Notice {
        code: said.code().to_string(),
        args: run_control::client::flat_args(said),
        text: said.to_string(),
    }
}

/// How a start that was refused failed, when it had no run to record it: the
/// incarnation's end keeps the refusal (its code and args), and says it as
/// the run of a launch that failed would. None for an end that was not a
/// refused start.
pub(crate) fn refused_start_of(
    child: bool,
    end: &sessions::IncarnationEnded,
) -> Option<v1::SessionFailure> {
    let refusal = end
        .failure
        .as_ref()
        .filter(|_| end.cause == "launch-failed")?;
    let cause = daemon_ports::report_of_pairs(&refusal.code, &refusal.pairs());
    let said = match child {
        true => Failed::LaunchChild { cause },
        false => Failed::Launch { cause },
    };
    Some(v1::SessionFailure {
        kind: "launch-failed".to_string(),
        detail: String::new(),
        notice: Some(notice(&said)),
    })
}

/// The last words of an engine that exited on its own and ended its run: the start of its stderr
/// as its run's end kept it. Shown only where a person asks for one session's detail (never in
/// a notice to a model); none for a run that did not end by its engine's exit or whose engine said
/// nothing.
fn last_words_of(run: &RunFold) -> Option<v1::SessionFailure> {
    (run.state.ended == Some(runs::EndCause::RunnerExit) && !run.end_detail.is_empty()).then(|| {
        v1::SessionFailure {
            kind: "engine-exited".to_string(),
            detail: run.end_detail.clone(),
            notice: None,
        }
    })
}

/// How a child's engine ended when a signal killed it and no stop was asked
/// for (the end's cause names the signal): a failure of its own kind. None for
/// any other end.
pub(crate) fn killed_of(end: &sessions::IncarnationEnded) -> Option<v1::SessionFailure> {
    let signal = sessions::killed_by(&end.cause)?;
    let said = run_control::RunControlError::EngineKilled { signal };
    Some(v1::SessionFailure {
        kind: "engine-killed".to_string(),
        detail: String::new(),
        notice: Some(v1::Notice {
            code: said.code().to_string(),
            args: run_control::client::flat_args(&said),
            text: said.to_string(),
        }),
    })
}

/// What `session show` says failed, looking back over the child's attempts, newest first (each its
/// run, when it has one, and the end its incarnation recorded, when it has one): the reason the
/// last attempt that failed gave, though a new attempt is open or owed (a child retried while
/// its mail waits); a later attempt that did start clears it (R4). A kill stays `engine-killed`
/// with its notice, and the engine's last words, which only `detail` asks for, are its detail
/// (R5).
pub(crate) fn failure_over<'a>(
    (harp, child, detail): (&str, bool, bool),
    attempts: impl Iterator<Item = (Option<&'a RunFold>, Option<&'a sessions::IncarnationEnded>)>,
) -> Option<v1::SessionFailure> {
    for (run, end) in attempts {
        let Some(run) = run else {
            // Owed, or refused before it had a run.
            if let Some(failure) =
                end.and_then(|end| refused_start_of(child, end).or_else(|| killed_of(end)))
            {
                return Some(failure);
            }
            continue;
        };
        if let Some(failure) = failure_of(harp, child, run) {
            return Some(failure);
        }
        match (run.live(), run.state.ended) {
            // Open and not started yet: an attempt in flight, whose failure is the last's.
            (true, _) if run.state.runner_started.is_none() => continue,
            // Started and going on: nothing failed.
            (true, _) => return None,
            // Never enqueued (a stop got there first).
            (false, None) => continue,
            (false, Some(_)) => {
                let killed = end.and_then(killed_of).map(|mut killed| {
                    if detail {
                        killed.detail.clone_from(&run.end_detail);
                    }
                    killed
                });
                return killed
                    .or_else(|| detail.then(|| last_words_of(run)).flatten())
                    .or_else(|| end.and_then(|end| refused_start_of(child, end)));
            }
        }
    }
    None
}

/// How the run failed, for the session `harp` (a child's words when it has
/// an owner): a start that failed, else its last turn's failure; none when
/// neither did.
pub(crate) fn failure_of(harp: &str, child: bool, run: &RunFold) -> Option<v1::SessionFailure> {
    if run.state.ended == Some(runs::EndCause::LaunchFailed) {
        let detail = run.end_detail.clone();
        let said = if run.end_code.is_empty() {
            Failed::LaunchUnrecorded {
                detail: detail.clone(),
            }
        } else {
            let pairs: Vec<(&str, &str)> = run
                .end_args
                .iter()
                .map(|(n, v)| (n.as_str(), v.as_str()))
                .collect();
            let cause = daemon_ports::report_of_pairs(&run.end_code, &pairs);
            match child {
                true => Failed::LaunchChild { cause },
                false => Failed::Launch { cause },
            }
        };
        return Some(v1::SessionFailure {
            kind: "launch-failed".to_string(),
            detail,
            notice: Some(notice(&said)),
        });
    }
    let failed = run.last_failure.as_ref()?;
    let (kind, said) = match failed.class {
        TurnFailureClass::RateLimited => (
            "rate-limited",
            Failed::RateLimited {
                harp: harp.to_string(),
            },
        ),
        TurnFailureClass::CredentialRefused => ("credential-refused", Failed::CredentialRefused),
        TurnFailureClass::EngineError => ("engine-error", Failed::EngineError),
        TurnFailureClass::Interrupted => ("interrupted", Failed::Interrupted),
        TurnFailureClass::RunnerLost => ("runner-lost", Failed::RunnerLost),
    };
    Some(v1::SessionFailure {
        kind: kind.to_string(),
        detail: failed.detail.clone(),
        notice: Some(notice(&said)),
    })
}

/// How the run's last turn ended when it was cut on purpose: who and why, in
/// one line. The engine's output rides only when `detail` asks for it (a
/// person's request, never an agent's). `harp_of` names a session by its id.
pub(crate) fn interruption_of(
    run: &RunFold,
    detail: bool,
    harp_of: impl Fn(&str) -> Option<String>,
) -> Option<v1::SessionInterruption> {
    let cut = run.ended_turns.last()?.interruption.as_ref()?;
    let by = match &cut.by {
        None => "the user".to_string(),
        Some((_, session)) => harp_of(session).unwrap_or_else(|| session.clone()),
    };
    Some(v1::SessionInterruption {
        by,
        cause: cut.cause.clone(),
        output: if detail {
            cut.output.clone()
        } else {
            String::new()
        },
    })
}

#[cfg(test)]
#[path = "shown.test.rs"]
mod tests;
