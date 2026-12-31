//! What the policy arms for what the session records: which alarm, for which moment, and when none.

use angzarr_embedded::v1::{EventRef, Sequence, Uuid};

use session::domain::Cause;
use words_v2::domain::{Ending, Kind, Launch, Opening, Place, Setup, StartWhy, Waits};

use super::*;

fn opening() -> Opening {
    Opening {
        name: "w.1".to_owned(),
        worker: "w".to_owned(),
        kind: Kind::Child,
        role: "worker".to_owned(),
        orchestrator: "o".to_owned(),
        orchestrator_in_container: false,
        project: "/work".to_owned(),
        directory: "/work/wt".to_owned(),
        own_directory: true,
        branch: "b".to_owned(),
    }
}

fn launch() -> Launch {
    Launch {
        run: String::new(),
        why: StartWhy::First,
        conversation: String::new(),
        owed: vec![],
        given_before: vec![],
        guidance: vec![],
        commands: vec![],
        skills: vec![],
        hooks: vec![],
        denied: vec![],
        servers: vec![],
        program: String::new(),
        model: String::new(),
        effort: String::new(),
        permissions: String::new(),
        resumes_cut_turn: false,
        program_titles: false,
        model_for_titles: false,
        place: Place::default(),
        waits: Waits::default(),
        missing: vec![],
        ways: vec![],
        titled: false,
        trusted: false,
        library_home: String::new(),
        leave_out: vec![],
        project_gave: vec![],
        opening: opening(),
    }
}

fn wanted(until: Timestamp) -> StartWanted {
    StartWanted {
        again: false,
        run: "w.1.1".to_owned(),
        why: StartWhy::First,
        opening: opening(),
        setup: Setup::default(),
        yes: false,
        may_miss: false,
        conversation: String::new(),
        resumes_cut_turn: false,
        until,
    }
}

fn made(until: Timestamp) -> StartMade {
    StartMade {
        again: false,
        launch: launch(),
        until,
    }
}

fn ended(plans: bool, next_try: Timestamp) -> RunEnded {
    RunEnded {
        run: "w.1.1".to_owned(),
        how: Ending::Killed,
        code: 0,
        signal: 9,
        cause: Cause::Crash,
        when: AT,
        turn_cut: true,
        plans,
        next_try,
        settled: vec![],
        owed_again: vec![],
        store_damaged: false,
        unreadable: String::new(),
        problem: String::new(),
        turn_completed: false,
    }
}

const AT: Timestamp = Timestamp::constant(900, 7);

fn session_cover() -> Cover {
    Cover {
        aggregate: "session".to_owned(),
        root: Some(Uuid::from_bytes([0x11; 16])),
        edition: None,
    }
}

fn ctx() -> PolicyContext {
    let trigger = EventRef {
        stream: Some(session_cover()),
        sequence: Some(Sequence::at(3)),
    };
    PolicyContext::new(trigger, Uuid::from_bytes([0xcc; 16]), AT)
}

/// What the policy says that it arms: the alarm of this session, by name and moment.
fn arms(name: &str, at: Timestamp) -> Vec<angzarr_embedded::angzarr_router::cpb::Output> {
    Outputs::<AlarmsSends>::new()
        .alarm(&session_cover(), name, at)
        .into_outputs()
        .expect("addressed")
}

fn said(said: Said) -> Vec<angzarr_embedded::angzarr_router::cpb::Output> {
    said.expect("no bug").into_outputs().expect("addressed")
}

fn nothing() -> Vec<angzarr_embedded::angzarr_router::cpb::Output> {
    Vec::new()
}

const LATER: Timestamp = Timestamp::constant(5000, 0);

/// A start that is wanted arms the runner's alarm at its time, on the session that recorded it.
#[test]
fn a_start_wanted_arms_the_runner_alarm_at_its_time() {
    let event = wanted(LATER);
    assert_eq!(
        said(DefaultAlarms.start_wanted(&event, &ctx())),
        arms(RUNNER, LATER)
    );
}

/// A start made with a time arms the runner's alarm; one with none (a program at a person's terminal) arms nothing.
#[test]
fn a_start_made_arms_the_runner_alarm_only_when_it_has_a_time() {
    let timed = made(LATER);
    assert_eq!(
        said(DefaultAlarms.start_made(&timed, &ctx())),
        arms(RUNNER, LATER)
    );
    let untimed = made(Timestamp::UNIX_EPOCH);
    assert_eq!(said(DefaultAlarms.start_made(&untimed, &ctx())), nothing());
}

