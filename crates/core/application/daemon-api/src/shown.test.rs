//! What `session show` says of a session's latest run (step 9).

use daemon_board::{EndedTurn, Interruption, RunFold, TurnFailure};
use daemon_proto::v1;
use runs::{EndCause, Grant, TurnFailureClass};

use super::{
    failure_of, failure_over, grant_of, interruption_of, killed_of, last_words_of, refused_start_of,
};

fn run() -> RunFold {
    RunFold::default()
}

/// The grant journaled at the run's enqueue is the session's, its names and
/// its document; a run that journaled none has none.
#[test]
fn the_grant_is_the_runs_journaled_one() {
    let mut fold = run();
    assert_eq!(grant_of(&fold), None);
    fold.state.grant = Some(Grant {
        mcp_servers: vec!["ctxloom".to_string(), "fix-tools".to_string()],
        permissions: r#"{"defaultMode":"plan"}"#.to_string(),
        footprint: None,
        ..Default::default()
    });
    assert_eq!(
        grant_of(&fold),
        Some(daemon_proto::v1::SessionGrant {
            mcp_servers: vec!["ctxloom".to_string(), "fix-tools".to_string()],
            permissions: r#"{"defaultMode":"plan"}"#.to_string(),
            withheld_servers: Vec::new(),
        })
    );
}

/// The servers the run's launch left out, and the variable each read, are the session's grant's too.
#[test]
fn the_grant_carries_the_servers_the_launch_left_out() {
    let mut fold = run();
    fold.state.grant = Some(Grant {
        withheld_servers: vec![runs::WithheldServer {
            server: "docs".to_string(),
            variable: "ANTHROPIC_AUTH_TOKEN".to_string(),
        }],
        ..Default::default()
    });
    let shown = grant_of(&fold).expect("a grant");
    assert_eq!(
        shown.withheld_servers,
        [daemon_proto::v1::SessionWithheldServer {
            server: "docs".to_string(),
            variable: "ANTHROPIC_AUTH_TOKEN".to_string(),
        }]
    );
}

/// A turn that ran into its rate limit is said by its class, its engine's
/// words and the notice that says nothing tries it again and how to resume.
#[test]
fn a_rate_limited_turn_is_said_with_how_to_resume_it() {
    let mut fold = run();
    assert_eq!(failure_of("brisk-copper-moth", true, &fold), None);
    fold.last_failure = Some(TurnFailure {
        class: TurnFailureClass::RateLimited,
        detail: "429 rate_limit_error".to_string(),
    });
    let failure = failure_of("brisk-copper-moth", true, &fold).expect("a failure");
    assert_eq!(failure.kind, "rate-limited");
    assert_eq!(failure.detail, "429 rate_limit_error");
    let notice = failure.notice.expect("its notice");
    assert_eq!(notice.code, "daemon-api-turn-rate-limited");
    // Its code and args, not words: the catalog says it where it is read.
    assert_eq!(
        notice.text,
        "daemon-api-turn-rate-limited harp=brisk-copper-moth"
    );
    assert_eq!(
        notice.args,
        [v1::NeedArg {
            name: "harp".to_string(),
            value: "brisk-copper-moth".to_string()
        }]
    );
}

/// Each turn class has a word of its own.
#[test]
fn each_turn_class_is_its_word() {
    for (class, kind) in [
        (TurnFailureClass::CredentialRefused, "credential-refused"),
        (TurnFailureClass::EngineError, "engine-error"),
        (TurnFailureClass::Interrupted, "interrupted"),
        (TurnFailureClass::RunnerLost, "runner-lost"),
    ] {
        let mut fold = run();
        fold.last_failure = Some(TurnFailure {
            class,
            detail: String::new(),
        });
        let failure = failure_of("kid", true, &fold).expect("a failure");
        assert_eq!(failure.kind, kind);
        assert_eq!(
            failure.notice.expect("a notice").code,
            format!("daemon-api-turn-{kind}")
        );
    }
}

/// A run that never started is launch-failed, said in its launcher's words,
/// a child's as the child's engine; it outranks a turn's failure.
#[test]
fn a_run_that_never_started_is_launch_failed_in_its_launchers_words() {
    let mut fold = run();
    fold.state.ended = Some(EndCause::LaunchFailed);
    fold.end_detail = "claude: program not found".to_string();
    fold.end_code = "run-ports-child-not-started".to_string();
    fold.end_args = vec![
        ("program".to_string(), "/x/claude".to_string()),
        ("ext_err_txt".to_string(), "No such file".to_string()),
    ];
    fold.last_failure = Some(TurnFailure {
        class: TurnFailureClass::EngineError,
        detail: String::new(),
    });
    let failure = failure_of("kid", true, &fold).expect("a failure");
    assert_eq!(failure.kind, "launch-failed");
    assert_eq!(failure.detail, "claude: program not found");
    let notice = failure.notice.expect("its notice");
    assert_eq!(notice.code, "daemon-api-run-launch-failed-child");
    assert_eq!(
        notice.text,
        "daemon-api-run-launch-failed-child cause=run-ports-child-not-started cause.program=/x/claude cause.ext_err_txt=\"No such file\""
    );
    let primary = failure_of("amber-quiet-heron", false, &fold).expect("a failure");
    assert_eq!(
        primary.notice.expect("its notice").code,
        "daemon-api-run-launch-failed"
    );
}

/// A run that ended otherwise, with no failed turn, says no failure.
#[test]
fn a_run_that_ended_well_says_none() {
    let mut fold = run();
    fold.state.ended = Some(EndCause::RunnerExit);
    assert_eq!(failure_of("kid", true, &fold), None);
}

fn cut_turn(by: Option<(&str, &str)>, cause: &str) -> RunFold {
    let mut fold = run();
    fold.ended_turns.push(EndedTurn {
        turn: 1,
        message_ids: vec!["m1".to_string()],
        failed: false,
        interruption: Some(Interruption {
            by: by.map(|(project, session)| (project.to_string(), session.to_string())),
            cause: cause.to_string(),
            output: "STOP what you are doing".to_string(),
        }),
    });
    fold
}

/// The one line an agent reads of a cut turn: who and why. The engine's output
/// is there only when a person asked for the detail.
#[test]
fn an_interrupted_turn_is_said_by_whom_and_why_and_its_output_only_on_request() {
    let user = cut_turn(None, "interrupted");
    let said = interruption_of(&user, false, |_| None).expect("an interruption");
    assert_eq!(
        (said.by.as_str(), said.cause.as_str(), said.output.as_str()),
        ("the user", "interrupted", "")
    );
    let detailed = interruption_of(&user, true, |_| None).expect("an interruption");
    assert_eq!(detailed.output, "STOP what you are doing");
}

/// A session that interrupted is named by its harp, else by its id.
#[test]
fn an_interrupting_session_is_named_by_its_harp() {
    let by_session = cut_turn(Some(("p", "s-1")), "interrupted");
    let named = interruption_of(&by_session, false, |s| {
        (s == "s-1").then(|| "kind-owl".to_string())
    })
    .unwrap();
    assert_eq!(named.by, "kind-owl");
    let unknown = interruption_of(&by_session, false, |_| None).unwrap();
    assert_eq!(unknown.by, "s-1");
}

/// Only the last turn's end is said: a later turn that ended any other way
/// clears it, and a run with no ended turn has none.
#[test]
fn only_the_last_turns_interruption_is_said() {
    assert_eq!(interruption_of(&run(), false, |_| None), None);
    let mut fold = cut_turn(None, "interrupted");
    fold.ended_turns.push(EndedTurn {
        turn: 3,
        message_ids: vec!["m2".to_string()],
        failed: false,
        interruption: None,
    });
    assert_eq!(interruption_of(&fold, false, |_| None), None);
}

/// A child whose start was refused had no run to fail: its incarnation's end
/// keeps the refusal, and the row says it as a launch that failed, with the
/// refusal's own code and args under it.
#[test]
fn a_refused_start_is_the_childs_failure_with_the_refusals_code_and_args() {
    let end = sessions::IncarnationEnded {
        incarnation: 1,
        cause: "launch-failed".to_string(),
        failure: Some(sessions::CodedNotice {
            code: "runs-untrusted-project-settings".to_string(),
            args: vec![sessions::CodedNoticeArg {
                name: "paths".to_string(),
                text: "engines.claude-code.command".to_string(),
            }],
        }),
        ..Default::default()
    };
    let failure = refused_start_of(true, &end).expect("a failure");
    assert_eq!(failure.kind, "launch-failed");
    let notice = failure.notice.expect("its notice");
    assert_eq!(notice.code, "daemon-api-run-launch-failed-child");
    assert_eq!(
        notice.args,
        [
            v1::NeedArg {
                name: "cause".to_string(),
                value: "runs-untrusted-project-settings".to_string()
            },
            v1::NeedArg {
                name: "cause.paths".to_string(),
                value: "engines.claude-code.command".to_string()
            }
        ]
    );
    // An end that was no refused start says nothing.
    let exited = sessions::IncarnationEnded {
        cause: "runner-exit".to_string(),
        ..Default::default()
    };
    assert_eq!(refused_start_of(true, &exited), None);
}