/// A stop that asks for a run with a time arms the runner's alarm for it; a stop of no run, or with no time, arms nothing.
#[test]
fn a_stop_asked_arms_the_runner_alarm_only_for_a_run_and_a_time() {
    let both = StopAsked {
        run: "w.1.1".to_owned(),
        until: LATER,
    };
    assert_eq!(
        said(DefaultAlarms.stop_asked(&both, &ctx())),
        arms(RUNNER, LATER)
    );
    let no_run = StopAsked {
        run: String::new(),
        until: LATER,
    };
    assert_eq!(said(DefaultAlarms.stop_asked(&no_run, &ctx())), nothing());
    let no_time = StopAsked {
        run: "w.1.1".to_owned(),
        until: Timestamp::UNIX_EPOCH,
    };
    assert_eq!(said(DefaultAlarms.stop_asked(&no_time, &ctx())), nothing());
}

/// An end that is asked, and a runner that is lost, each arm the runner's alarm at their time: the forced end and the settle time.
#[test]
fn an_end_asked_and_a_runner_lost_arm_the_runner_alarm_at_their_time() {
    let end = EndAsked {
        run: "w.1.1".to_owned(),
        until: LATER,
    };
    assert_eq!(
        said(DefaultAlarms.end_asked(&end, &ctx())),
        arms(RUNNER, LATER)
    );
    let lost = RunnerLost {
        again: false,
        run: "w.1.1".to_owned(),
        until: LATER,
    };
    assert_eq!(
        said(DefaultAlarms.runner_lost(&lost, &ctx())),
        arms(RUNNER, LATER)
    );
}

/// A run that ended arms the restart alarm at its next try only when a next try is planned.
#[test]
fn a_run_ended_arms_the_restart_alarm_only_when_a_try_is_planned() {
    let planned = ended(true, LATER);
    assert_eq!(
        said(DefaultAlarms.run_ended(&planned, &ctx())),
        arms(RESTART, LATER)
    );
    let over = ended(false, LATER);
    assert_eq!(said(DefaultAlarms.run_ended(&over, &ctx())), nothing());
}

/// A title that is called arms the title alarm at its time; a title that failed arms it again, unless it never will be tried again.
#[test]
fn the_title_alarm_is_armed_for_a_call_and_for_a_failure_that_is_tried_again() {
    let called = TitleCalled { until: LATER };
    assert_eq!(
        said(DefaultAlarms.title_called(&called, &ctx())),
        arms(TITLE, LATER)
    );
    let again = TitleFailed {
        never: false,
        again: LATER,
        ..TitleFailed::default()
    };
    assert_eq!(
        said(DefaultAlarms.title_failed(&again, &ctx())),
        arms(TITLE, LATER)
    );
    let never = TitleFailed {
        never: true,
        again: LATER,
        ..TitleFailed::default()
    };
    assert_eq!(said(DefaultAlarms.title_failed(&never, &ctx())), nothing());
}

/// A session that is deleted or ended arms nothing.
#[test]
fn a_stream_that_is_deleted_or_ended_arms_nothing() {
    assert_eq!(said(DefaultAlarms.stream_deleted(&ctx())), nothing());
    assert_eq!(said(DefaultAlarms.stream_ended(&ctx())), nothing());
}

/// An event that is recorded once more with only the later end sets the next alarm for that end (SESSION-START-001): an alarm that has
/// fired is gone, and only an event lets the policy set the next.
#[test]
fn what_is_recorded_once_more_with_the_later_end_arms_the_alarm_for_that_end() {
    let mut start = wanted(LATER);
    start.again = true;
    assert_eq!(
        said(DefaultAlarms.start_wanted(&start, &ctx())),
        arms(RUNNER, LATER)
    );
    let mut made = made(LATER);
    made.again = true;
    assert_eq!(
        said(DefaultAlarms.start_made(&made, &ctx())),
        arms(RUNNER, LATER)
    );
    let lost = RunnerLost {
        run: "w.1.1".to_owned(),
        until: LATER,
        again: true,
    };
    assert_eq!(
        said(DefaultAlarms.runner_lost(&lost, &ctx())),
        arms(RUNNER, LATER)
    );
}