/// R-run-end-signal: a child whose engine a signal killed shows a failure,
/// saying the signal; an end that was not a kill shows none.
#[test]
fn an_engine_killed_by_a_signal_is_a_failure() {
    let end = |cause: &str| sessions::IncarnationEnded {
        incarnation: 1,
        cause: cause.to_string(),
        notice_parent: true,
        harp: "kid".to_string(),
        owner: None,
        engine: String::new(),
        closed_by: None,
        close_cause: None,
        failure: None,
        requeued: Vec::new(),
    };
    let failure = killed_of(&end("engine-killed:9")).expect("a failure");
    assert_eq!(failure.kind, "engine-killed");
    let notice = failure.notice.expect("its notice");
    assert_eq!(notice.code, "run-control-engine-killed");
    assert_eq!(
        notice.args,
        [v1::NeedArg {
            name: "signal".to_string(),
            value: "9 (SIGKILL)".to_string()
        }]
    );
    assert_eq!(killed_of(&end("runner-exit")), None);
}

/// D6: the last words of an engine that crashed idle (the start of its stderr, on its run's end)
/// are a failure of their own kind, said only for a run that ended by its engine's exit.
#[test]
fn an_engines_last_words_are_a_failure_only_of_a_run_it_ended() {
    let mut fold = run();
    fold.end_detail = "boom: out of memory".to_string();
    assert_eq!(last_words_of(&fold), None, "the run did not end");
    fold.state.ended = Some(EndCause::RunnerExit);
    let failure = last_words_of(&fold).expect("its last words");
    assert_eq!(failure.kind, "engine-exited");
    assert_eq!(failure.detail, "boom: out of memory");
    assert_eq!(failure.notice, None, "no words to a model or a notice");
    fold.end_detail.clear();
    assert_eq!(last_words_of(&fold), None, "it said nothing");
    fold.end_detail = "x".to_string();
    fold.state.ended = Some(EndCause::RunnerLoss);
    assert_eq!(last_words_of(&fold), None, "a lost run has no last words");
}

/// An open run of its own mode.
fn open_run(started: bool) -> RunFold {
    let mut fold = run();
    fold.state.mode = Some(runs::RunMode::Structured);
    if started {
        fold.state.runner_started = Some(Default::default());
    }
    fold
}

/// A run whose launch failed.
fn launch_failed_run() -> RunFold {
    let mut fold = open_run(false);
    fold.state.ended = Some(EndCause::LaunchFailed);
    fold.end_detail = "program not found".to_string();
    fold
}

/// The incarnation end of `cause`.
fn end_of_cause(incarnation: u32, cause: &str) -> sessions::IncarnationEnded {
    sessions::IncarnationEnded {
        incarnation,
        cause: cause.to_string(),
        notice_parent: true,
        harp: "kid".to_string(),
        owner: None,
        engine: String::new(),
        closed_by: None,
        close_cause: None,
        failure: None,
        requeued: Vec::new(),
    }
}

/// R4: a child retried while its mail waits shows the last failed attempt's reason although a new
/// attempt is open (not started) or owed (no run yet); one that did start clears it.
#[test]
fn a_retrying_child_shows_the_last_failed_attempts_reason_until_one_starts() {
    let failed = launch_failed_run();
    let in_flight = open_run(false);
    let kind = |attempts: Vec<(Option<&RunFold>, Option<&sessions::IncarnationEnded>)>| {
        failure_over(("kid", true, false), attempts.into_iter()).map(|failure| failure.kind)
    };
    let launch = Some("launch-failed".to_string());
    assert_eq!(
        kind(vec![(Some(&in_flight), None), (Some(&failed), None)]),
        launch
    );
    assert_eq!(
        kind(vec![(None, None), (Some(&failed), None)]),
        launch,
        "owed, no run yet"
    );
    assert_eq!(
        kind(vec![(Some(&open_run(true)), None), (Some(&failed), None)]),
        None,
        "an attempt that started clears it"
    );
    let mut clean = open_run(true);
    clean.state.ended = Some(EndCause::RunnerExit);
    assert_eq!(
        kind(vec![(Some(&clean), None), (Some(&failed), None)]),
        None
    );
}

/// R5: a kill stays `engine-killed` with its notice and the approved words; under detail the
/// engine's last words are its detail, and without it there are none.
#[test]
fn a_killed_engines_last_words_ride_on_its_kill_not_in_its_place() {
    let mut killed = open_run(true);
    killed.state.ended = Some(EndCause::RunnerExit);
    killed.end_detail = "out of memory".to_string();
    let end = end_of_cause(1, "engine-killed:9");
    let shown = |detail: bool| {
        failure_over(
            ("kid", true, detail),
            vec![(Some(&killed), Some(&end))].into_iter(),
        )
        .expect("a failure")
    };
    let asked = shown(true);
    assert_eq!(asked.kind, "engine-killed");
    assert_eq!(asked.detail, "out of memory");
    assert_eq!(
        asked.notice.expect("its notice").code,
        "run-control-engine-killed"
    );
    assert_eq!(shown(false).detail, "");
}
