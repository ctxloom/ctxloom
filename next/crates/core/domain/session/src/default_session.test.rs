//! What a session decides and how its events fold, through the public decisions alone: each test names the row of the page it holds
//! (`sessions-design.md`). Given: events. When: a command or a fact. Then: events, or a refusal.

use super::*;
use words_v2::domain::Place;

const NAME: &str = "brisk-copper-moth.2";

fn at(s: i64) -> Timestamp {
    Timestamp::constant(s, 0)
}

fn opening(kind: Kind) -> Opening {
    Opening {
        name: NAME.to_owned(),
        worker: "brisk-copper-moth".to_owned(),
        kind,
        role: "worker".to_owned(),
        orchestrator: "amber-quiet-heron".to_owned(),
        orchestrator_in_container: false,
        project: "/work".to_owned(),
        directory: "/work/wt".to_owned(),
        own_directory: true,
        branch: "b".to_owned(),
    }
}

fn setup() -> Setup {
    Setup {
        program: "claude".into(),
        model: "m".into(),
        effort: "e".into(),
    }
}

fn waits() -> Waits {
    Waits {
        start: 120,
        stop: 10,
        settle: 60,
        first_retry: 5,
        longest_retry: 300,
        give_up_after: 3600,
        ask: 0,
    }
}

fn bare_launch() -> Launch {
    Launch {
        run: String::new(),
        why: StartWhy::First,
        conversation: String::new(),
        request: String::new(),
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
        opening: opening(Kind::Child),
    }
}

fn opened_ev(kind: Kind, sleeps: bool) -> SessionEvent {
    SessionOpened {
        opening: opening(kind),
        setup: setup(),
        yes: false,
        may_miss: false,
        sleeps,
        run_goes_on: String::new(),
        request: String::new(),
    }
    .into()
}

fn run_name(n: u32) -> String {
    format!("{NAME}.{n}")
}

fn wanted_ev(n: u32, why: StartWhy) -> SessionEvent {
    StartWanted {
        again: false,
        run: run_name(n),
        why,
        opening: opening(Kind::Child),
        setup: setup(),
        yes: false,
        may_miss: false,
        conversation: String::new(),
        resumes_cut_turn: false,
        until: at(120),
        for_message: why == StartWhy::Message,
    }
    .into()
}

fn made_ev(n: u32) -> SessionEvent {
    let launch = Launch {
        run: run_name(n),
        waits: waits(),
        model_for_titles: false,
        ..bare_launch()
    };
    StartMade {
        again: false,
        launch,
        until: at(240),
    }
    .into()
}

fn started_ev(n: u32, conversation: &str) -> SessionEvent {
    RunStarted {
        run: run_name(n),
        conversation: conversation.to_owned(),
    }
    .into()
}

/// An open session whose first run is up.
fn running() -> Vec<SessionEvent> {
    vec![
        opened_ev(Kind::Child, false),
        wanted_ev(1, StartWhy::First),
        made_ev(1),
        started_ev(1, "c1"),
    ]
}

fn resting() -> Vec<SessionEvent> {
    vec![opened_ev(Kind::Child, false)]
}

fn then(mut given: Vec<SessionEvent>, more: Vec<SessionEvent>) -> Vec<SessionEvent> {
    given.extend(more);
    given
}

fn s(events: Vec<SessionEvent>) -> DefaultSession {
    DefaultSession::folded(events)
}

fn over_ev() -> SessionEvent {
    SessionEnded {
        how: EndHow::Closed,
        session: NAME.to_owned(),
        run_goes_on: String::new(),
    }
    .into()
}

fn ended_fact(n: u32, how: Ending, when: i64) -> RecordRunEnded {
    RecordRunEnded {
        run: run_name(n),
        how,
        code: 0,
        signal: 0,
        goes_on_as: String::new(),
        store_damaged: false,
        unreadable: String::new(),
        problem: String::new(),
        limit_until: at(0),
        differs: vec![],
        left: false,
        turn_completed: false,
        turn_cut: false,
        when: at(when),
    }
}

/// The decisions that need the moment of delivery, given the moment of the fact: nothing is told late here.
trait Prompt {
    fn run_ended_when(&self, fact: &RecordRunEnded) -> Vec<SessionEvent>;
    fn alarm_at(&self, id: &str, at: Timestamp) -> Vec<SessionEvent>;
}

impl Prompt for DefaultSession {
    fn run_ended_when(&self, fact: &RecordRunEnded) -> Vec<SessionEvent> {
        self.run_ended(fact, fact.when)
    }

    fn alarm_at(&self, id: &str, at: Timestamp) -> Vec<SessionEvent> {
        self.alarm(id, at, at)
    }
}

fn names(events: &[SessionEvent]) -> Vec<&'static str> {
    events
        .iter()
        .map(|e| match e {
            SessionEvent::SessionOpened(_) => "SessionOpened",
            SessionEvent::StartWanted(_) => "StartWanted",
            SessionEvent::StartAwaited(_) => "StartAwaited",
            SessionEvent::StartMade(_) => "StartMade",
            SessionEvent::StartRefused(_) => "StartRefused",
            SessionEvent::RunTakenOver(_) => "RunTakenOver",
            SessionEvent::RunStarted(_) => "RunStarted",
            SessionEvent::ModelChosen(_) => "ModelChosen",
            SessionEvent::StopAsked(_) => "StopAsked",
            SessionEvent::ClearAsked(_) => "ClearAsked",
            SessionEvent::EndAsked(_) => "EndAsked",
            SessionEvent::RunnerEndWanted(_) => "RunnerEndWanted",
            SessionEvent::RunnerLost(_) => "RunnerLost",
            SessionEvent::RunEnded(_) => "RunEnded",
            SessionEvent::SessionGivenUp(_) => "SessionGivenUp",
            SessionEvent::SessionEnded(_) => "SessionEnded",
            SessionEvent::TitleWanted(_) => "TitleWanted",
            SessionEvent::TitleCalled(_) => "TitleCalled",
            SessionEvent::TitleSet(_) => "TitleSet",
            SessionEvent::TitleFailed(_) => "TitleFailed",
            SessionEvent::StoreSetAside(_) => "StoreSetAside",
        })
        .collect()
}

fn open_cmd(kind: Kind, opens_as: OpensAs) -> OpenSession {
    OpenSession {
        opening: opening(kind),
        setup: setup(),
        title: String::new(),
        request: String::new(),
        yes: false,
        may_miss: false,
        opens_as,
        until: at(50),
        run_goes_on: String::new(),
    }
}

fn start_cmd(why: StartWhy) -> StartSession {
    StartSession {
        why,
        yes: false,
        may_miss: false,
        over_run: String::new(),
    }
}

// ---- OpenSession

#[test]
fn a_session_opens_resting_and_starts_when_a_message_is_owed_or_at_once() {
    let r = s(vec![]);
    let events = r
        .open(&open_cmd(Kind::Child, OpensAs::Resting), at(10))
        .unwrap();
    assert_eq!(names(&events), ["SessionOpened"]);
    let events = r
        .open(&open_cmd(Kind::Child, OpensAs::WithMessage), at(10))
        .unwrap();
    assert_eq!(names(&events), ["SessionOpened", "StartWanted"]);
    assert!(
        matches!(&events[1], SessionEvent::StartWanted(w) if w.for_message),
        "a start for a message that is owed"
    );
    let events = r
        .open(&open_cmd(Kind::Child, OpensAs::AtOnce), at(10))
        .unwrap();
    assert_eq!(names(&events), ["SessionOpened", "StartWanted"]);
    assert!(matches!(&events[1], SessionEvent::StartWanted(w) if !w.for_message));
}

#[test]
fn the_start_that_an_opening_wants_names_the_next_run_and_a_time_to_make_it() {
    let events = s(vec![])
        .open(&open_cmd(Kind::Child, OpensAs::AtOnce), at(10))
        .unwrap();
    let SessionEvent::StartWanted(w) = &events[1] else {
        panic!()
    };
    assert_eq!(
        (w.run.as_str(), w.why, w.until),
        ("brisk-copper-moth.2.1", StartWhy::First, at(130))
    );
}

#[test]
fn a_session_that_sleeps_is_not_started_and_a_person_s_own_worker_only_by_a_resume() {
    let r = s(vec![]);
    let events = r
        .open(&open_cmd(Kind::Child, OpensAs::Sleeping), at(10))
        .unwrap();
    assert_eq!(names(&events), ["SessionOpened"]);
    // A person's own worker rests, with a message owed or without: only a resume starts it, and a resume that came while there was
    // no session is the "at once" that opens it.
    for opens_as in [OpensAs::Resting, OpensAs::WithMessage] {
        let events = r.open(&open_cmd(Kind::Own, opens_as), at(10)).unwrap();
        assert_eq!(names(&events), ["SessionOpened"]);
    }
    let events = r
        .open(&open_cmd(Kind::Own, OpensAs::AtOnce), at(10))
        .unwrap();
    assert_eq!(names(&events), ["SessionOpened", "StartWanted"]);
}

#[test]
fn a_title_that_comes_with_the_opening_is_set_by_the_person() {
    let mut cmd = open_cmd(Kind::Child, OpensAs::Resting);
    cmd.title = "Fix".into();
    let events = s(vec![]).open(&cmd, at(0)).unwrap();
    assert_eq!(
        events[1],
        TitleSet {
            title: "Fix".into(),
            by: TitleBy::Person
        }
        .into()
    );
}

#[test]
fn a_session_opened_to_sleep_with_a_run_that_goes_on_is_stopped_at_once() {
    let mut cmd = open_cmd(Kind::Child, OpensAs::Sleeping);
    cmd.run_goes_on = run_name(1);
    let events = s(vec![]).open(&cmd, at(10)).unwrap();
    assert_eq!(names(&events), ["SessionOpened", "StopAsked"]);
    let SessionEvent::StopAsked(e) = &events[1] else {
        panic!()
    };
    assert_eq!((e.run.as_str(), e.until), ("brisk-copper-moth.2.1", at(50)));
    // Without the sleeping: it runs, and nothing is started beside it.
    cmd.opens_as = OpensAs::AtOnce;
    assert_eq!(
        names(&s(vec![]).open(&cmd, at(10)).unwrap()),
        ["SessionOpened"]
    );
}

#[test]
fn a_one_off_request_is_part_of_what_the_session_is_opened_with_and_goes_into_its_start() {
    let mut cmd = open_cmd(Kind::OneOff, OpensAs::AtOnce);
    cmd.request = "check the tests".into();
    let events = s(vec![]).open(&cmd, at(10)).unwrap();
    assert_eq!(names(&events), ["SessionOpened", "StartWanted"]);
    let SessionEvent::SessionOpened(o) = &events[0] else {
        panic!()
    };
    assert_eq!(o.request, "check the tests");
    let given = events;
    let made = s(given.clone()).start_made(&made_fact(1, false), at(11));
    let SessionEvent::StartMade(m) = &made[0] else {
        panic!("{made:?}")
    };
    assert_eq!(m.launch.request, "check the tests", "the start carries it");
    // The fold keeps it until the start is made, and not after.
    let after = then(given, made);
    assert!(s(after).start_made(&made_fact(1, false), at(12)).is_empty());
}

#[test]
fn an_open_session_that_is_to_sleep_and_has_a_run_is_stopped() {
    let r = s(running());
    let events = r
        .open(&open_cmd(Kind::Child, OpensAs::Sleeping), at(0))
        .unwrap();
    assert_eq!(names(&events), ["StopAsked"]);
    let r = s(resting());
    assert_eq!(
        r.open(&open_cmd(Kind::Child, OpensAs::Sleeping), at(0))
            .unwrap(),
        vec![]
    );
}

#[test]
fn a_session_that_is_over_is_not_opened() {
    let r = s(then(resting(), vec![over_ev()]));
    assert_eq!(
        r.open(&open_cmd(Kind::Child, OpensAs::Resting), at(0)),
        Err(SessionIsOver {})
    );
}

// ---- StartSession for a message: the session holds no message, only the yes or no

fn message_cmd(over_run: &str) -> StartSession {
    StartSession {
        over_run: over_run.to_owned(),
        ..start_cmd(StartWhy::Message)
    }
}

#[test]
fn a_start_for_a_message_starts_a_resting_session_and_remembers_that_it_was_for_a_message() {
    let events = s(resting()).start(&message_cmd(""), at(10)).unwrap();
    assert_eq!(names(&events), ["StartWanted"]);
    let SessionEvent::StartWanted(w) = &events[0] else {
        panic!()
    };
    assert_eq!((w.why, w.for_message), (StartWhy::Message, true));
    assert!(s(then(resting(), events)).for_message());
}

#[test]
fn a_start_for_a_message_wakes_a_session_that_sleeps_after_a_stop() {
    let r = s(vec![opened_ev(Kind::Child, true)]);
    assert_eq!(
        names(&r.start(&message_cmd(""), at(0)).unwrap()),
        ["StartWanted"]
    );
}

#[test]
fn a_start_for_a_message_while_a_run_lives_is_refused_and_while_it_ends_is_awaited() {
    assert_eq!(
        s(running()).start(&message_cmd(""), at(0)),
        Err(InUse {}.into())
    );
    let ending = then(
        running(),
        vec![StopAsked {
            run: run_name(1),
            until: at(99),
        }
        .into()],
    );
    let events = s(ending).start(&message_cmd(""), at(0)).unwrap();
    assert!(matches!(&events[..], [SessionEvent::StartAwaited(a)] if a.for_message));
}

#[test]
fn a_start_for_a_message_that_a_run_did_not_take_waits_for_the_end_that_this_session_has_not_heard_of(
) {
    let events = s(running())
        .start(&message_cmd(&run_name(1)), at(0))
        .unwrap();
    assert!(
        matches!(&events[..], [SessionEvent::StartAwaited(a)] if a.for_message && a.why == StartWhy::Message),
        "{events:?}"
    );
    // The end comes: the start follows at once, though nothing was left with the run.
    let after = then(running(), events);
    let ended = s(after).run_ended_when(&ended_fact(1, Ending::Exited, 100));
    assert_eq!(names(&ended), ["RunEnded", "StartWanted"]);
}

#[test]
fn a_start_for_a_message_that_a_run_did_not_take_is_nothing_if_a_later_run_is_there_or_the_session_sleeps(
) {
    // The second run is the present one: the first is over, and a start for it is nothing.
    let later = then(
        running(),
        vec![
            crashed_ev(1, 100, 200),
            wanted_ev(2, StartWhy::Restart),
            made_ev(2),
            started_ev(2, "c2"),
        ],
    );
    assert_eq!(
        s(later).start(&message_cmd(&run_name(1)), at(0)),
        Ok(vec![])
    );
    // Given up, or stopped: it sleeps, and a refused post starts nothing.
    let stopped = then(
        running(),
        vec![StopAsked {
            run: run_name(1),
            until: at(99),
        }
        .into()],
    );
    assert_eq!(
        s(stopped).start(&message_cmd(&run_name(1)), at(0)),
        Ok(vec![])
    );
}

#[test]
fn a_start_for_a_message_while_a_restart_is_planned_waits_for_that() {
    let waiting = then(running(), vec![crashed_ev(1, 100, 200)]);
    assert_eq!(s(waiting).start(&message_cmd(""), at(0)), Ok(vec![]));
}

#[test]
fn a_start_for_a_message_after_a_run_that_could_not_be_settled_tries_that_again() {
    let unsettled = then(
        running(),
        vec![
            RunnerLost {
                again: false,
                run: run_name(1),
                until: at(70),
            }
            .into(),
            SessionGivenUp {
                run: run_name(1),
                since: at(0),
                tries: 0,
                cause: Cause::Crash,
                why: GiveUpWhy::OldAgentRuns,
                r#where: "pid 7".into(),
            }
            .into(),
        ],
    );
    let events = s(unsettled).start(&message_cmd(""), at(100)).unwrap();
    assert_eq!(names(&events), ["StartAwaited", "RunnerLost"]);
}

fn crashed_ev(n: u32, when: i64, next: i64) -> SessionEvent {
    RunEnded {
        run: run_name(n),
        how: Ending::Killed,
        code: 0,
        signal: 9,
        cause: Cause::Crash,
        when: at(when),
        turn_cut: true,
        plans: true,
        next_try: at(next),
        store_damaged: false,
        unreadable: String::new(),
        problem: String::new(),
        turn_completed: false,
    }
    .into()
}

// ---- StartSession

#[test]
fn a_resume_starts_a_resting_session_and_a_planned_wait_at_once() {
    let events = s(resting())
        .start(&start_cmd(StartWhy::Resume), at(0))
        .unwrap();
    assert_eq!(names(&events), ["StartWanted"]);
    let planned = then(running(), vec![crashed_ev(1, 100, 200)]);
    let events = s(planned)
        .start(&start_cmd(StartWhy::Resume), at(150))
        .unwrap();
    assert_eq!(names(&events), ["StartWanted"]);
}

#[test]
fn a_start_is_refused_while_a_run_is_made_starting_or_running() {
    for given in [
        then(resting(), vec![wanted_ev(1, StartWhy::First)]),
        then(resting(), vec![wanted_ev(1, StartWhy::First), made_ev(1)]),
        running(),
    ] {
        assert_eq!(
            s(given).start(&start_cmd(StartWhy::Resume), at(0)),
            Err(InUse {}.into())
        );
    }
    assert_eq!(
        s(then(resting(), vec![over_ev()])).start(&start_cmd(StartWhy::Resume), at(0)),
        Err(SessionIsOver {}.into())
    );
}

#[test]
fn a_start_while_a_run_ends_or_is_settled_is_awaited() {
    let ending = then(
        running(),
        vec![RunnerEndWanted {
            run: run_name(1),
            why: RunnerEndWhy::DidNotStop,
        }
        .into()],
    );
    assert_eq!(
        names(
            &s(ending)
                .start(&start_cmd(StartWhy::Resume), at(0))
                .unwrap()
        ),
        ["StartAwaited"]
    );
    let settling = then(
        running(),
        vec![RunnerLost {
            again: false,
            run: run_name(1),
            until: at(9),
        }
        .into()],
    );
    assert_eq!(
        names(
            &s(settling)
                .start(&start_cmd(StartWhy::Resume), at(0))
                .unwrap()
        ),
        ["StartAwaited"]
    );
}

#[test]
fn a_start_while_a_run_could_not_be_settled_is_awaited_and_tries_that_again() {
    let unsettled = then(
        running(),
        vec![
            RunnerLost {
                again: false,
                run: run_name(1),
                until: at(70),
            }
            .into(),
            SessionGivenUp {
                run: run_name(1),
                since: at(0),
                tries: 0,
                cause: Cause::Crash,
                why: GiveUpWhy::OldAgentRuns,
                r#where: "x".into(),
            }
            .into(),
        ],
    );
    assert_eq!(
        names(
            &s(unsettled)
                .start(&start_cmd(StartWhy::Resume), at(100))
                .unwrap()
        ),
        ["StartAwaited", "RunnerLost"]
    );
}

#[test]
fn the_yes_and_what_may_be_missing_are_kept_by_the_start() {
    let cmd = StartSession {
        why: StartWhy::Yes,
        yes: true,
        may_miss: true,
        over_run: String::new(),
    };
    let events = s(resting()).start(&cmd, at(0)).unwrap();
    assert!(matches!(&events[0], SessionEvent::StartWanted(w) if w.yes && w.may_miss));
}

// ---- StopSession, ClearSession, EndSession

#[test]
fn a_stop_names_the_run_that_lives_or_none_and_the_session_sleeps() {
    let events = s(running()).stop(&StopSession { until: at(30) }).unwrap();
    assert_eq!(
        events,
        vec![StopAsked {
            run: run_name(1),
            until: at(30)
        }
        .into()]
    );
    let after = s(then(running(), events));
    assert!(after.sleeps());
    let events = s(resting()).stop(&StopSession { until: at(30) }).unwrap();
    assert_eq!(
        events,
        vec![StopAsked {
            run: String::new(),
            until: at(30)
        }
        .into()]
    );
    assert_eq!(
        s(then(resting(), vec![over_ev()])).stop(&StopSession { until: at(0) }),
        Err(SessionIsOver {})
    );
}

#[test]
fn a_stop_voids_a_start_that_is_being_made_and_a_planned_try() {
    let making = then(resting(), vec![wanted_ev(1, StartWhy::First)]);
    let after = s(then(
        making.clone(),
        s(making).stop(&StopSession { until: at(5) }).unwrap(),
    ));
    assert_eq!(after.phase_name(), "resting");
    let planned = then(running(), vec![crashed_ev(1, 100, 200)]);
    let after = s(then(
        planned.clone(),
        s(planned).stop(&StopSession { until: at(5) }).unwrap(),
    ));
    assert_eq!((after.phase_name(), after.planned()), ("resting", None));
}

#[test]
fn a_clear_with_no_run_ends_at_once() {
    let r = s(resting());
    let events = r.clear(at(0)).unwrap();
    assert_eq!(names(&events), ["ClearAsked", "SessionEnded"]);
    let SessionEvent::SessionEnded(e) = &events[1] else {
        panic!()
    };
    assert_eq!(e.how, EndHow::Cleared);
}

#[test]
fn a_clear_with_a_run_waits_for_its_end_and_with_one_that_could_not_be_settled_tries_again() {
    assert_eq!(names(&s(running()).clear(at(0)).unwrap()), ["ClearAsked"]);
    let unsettled = then(
        running(),
        vec![SessionGivenUp {
            run: run_name(1),
            since: at(0),
            tries: 0,
            cause: Cause::Crash,
            why: GiveUpWhy::OldAgentRuns,
            r#where: "x".into(),
        }
        .into()],
    );
    assert_eq!(
        names(&s(unsettled).clear(at(100)).unwrap()),
        ["ClearAsked", "RunnerLost"]
    );
    assert_eq!(
        s(then(resting(), vec![over_ev()])).clear(at(0)),
        Err(SessionIsOver {})
    );
}

#[test]
fn a_close_is_the_same_with_a_time_and_it_can_be_asked_again() {
    assert_eq!(
        names(
            &s(resting())
                .end(&EndSession { until: at(5) }, at(0))
                .unwrap()
        ),
        ["EndAsked", "SessionEnded"]
    );
    let running_end = s(running())
        .end(&EndSession { until: at(5) }, at(0))
        .unwrap();
    assert_eq!(
        running_end,
        vec![EndAsked {
            run: run_name(1),
            until: at(5)
        }
        .into()]
    );
    // Again, while it waits: recorded again, so that its alarm is set anew.
    let again = s(then(running(), running_end))
        .end(&EndSession { until: at(9) }, at(1))
        .unwrap();
    assert_eq!(names(&again), ["EndAsked"]);
}

// ---- Retitle

#[test]
fn a_new_title_is_set_by_the_person_or_wanted_of_a_model() {
    let r = s(resting());
    assert_eq!(
        r.retitle(&Retitle {
            title: "T".into(),
            model_set: false
        })
        .unwrap(),
        vec![TitleSet {
            title: "T".into(),
            by: TitleBy::Person
        }
        .into()]
    );
    assert_eq!(
        names(
            &r.retitle(&Retitle {
                title: String::new(),
                model_set: true
            })
            .unwrap()
        ),
        ["TitleWanted"]
    );
    assert_eq!(
        r.retitle(&Retitle {
            title: String::new(),
            model_set: false
        }),
        Err(NoModelForTitles {}.into())
    );
    assert_eq!(
        s(then(resting(), vec![over_ev()])).retitle(&Retitle {
            title: "x".into(),
            model_set: true
        }),
        Err(SessionIsOver {}.into())
    );
}

// ---- RecordStartMade, RecordStartRefused

fn made_fact(n: u32, titles: bool) -> RecordStartMade {
    RecordStartMade {
        run: run_name(n),
        launch: Launch {
            waits: waits(),
            model_for_titles: titles,
            ..bare_launch()
        },
    }
}

/// A start whose time is none (a program at a person's terminal: a login or a dialog may take as long as it takes) has no end to wait
/// for: no moment is recorded, so no alarm is set for it, and the runner's lock and connection are its way out.
#[test]
fn a_start_with_no_time_records_no_moment_and_no_alarm_can_end_it() {
    let given = then(resting(), vec![wanted_ev(1, StartWhy::Message)]);
    let mut fact = made_fact(1, false);
    fact.launch.waits.start = 0;
    let events = s(given.clone()).start_made(&fact, at(10));
    let SessionEvent::StartMade(m) = &events[0] else {
        panic!()
    };
    assert_eq!(m.until, Timestamp::UNIX_EPOCH);
    let made = s(then(given, events.clone()));
    assert_eq!(made.alarm("runner", at(10), at(10)), vec![]);
    assert_eq!(made.alarm("runner", Timestamp::UNIX_EPOCH, at(10)), vec![]);
}

fn damaged_fact(n: u32) -> RecordRunEnded {
    let mut f = ended_fact(n, Ending::CouldNotStart, 100);
    f.store_damaged = true;
    f.unreadable = "run.db".into();
    f
}

fn set_aside_fact(n: u32, still_waits: bool) -> RecordStoreSetAside {
    RecordStoreSetAside {
        run: run_name(n),
        still_waits,
    }
}

fn damaged_state(kind: Kind) -> (Vec<SessionEvent>, DefaultSession) {
    let given = vec![
        opened_ev(kind, false),
        wanted_ev(1, StartWhy::First),
        made_ev(1),
        started_ev(1, "c1"),
    ];
    let (events, state) = after(given.clone(), damaged_fact(1));
    (then(given, events), state)
}

/// A session whose last run ended with a store that cannot be read refuses a start, by its own record, whoever asks and for whatever
/// reason, and says the run and the file; a plain end refuses nothing.
#[test]
fn a_start_is_refused_after_a_run_whose_store_cannot_be_read_until_it_is_set_aside() {
    for kind in [Kind::Own, Kind::Child] {
        let (_, state) = damaged_state(kind);
        for why in [StartWhy::Resume, StartWhy::Message, StartWhy::Yes] {
            assert_eq!(
                state.start(&start_cmd(why), at(200)),
                Err(StoreIsDamaged {
                    run: run_name(1),
                    unreadable: "run.db".into()
                }
                .into()),
                "{kind:?} {why:?}"
            );
        }
    }
    let (_, plain) = after(running(), ended_fact(1, Ending::Killed, 100));
    assert!(plain.start(&start_cmd(StartWhy::Resume), at(200)).is_ok());
}

/// The fact records that the store stands in the way no more, and a start is taken again. A repeat, or a run that is not the last,
/// records nothing.
#[test]
fn a_store_set_aside_is_recorded_once_and_for_the_last_run_only() {
    let (given, state) = damaged_state(Kind::Own);
    let events = state.store_set_aside(&set_aside_fact(1, false), at(300));
    assert_eq!(
        names(&events),
        ["StoreSetAside"],
        "a worker of her own: no start"
    );
    let after_aside = s(then(given.clone(), events.clone()));
    assert_eq!(
        names(
            &after_aside
                .start(&start_cmd(StartWhy::Resume), at(400))
                .expect("a start")
        ),
        ["StartWanted"]
    );
    assert_eq!(
        after_aside.store_set_aside(&set_aside_fact(1, false), at(301)),
        vec![]
    );
    assert_eq!(
        state.store_set_aside(&set_aside_fact(2, false), at(300)),
        vec![],
        "not this session's last run"
    );
}

/// A child does not wait for a resume: the same step that records it starts it, unless its worker rests all the same or a run lives.
#[test]
fn a_store_set_aside_starts_a_child_by_itself_and_not_a_worker_that_rests_or_one_of_hers() {
    let (_, child) = damaged_state(Kind::Child);
    assert_eq!(
        names(&child.store_set_aside(&set_aside_fact(1, false), at(300))),
        ["StoreSetAside", "StartWanted"]
    );
    assert_eq!(
        names(&child.store_set_aside(&set_aside_fact(1, true), at(300))),
        ["StoreSetAside"],
        "its worker rests: stopped, or waits for a yes"
    );
    // A session that a clear began has had no run, and the worker's damage is of the session before: it starts, and records nothing.
    let fresh = s(resting());
    assert_eq!(
        names(&fresh.store_set_aside(&set_aside_fact(0, false), at(300))),
        ["StartWanted"]
    );
    assert_eq!(
        fresh.store_set_aside(&set_aside_fact(0, true), at(300)),
        vec![]
    );
    // A repeat that is late, for a session that has had runs since and rested, starts nothing.
    let rested = s(then(
        damaged_state(Kind::Child).0,
        vec![StoreSetAside { run: run_name(1) }.into()],
    ));
    assert_eq!(
        rested.store_set_aside(&set_aside_fact(1, false), at(900)),
        vec![]
    );
    // A run lives: nothing is started beside it.
    assert_eq!(
        s(running()).store_set_aside(&set_aside_fact(1, false), at(300)),
        vec![]
    );
    let own = s(vec![opened_ev(Kind::Own, false)]);
    assert_eq!(
        own.store_set_aside(&set_aside_fact(0, false), at(300)),
        vec![]
    );
}

/// The time to MAKE a start is not the time for the program to have started: the program at a terminal has none of the latter (its
/// waits say 0 after the first start), and the second start must not be born with its time over, for the alarm of its making would fire
/// at once and race the maker.
#[test]
fn the_second_start_of_a_program_with_no_start_time_has_the_default_time_to_be_made() {
    let mut launch = Launch {
        run: run_name(1),
        waits: waits(),
        model_for_titles: false,
        ..bare_launch()
    };
    launch.waits.start = 0;
    let given = then(
        resting(),
        vec![
            wanted_ev(1, StartWhy::First),
            StartMade {
                again: false,
                launch,
                until: Timestamp::UNIX_EPOCH,
            }
            .into(),
            started_ev(1, "c1"),
        ],
    );
    let (_, ended) = after(given, ended_fact(1, Ending::Stopped, 100));
    let events = ended
        .start(&start_cmd(StartWhy::Resume), at(1000))
        .expect("a start");
    let SessionEvent::StartWanted(w) = &events[0] else {
        panic!("{events:?}")
    };
    assert_eq!(
        w.until,
        at(1120),
        "its time to be made is the default, not now"
    );
}

#[test]
fn a_start_that_is_made_holds_what_the_session_adds_and_an_old_one_records_nothing() {
    let given = then(resting(), vec![wanted_ev(1, StartWhy::Message)]);
    let events = s(given.clone()).start_made(&made_fact(1, false), at(10));
    assert_eq!(names(&events), ["StartMade"]);
    let SessionEvent::StartMade(m) = &events[0] else {
        panic!()
    };
    assert_eq!(
        (m.launch.run.as_str(), m.launch.why, m.until),
        ("brisk-copper-moth.2.1", StartWhy::Message, at(130))
    );
    assert_eq!(
        s(given.clone()).start_made(&made_fact(7, false), at(0)),
        vec![]
    );
    let after = s(then(given.clone(), events));
    assert_eq!(
        after.start_made(&made_fact(1, false), at(0)),
        vec![],
        "told twice"
    );
    let stopped = then(
        given,
        vec![StopAsked {
            run: String::new(),
            until: at(1),
        }
        .into()],
    );
    assert_eq!(
        s(stopped).start_made(&made_fact(1, false), at(0)),
        vec![],
        "the start is void"
    );
}

#[test]
fn a_start_that_is_refused_rests_the_session_and_ends_a_one_off_request() {
    let given = then(resting(), vec![wanted_ev(1, StartWhy::First)]);
    let fact = RecordStartRefused {
        run: run_name(1),
        why: RefusedWhy::NeedsTheHost,
        detail: "say yes".into(),
        yes_would_allow: true,
    };
    let events = s(given.clone()).start_refused(&fact);
    assert_eq!(names(&events), ["StartRefused"]);
    let after = s(then(given, events));
    assert_eq!((after.phase_name(), after.sleeps()), ("resting", true));
    let one_off = vec![
        opened_ev(Kind::OneOff, false),
        wanted_ev(1, StartWhy::First),
    ];
    assert_eq!(
        names(&s(one_off).start_refused(&fact)),
        ["StartRefused", "SessionEnded"]
    );
    assert_eq!(s(resting()).start_refused(&fact), vec![]);
}

// ---- RecordRunTakenOver, RecordRunStarted, RecordMessagesSettled

fn taken_over_fact() -> RecordRunTakenOver {
    RecordRunTakenOver {
        run: "brisk-copper-moth.3.1".into(),
        conversation: "c9".into(),
        opening: opening(Kind::Child),
        setup: setup(),
    }
}

#[test]
fn a_run_taken_over_opens_the_session_if_it_is_not_open_and_a_repeat_changes_nothing() {
    let events = s(vec![]).run_taken_over(&taken_over_fact());
    assert_eq!(names(&events), ["SessionOpened", "RunTakenOver"]);
    let events = s(resting()).run_taken_over(&taken_over_fact());
    assert_eq!(names(&events), ["RunTakenOver"]);
    let after = s(then(vec![], s(vec![]).run_taken_over(&taken_over_fact())));
    assert_eq!(after.phase_name(), "running");
    assert_eq!(after.run_taken_over(&taken_over_fact()), vec![]);
}

#[test]
fn a_run_taken_over_that_is_told_when_a_later_run_is_the_present_one_records_nothing() {
    let later = RecordRunTakenOver {
        run: "brisk-copper-moth.3.2".into(),
        ..taken_over_fact()
    };
    let now = s(then(vec![], s(vec![]).run_taken_over(&later)));
    assert_eq!(now.run(), "brisk-copper-moth.3.2");
    assert_eq!(
        now.run_taken_over(&taken_over_fact()),
        vec![],
        "the earlier run is not the present one again"
    );
}

#[test]
fn a_run_taken_over_makes_a_start_that_was_made_void() {
    let given = then(resting(), vec![wanted_ev(1, StartWhy::Message)]);
    let events = s(given.clone()).run_taken_over(&taken_over_fact());
    assert_eq!(names(&events), ["RunTakenOver"]);
    let after = s(then(given, events));
    assert_eq!(
        (after.phase_name(), after.run()),
        ("running", "brisk-copper-moth.3.1")
    );
    assert_eq!(after.start_made(&made_fact(1, false), at(0)), vec![]);
}

#[test]
fn a_run_started_keeps_the_id_and_a_lost_run_keeps_its_phase() {
    let made = then(resting(), vec![wanted_ev(1, StartWhy::First), made_ev(1)]);
    let fact = RecordRunStarted {
        run: run_name(1),
        conversation: "c1".into(),
    };
    let events = s(made.clone()).run_started(&fact);
    assert_eq!(names(&events), ["RunStarted"]);
    assert_eq!(s(then(made.clone(), events)).phase_name(), "running");
    let lost = then(
        made,
        vec![RunnerLost {
            again: false,
            run: run_name(1),
            until: at(9),
        }
        .into()],
    );
    let events = s(lost.clone()).run_started(&fact);
    assert_eq!(names(&events), ["RunStarted"]);
    assert_eq!(s(then(lost, events)).phase_name(), "settling");
    assert_eq!(s(running()).run_started(&fact), vec![], "the same id again");
    assert_eq!(
        s(running()).run_started(&RecordRunStarted {
            run: run_name(9),
            conversation: "x".into()
        }),
        vec![]
    );
}

// ---- RecordRunEnded: what an end leads to, the first that fits

fn after(given: Vec<SessionEvent>, f: RecordRunEnded) -> (Vec<SessionEvent>, DefaultSession) {
    let events = s(given.clone()).run_ended_when(&f);
    let state = s(then(given, events.clone()));
    (events, state)
}

#[test]
fn a_crash_with_a_message_owed_plans_a_start_after_a_wait_that_grows() {
    let mut f = ended_fact(1, Ending::Killed, 100);
    f.turn_cut = true;
    f.left = true;
    let (events, state) = after(running(), f.clone());
    assert_eq!(names(&events), ["RunEnded"]);
    let SessionEvent::RunEnded(e) = &events[0] else {
        panic!()
    };
    assert_eq!(
        (e.cause, e.plans, e.next_try, e.turn_cut),
        (Cause::Crash, true, at(105), true)
    );
    assert_eq!(
        (state.phase_name(), state.planned(), state.ends_in_a_row()),
        ("waiting", Some(at(105)), 1)
    );
    // The alarm brings the new run, on with the cut turn and what is owed again.
    let events = state.alarm_at("restart", at(105));
    let SessionEvent::StartWanted(w) = &events[0] else {
        panic!()
    };
    assert_eq!(
        (w.run.as_str(), w.why, w.resumes_cut_turn),
        ("brisk-copper-moth.2.2", StartWhy::Restart, true)
    );
    // The second crash in a row waits longer.
    let again = then(
        then(running(), events_of(&f)),
        vec![events[0].clone(), made_ev(2), started_ev(2, "c1")],
    );
    let mut f2 = ended_fact(2, Ending::Killed, 200);
    f2.turn_cut = true;
    let SessionEvent::RunEnded(e2) = &s(again).run_ended_when(&f2)[0] else {
        panic!()
    };
    assert_eq!((e2.next_try, e2.plans), (at(210), true));
}

fn events_of(f: &RecordRunEnded) -> Vec<SessionEvent> {
    s(running()).run_ended_when(f)
}

#[test]
fn the_wait_doubles_and_a_session_is_given_up_when_the_next_try_falls_after_the_time() {
    let mut f = ended_fact(6, Ending::Killed, 100);
    f.turn_cut = true;
    let streak = StreakBuilder::of(5);
    let (events, state) = after(streak.events(), f);
    // Five ends before and one now: the wait is 5 s doubled five times, 160 s.
    let SessionEvent::RunEnded(e) = &events[0] else {
        panic!()
    };
    assert_eq!(e.next_try, at(100 + 160));
    assert_eq!(state.phase_name(), "waiting");
    // Since 0, giving up after 3600: a crash at 3500 would try at 3800, which is past it.
    let mut late = ended_fact(6, Ending::Killed, 3500);
    late.turn_cut = true;
    let (events, state) = after(StreakBuilder::of(5).events(), late);
    assert_eq!(names(&events), ["RunEnded", "SessionGivenUp"]);
    let SessionEvent::SessionGivenUp(g) = &events[1] else {
        panic!()
    };
    assert_eq!(
        (g.tries, g.cause, g.why != GiveUpWhy::KeptCrashing),
        (6, Cause::Crash, false)
    );
    assert_eq!((state.phase_name(), state.sleeps()), ("resting", true));
}

#[test]
fn the_wait_never_passes_the_longest() {
    let mut f = ended_fact(9, Ending::Killed, 100);
    f.turn_cut = true;
    let (events, _) = after(StreakBuilder::of(8).events(), f);
    let SessionEvent::RunEnded(e) = &events[0] else {
        panic!()
    };
    assert_eq!(e.next_try, at(100 + 300));
}

/// A session whose first `n` runs ended in a crash, one after the other, starting at second 0.
struct StreakBuilder(u32);

impl StreakBuilder {
    fn of(n: u32) -> Self {
        Self(n)
    }

    fn events(&self) -> Vec<SessionEvent> {
        let mut given = vec![
            opened_ev(Kind::Child, false),
            wanted_ev(1, StartWhy::Message),
            made_ev(1),
            started_ev(1, "c"),
        ];
        for n in 1..=self.0 {
            given.push(
                RunEnded {
                    run: run_name(n),
                    how: Ending::Killed,
                    code: 0,
                    signal: 9,
                    cause: Cause::Crash,
                    when: at(i64::from(n) * 10 - 10),
                    turn_cut: true,
                    plans: true,
                    next_try: at(i64::from(n) * 10),
                    store_damaged: false,
                    unreadable: String::new(),
                    problem: String::new(),
                    turn_completed: false,
                }
                .into(),
            );
            given.push(wanted_ev(n + 1, StartWhy::Restart));
            given.push(made_ev(n + 1));
            given.push(started_ev(n + 1, "c"));
        }
        given
    }
}

#[test]
fn a_turn_that_was_completed_in_the_run_makes_the_end_the_first_again() {
    let mut f = ended_fact(6, Ending::Killed, 100);
    f.turn_cut = true;
    f.turn_completed = true;
    let (events, state) = after(StreakBuilder::of(5).events(), f);
    let SessionEvent::RunEnded(e) = &events[0] else {
        panic!()
    };
    assert_eq!(e.next_try, at(105));
    assert_eq!(state.ends_in_a_row(), 1);
}

#[test]
fn an_agent_that_was_idle_has_nothing_to_go_on_with_and_the_session_rests() {
    let (events, state) = after(running(), ended_fact(1, Ending::Exited, 100));
    assert_eq!(names(&events), ["RunEnded"]);
    assert_eq!((state.phase_name(), state.planned()), ("resting", None));
    // Something is left with it: there is work, so a start is planned.
    let mut left = ended_fact(1, Ending::Exited, 100);
    left.left = true;
    let (_, state) = after(running(), left);
    assert_eq!(state.phase_name(), "waiting");
    // The start was for a message and no turn was completed: it ended before its messages came, and owes them all the same (W3).
    let for_message = then(
        resting(),
        vec![
            wanted_ev(1, StartWhy::Message),
            made_ev(1),
            started_ev(1, "c"),
        ],
    );
    let (_, state) = after(for_message.clone(), ended_fact(1, Ending::Killed, 100));
    assert_eq!(
        state.phase_name(),
        "waiting",
        "an agent that dies at each start is not started at once"
    );
    assert_eq!(state.ends_in_a_row(), 1);
    // A completed turn answers the start that was for a message.
    let mut done = ended_fact(1, Ending::Exited, 100);
    done.turn_completed = true;
    let (_, state) = after(for_message, done);
    assert_eq!(
        (state.phase_name(), state.for_message()),
        ("resting", false)
    );
}

#[test]
fn a_clear_a_close_and_a_one_off_request_end_the_session() {
    let asked = then(running(), vec![ClearAsked { run: run_name(1) }.into()]);
    let mut f = ended_fact(1, Ending::Cleared, 100);
    f.left = true;
    let (events, state) = after(asked, f);
    assert_eq!(names(&events), ["RunEnded", "SessionEnded"]);
    let SessionEvent::SessionEnded(e) = &events[1] else {
        panic!()
    };
    assert_eq!(e.how, EndHow::Cleared);
    assert!(state.is_over());
    let closed = then(
        running(),
        vec![EndAsked {
            run: run_name(1),
            until: at(9),
        }
        .into()],
    );
    assert_eq!(
        names(&after(closed, ended_fact(1, Ending::Exited, 100)).0),
        ["RunEnded", "SessionEnded"]
    );
    let one_off = vec![
        opened_ev(Kind::OneOff, false),
        wanted_ev(1, StartWhy::First),
        made_ev(1),
        started_ev(1, "c"),
    ];
    let (events, _) = after(one_off, ended_fact(1, Ending::Exited, 100));
    assert!(matches!(&events[1], SessionEvent::SessionEnded(e) if e.how == EndHow::OneOffDone));
}

#[test]
fn an_end_after_a_typed_clear_names_the_run_that_goes_on() {
    let mut f = ended_fact(1, Ending::Cleared, 100);
    f.goes_on_as = "brisk-copper-moth.3.1".into();
    let (events, _) = after(running(), f);
    assert!(
        matches!(&events[1], SessionEvent::SessionEnded(e) if e.run_goes_on == "brisk-copper-moth.3.1")
    );
}

#[test]
fn a_damaged_store_or_a_sleep_after_a_stop_rests_and_plans_nothing() {
    let mut f = ended_fact(1, Ending::Killed, 100);
    f.turn_cut = true;
    f.store_damaged = true;
    f.unreadable = "run.db".into();
    let (events, state) = after(running(), f);
    assert_eq!(names(&events), ["RunEnded"]);
    assert!(
        matches!(&events[0], SessionEvent::RunEnded(e) if e.store_damaged && e.unreadable == "run.db")
    );
    assert_eq!(state.phase_name(), "resting");
    let stopped = then(
        running(),
        vec![StopAsked {
            run: run_name(1),
            until: at(9),
        }
        .into()],
    );
    let (events, state) = after(stopped, ended_fact(1, Ending::Stopped, 100));
    assert_eq!(names(&events), ["RunEnded"]);
    assert_eq!((state.phase_name(), state.sleeps()), ("resting", true));
}

#[test]
fn what_was_cut_on_purpose_is_not_a_cut_turn() {
    let stopped = then(
        running(),
        vec![StopAsked {
            run: run_name(1),
            until: at(9),
        }
        .into()],
    );
    let mut f = ended_fact(1, Ending::Stopped, 100);
    f.left = true;
    f.turn_cut = true;
    let (events, state) = after(stopped, f);
    let SessionEvent::RunEnded(e) = &events[0] else {
        panic!()
    };
    assert!(!e.turn_cut, "whoever stopped it had a reason");
    assert_eq!(
        (state.phase_name(), state.sleeps()),
        ("resting", true),
        "something is left, but the session sleeps after a stop"
    );
}

#[test]
fn a_message_after_a_stop_that_may_wake_starts_a_new_run_at_once() {
    let given = then(
        running(),
        vec![
            StopAsked {
                run: run_name(1),
                until: at(9),
            }
            .into(),
            StartAwaited {
                why: StartWhy::Message,
                yes: false,
                may_miss: false,
                for_message: true,
            }
            .into(),
        ],
    );
    let (events, _) = after(given, ended_fact(1, Ending::Stopped, 100));
    assert_eq!(names(&events), ["RunEnded", "StartWanted"]);
    let SessionEvent::StartWanted(w) = &events[1] else {
        panic!()
    };
    assert!(
        !w.resumes_cut_turn,
        "what the session knows of a stop counts more than a killed run"
    );
}

#[test]
fn a_start_awaited_for_a_message_that_a_run_refused_waits_as_a_crash_does_when_that_run_took_no_turn(
) {
    // W3: the run was started for a message and completed no turn; it died before the post arrived. Starting again at once would be a
    // start without pause for an agent that dies at each start.
    let for_message = vec![
        opened_ev(Kind::Child, false),
        wanted_ev(1, StartWhy::Message),
        made_ev(1),
        started_ev(1, "c1"),
        StartAwaited {
            why: StartWhy::Message,
            yes: false,
            may_miss: false,
            for_message: true,
        }
        .into(),
    ];
    let (events, state) = after(for_message.clone(), ended_fact(1, Ending::Killed, 100));
    assert_eq!(names(&events), ["RunEnded"], "no start at once");
    let SessionEvent::RunEnded(e) = &events[0] else {
        panic!()
    };
    assert_eq!(
        (e.cause, e.plans, e.next_try),
        (Cause::Crash, true, at(105))
    );
    assert_eq!(
        (state.phase_name(), state.planned(), state.ends_in_a_row()),
        ("waiting", Some(at(105)), 1)
    );
    // A run that completed a turn did its work: the message starts a new run at once.
    let mut done = ended_fact(1, Ending::Killed, 100);
    done.turn_completed = true;
    assert_eq!(
        names(&after(for_message.clone(), done).0),
        ["RunEnded", "StartWanted"]
    );
    // After a stop it is at once, too.
    let mut stopped = for_message[..4].to_vec();
    stopped.push(
        StopAsked {
            run: run_name(1),
            until: at(9),
        }
        .into(),
    );
    stopped.push(for_message[4].clone());
    let (events, _) = after(stopped, ended_fact(1, Ending::Stopped, 100));
    assert_eq!(names(&events), ["RunEnded", "StartWanted"]);
}

#[test]
fn a_message_that_comes_while_a_resume_is_awaited_keeps_the_yes_and_what_may_be_missing() {
    let awaited = then(
        then(
            running(),
            vec![StopAsked {
                run: run_name(1),
                until: at(99),
            }
            .into()],
        ),
        vec![StartAwaited {
            why: StartWhy::Resume,
            yes: true,
            may_miss: true,
            for_message: false,
        }
        .into()],
    );
    let events = s(awaited).start(&message_cmd(""), at(5)).unwrap();
    let [SessionEvent::StartAwaited(a)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(
        (a.why, a.yes, a.may_miss, a.for_message),
        (StartWhy::Resume, true, true, true),
        "the resume keeps its permission, and something is owed too"
    );
}

#[test]
fn a_start_awaited_a_new_version_and_a_server_that_differs_start_again_at_once() {
    let awaited = then(
        running(),
        vec![StartAwaited {
            why: StartWhy::Resume,
            yes: true,
            may_miss: false,
            for_message: false,
        }
        .into()],
    );
    let (events, _) = after(awaited, ended_fact(1, Ending::Stopped, 100));
    assert_eq!(names(&events), ["RunEnded", "StartWanted"]);
    assert!(
        matches!(&events[1], SessionEvent::StartWanted(w) if w.yes && w.why == StartWhy::Resume)
    );
    let (events, _) = after(running(), ended_fact(1, Ending::Upgrade, 100));
    assert!(matches!(&events[1], SessionEvent::StartWanted(w) if w.why == StartWhy::Upgrade));
}

#[test]
fn a_server_that_differs_is_tried_three_times_and_then_the_start_is_refused() {
    let mut given = running();
    for n in 1..=4u32 {
        let mut f = ended_fact(n, Ending::ServerDiffers, 10 * i64::from(n));
        f.differs = vec!["db".into()];
        let events = s(given.clone()).run_ended_when(&f);
        if n <= 3 {
            assert_eq!(names(&events), ["RunEnded", "StartWanted"], "try {n}");
        } else {
            assert_eq!(names(&events), ["RunEnded", "StartRefused"]);
            assert!(
                matches!(&events[1], SessionEvent::StartRefused(r) if r.why == RefusedWhy::ServersDiffer && r.detail == "db"),
                "the inbox says what differs"
            );
        }
        given.extend(events);
        if n <= 3 {
            given.push(made_ev(n + 1));
            given.push(started_ev(n + 1, "c"));
        }
    }
}

#[test]
fn a_new_version_counts_to_three_for_itself_and_a_resume_begins_the_count_afresh() {
    let mut given = running();
    for n in 1..=4u32 {
        let events =
            s(given.clone()).run_ended_when(&ended_fact(n, Ending::Upgrade, 10 * i64::from(n)));
        let wanted = names(&events) == ["RunEnded", "StartWanted"];
        assert_eq!(wanted, n <= 3, "try {n}");
        given.extend(events);
        if n <= 3 {
            given.push(made_ev(n + 1));
            given.push(started_ev(n + 1, "c"));
        }
    }
    // A server that differs between two of these does not take the count of the new version.
    let mut mixed = running();
    for (n, how) in [
        (1, Ending::Upgrade),
        (2, Ending::ServerDiffers),
        (3, Ending::Upgrade),
    ] {
        let mut f = ended_fact(n, how, 10 * i64::from(n));
        f.differs = vec!["db".into()];
        let events = s(mixed.clone()).run_ended_when(&f);
        assert_eq!(names(&events), ["RunEnded", "StartWanted"], "try {n}");
        mixed.extend(events);
        mixed.push(made_ev(n + 1));
        mixed.push(started_ev(n + 1, "c"));
    }
}

#[test]
fn a_limit_plans_a_start_for_its_time_and_a_person_s_own_worker_rests() {
    let mut f = ended_fact(1, Ending::Limit, 100);
    f.limit_until = at(5000);
    let (events, state) = after(running(), f.clone());
    assert!(
        matches!(&events[0], SessionEvent::RunEnded(e) if e.cause == Cause::Limit && e.plans && e.next_try == at(5000))
    );
    assert_eq!(state.planned(), Some(at(5000)));
    let own = vec![
        opened_ev(Kind::Own, false),
        wanted_ev(1, StartWhy::Resume),
        made_ev(1),
        started_ev(1, "c"),
    ];
    let (events, state) = after(own, f);
    assert_eq!(names(&events), ["RunEnded"]);
    assert_eq!(state.phase_name(), "resting");
}

#[test]
fn an_end_of_a_run_that_is_not_the_present_one_or_after_the_end_records_nothing() {
    assert_eq!(
        s(running()).run_ended_when(&ended_fact(7, Ending::Killed, 1)),
        vec![]
    );
    assert_eq!(
        s(then(running(), vec![over_ev()])).run_ended_when(&ended_fact(1, Ending::Killed, 1)),
        vec![]
    );
    let (_, state) = after(running(), ended_fact(1, Ending::Exited, 1));
    assert_eq!(
        state.run_ended_when(&ended_fact(1, Ending::Exited, 1)),
        vec![],
        "told twice"
    );
}

// ---- RecordNotSettled, RecordRunnerGone

#[test]
fn a_run_that_cannot_be_settled_gives_the_session_up_and_nothing_starts_before_it_has_ended() {
    let settling = then(
        running(),
        vec![RunnerLost {
            again: false,
            run: run_name(1),
            until: at(70),
        }
        .into()],
    );
    let events = s(settling.clone()).not_settled(&RecordNotSettled {
        run: run_name(1),
        r#where: "pid 7 in /work".into(),
    });
    assert!(
        matches!(&events[..], [SessionEvent::SessionGivenUp(g)] if g.why != GiveUpWhy::KeptCrashing && g.r#where == "pid 7 in /work")
    );
    let after = s(then(settling, events));
    assert_eq!(
        (after.phase_name(), after.run(), after.sleeps()),
        ("resting", "brisk-copper-moth.2.1", true)
    );
    assert_eq!(
        s(running()).not_settled(&RecordNotSettled {
            run: run_name(1),
            r#where: String::new()
        }),
        vec![]
    );
}

#[test]
fn a_runner_found_gone_is_lost_and_the_third_time_for_one_run_is_given_up() {
    let gone = RecordRunnerGone { run: run_name(1) };
    let events = s(running()).runner_gone(&gone, at(100));
    assert_eq!(
        events,
        vec![RunnerLost {
            again: false,
            run: run_name(1),
            until: at(160)
        }
        .into()]
    );
    let once = then(running(), events);
    let twice = then(once.clone(), s(once).runner_gone(&gone, at(200)));
    assert_eq!(names(&twice[4..]), ["RunnerLost", "RunnerLost"]);
    assert_eq!(
        names(&s(twice).runner_gone(&gone, at(300))),
        ["SessionGivenUp"]
    );
}

#[test]
fn a_runner_of_another_run_is_not_lost_and_one_in_starting_is() {
    let starting = then(resting(), vec![wanted_ev(1, StartWhy::First), made_ev(1)]);
    assert_eq!(
        names(&s(starting).runner_gone(&RecordRunnerGone { run: run_name(1) }, at(0))),
        ["RunnerLost"]
    );
    assert_eq!(
        s(running()).runner_gone(&RecordRunnerGone { run: run_name(5) }, at(0)),
        vec![]
    );
}

// ---- titles, model

#[test]
fn a_title_of_the_program_is_set_unless_the_person_set_one_and_the_same_is_not_set_again() {
    let r = s(resting());
    let from_program = RecordTitle {
        title: "P".into(),
        by: TitleBy::Program,
    };
    let events = r.title_fact(&from_program);
    assert_eq!(
        events,
        vec![TitleSet {
            title: "P".into(),
            by: TitleBy::Program
        }
        .into()]
    );
    assert_eq!(s(then(resting(), events)).title_fact(&from_program), vec![]);
    let by_hand = then(
        resting(),
        vec![TitleSet {
            title: "mine".into(),
            by: TitleBy::Person,
        }
        .into()],
    );
    assert_eq!(s(by_hand.clone()).title_fact(&from_program), vec![]);
    assert_eq!(
        s(by_hand)
            .title_fact(&RecordTitle {
                title: "new".into(),
                by: TitleBy::Person
            })
            .len(),
        1
    );
}

fn titled_run() -> Vec<SessionEvent> {
    let launch = Launch {
        run: run_name(1),
        waits: waits(),
        model_for_titles: true,
        ..bare_launch()
    };
    vec![
        opened_ev(Kind::Child, false),
        wanted_ev(1, StartWhy::First),
        StartMade {
            again: false,
            launch,
            until: at(240),
        }
        .into(),
        started_ev(1, "c"),
    ]
}

#[test]
fn first_words_ask_for_a_title_once_and_only_where_a_model_makes_it() {
    let fact = RecordFirstWords {
        run: run_name(1),
        beginning: "fix the build".into(),
    };
    let events = s(titled_run()).first_words(&fact);
    assert_eq!(
        events,
        vec![TitleWanted {
            beginning: "fix the build".into()
        }
        .into()]
    );
    assert_eq!(
        s(then(titled_run(), events)).first_words(&fact),
        vec![],
        "one is wanted"
    );
    assert_eq!(
        s(running()).first_words(&fact),
        vec![],
        "no model for titles"
    );
    let titled = then(
        titled_run(),
        vec![TitleSet {
            title: "T".into(),
            by: TitleBy::Person,
        }
        .into()],
    );
    assert_eq!(s(titled).first_words(&fact), vec![]);
}

#[test]
fn a_model_that_a_person_chose_takes_the_place_of_the_first_and_the_same_records_nothing() {
    let fact = RecordModelChosen {
        run: run_name(1),
        model: "n".into(),
        effort: String::new(),
    };
    let events = s(running()).model_chosen(&fact);
    assert_eq!(
        events,
        vec![ModelChosen {
            model: "n".into(),
            effort: String::new(),
            run: run_name(1)
        }
        .into()]
    );
    assert_eq!(s(then(running(), events)).model_chosen(&fact), vec![]);
    assert_eq!(
        s(running()).model_chosen(&RecordModelChosen {
            run: run_name(1),
            model: "m".into(),
            effort: String::new()
        }),
        vec![]
    );
    assert_eq!(
        s(running()).model_chosen(&RecordModelChosen {
            run: run_name(4),
            model: "n".into(),
            effort: String::new()
        }),
        vec![]
    );
}

#[test]
fn the_model_is_asked_once_for_a_try_and_a_failure_is_recorded_while_a_title_is_wanted() {
    let wanted = then(
        titled_run(),
        vec![TitleWanted {
            beginning: "x".into(),
        }
        .into()],
    );
    let called = RecordTitleCalled { until: at(900) };
    let events = s(wanted.clone()).title_called(&called);
    assert_eq!(events, vec![TitleCalled { until: at(900) }.into()]);
    assert_eq!(
        s(then(wanted.clone(), events)).title_called(&called),
        vec![],
        "not asked again for this try"
    );
    assert_eq!(
        s(titled_run()).title_called(&called),
        vec![],
        "none is wanted"
    );
    let failed = RecordTitleFailed {
        why: "no answer".into(),
        again: at(2000),
        never: false,
    };
    assert_eq!(
        names(&s(wanted.clone()).title_failed(&failed)),
        ["TitleFailed"]
    );
    assert_eq!(s(titled_run()).title_failed(&failed), vec![]);
}

#[test]
fn a_model_that_fails_is_asked_once_more_and_the_second_failure_is_for_good() {
    let first_try = then(
        titled_run(),
        vec![
            TitleWanted {
                beginning: "x".into(),
            }
            .into(),
            TitleCalled { until: at(900) }.into(),
        ],
    );
    let limit = RecordTitleFailed {
        why: "limit".into(),
        again: at(5000),
        never: false,
    };
    let events = s(first_try.clone()).title_failed(&limit);
    assert!(
        matches!(&events[..], [SessionEvent::TitleFailed(f)] if !f.never && f.again == at(5000)),
        "the first failure may be tried again: {events:?}"
    );
    // The time comes: wanted again and called again.
    let second_try = then(
        then(first_try, events),
        vec![
            TitleWanted {
                beginning: "x".into(),
            }
            .into(),
            TitleCalled { until: at(5090) }.into(),
        ],
    );
    let events = s(second_try).title_failed(&limit);
    assert!(
        matches!(&events[..], [SessionEvent::TitleFailed(f)] if f.never),
        "a second failure ends the wish: {events:?}"
    );
}

// ---- alarms

#[test]
fn the_restart_alarm_starts_the_session_only_at_its_instant_while_it_waits() {
    let planned = then(running(), vec![crashed_ev(1, 100, 105)]);
    let r = s(planned.clone());
    assert_eq!(names(&r.alarm_at("restart", at(105))), ["StartWanted"]);
    assert_eq!(
        r.alarm_at("restart", at(104)),
        vec![],
        "an alarm that was moved"
    );
    assert_eq!(r.alarm_at("other", at(105)), vec![]);
    let stopped = then(
        planned.clone(),
        vec![StopAsked {
            run: String::new(),
            until: at(1),
        }
        .into()],
    );
    assert_eq!(s(stopped).alarm_at("restart", at(105)), vec![]);
    let started = then(planned, vec![wanted_ev(2, StartWhy::Restart)]);
    assert_eq!(
        s(started).alarm_at("restart", at(105)),
        vec![],
        "it is made already"
    );
}

#[test]
fn the_runner_alarm_ends_a_start_that_came_to_nothing_by_the_phase_it_finds() {
    let making = then(resting(), vec![wanted_ev(1, StartWhy::First)]);
    assert_eq!(
        names(&s(making).alarm_at("runner", at(120))),
        ["StartRefused"]
    );
    let starting = then(resting(), vec![wanted_ev(1, StartWhy::First), made_ev(1)]);
    let events = s(starting).alarm_at("runner", at(240));
    assert!(
        matches!(&events[..], [SessionEvent::RunnerEndWanted(e)] if e.why == RunnerEndWhy::DidNotStart)
    );
    let stopping = then(
        running(),
        vec![StopAsked {
            run: run_name(1),
            until: at(50),
        }
        .into()],
    );
    assert!(
        matches!(&s(stopping).alarm_at("runner", at(50))[..], [SessionEvent::RunnerEndWanted(e)] if e.why == RunnerEndWhy::DidNotStop)
    );
    let settling = then(
        running(),
        vec![RunnerLost {
            again: false,
            run: run_name(1),
            until: at(70),
        }
        .into()],
    );
    assert!(
        matches!(&s(settling).alarm_at("runner", at(70))[..], [SessionEvent::RunnerEndWanted(e)] if e.why == RunnerEndWhy::DoesNotSettle)
    );
}

#[test]
fn the_runner_alarm_counts_no_more_when_the_run_started_or_the_instant_was_moved() {
    let starting = then(resting(), vec![wanted_ev(1, StartWhy::First), made_ev(1)]);
    assert_eq!(s(starting.clone()).alarm_at("runner", at(239)), vec![]);
    let started = then(starting, vec![started_ev(1, "c")]);
    assert_eq!(
        s(started).alarm_at("runner", at(240)),
        vec![],
        "RunStarted ends the time for the start"
    );
    let one_off = vec![
        opened_ev(Kind::OneOff, false),
        wanted_ev(1, StartWhy::First),
    ];
    assert_eq!(
        names(&s(one_off).alarm_at("runner", at(120))),
        ["StartRefused", "SessionEnded"]
    );
}

#[test]
fn a_stop_keeps_its_time_after_the_run_started_and_the_title_alarm_asks_again() {
    let starting = then(
        resting(),
        vec![
            wanted_ev(1, StartWhy::First),
            made_ev(1),
            StopAsked {
                run: run_name(1),
                until: at(50),
            }
            .into(),
            started_ev(1, "c"),
        ],
    );
    assert_eq!(
        names(&s(starting).alarm_at("runner", at(50))),
        ["RunnerEndWanted"]
    );
    let wanted = then(
        titled_run(),
        vec![
            TitleWanted {
                beginning: "x".into(),
            }
            .into(),
            TitleCalled { until: at(900) }.into(),
        ],
    );
    // The model gave no answer in time: that try fails for good, and the model is not asked for ever.
    let events = s(wanted.clone()).alarm_at("title", at(900));
    assert!(matches!(&events[..], [SessionEvent::TitleFailed(f)] if f.never));
    assert!(!s(then(wanted.clone(), events)).title_wanted());
    let failed = then(
        wanted,
        vec![TitleFailed {
            why: "w".into(),
            never: false,
            again: at(1500),
        }
        .into()],
    );
    assert_eq!(
        names(&s(failed.clone()).alarm_at("title", at(1500))),
        ["TitleWanted"]
    );
    assert_eq!(s(failed).alarm_at("title", at(1400)), vec![]);
}

// ---- the traces of the reviews (time-2 N2 and N3, time-4 section 2, cut C1 to C3)

#[test]
fn the_four_of_the_first_start_and_the_yes_are_kept_for_the_second_start() {
    // time-2 N2: a session opened with none of them keeps what its first start made, for every later start.
    let mut opened = SessionOpened {
        opening: opening(Kind::Child),
        setup: Setup::default(),
        yes: false,
        may_miss: false,
        sleeps: false,
        run_goes_on: String::new(),
        request: String::new(),
    };
    opened.setup = Setup::default();
    let launch = Launch {
        run: run_name(1),
        waits: waits(),
        program: "claude".into(),
        model: "A".into(),
        effort: "high".into(),
        permissions: "p".into(),
        ..bare_launch()
    };
    let given = vec![
        opened.into(),
        StartWanted {
            for_message: true,
            again: false,
            run: run_name(1),
            why: StartWhy::Message,
            opening: opening(Kind::Child),
            setup: Setup::default(),
            yes: true,
            may_miss: true,
            conversation: String::new(),
            resumes_cut_turn: false,
            until: at(1),
        }
        .into(),
        StartMade {
            again: false,
            launch,
            until: at(2),
        }
        .into(),
        started_ev(1, "c"),
    ];
    let mut f = ended_fact(1, Ending::Killed, 100);
    f.turn_cut = true;
    let (events, state) = after(given, f);
    assert_eq!(names(&events), ["RunEnded"]);
    let restart = state.alarm_at("restart", at(105));
    let SessionEvent::StartWanted(w) = &restart[0] else {
        panic!()
    };
    assert_eq!(
        (
            w.setup.model.as_str(),
            w.setup.program.as_str(),
            w.yes,
            w.may_miss
        ),
        ("A", "claude", true, true)
    );
}

#[test]
fn a_stop_that_crosses_a_typed_clear_stops_the_run_in_either_order() {
    // time-4 section 2: the opening that comes first records the stop, and the run that is taken over after it is stopped, too.
    let mut cmd = open_cmd(Kind::Child, OpensAs::Sleeping);
    cmd.run_goes_on = run_name(1);
    let first_open = s(vec![]).open(&cmd, at(0)).unwrap();
    assert_eq!(names(&first_open), ["SessionOpened", "StopAsked"]);
    let after_take_over = s(then(first_open, vec![]));
    assert_eq!(
        (after_take_over.phase_name(), after_take_over.sleeps()),
        ("running", true)
    );
    // The run is taken over first: the session is opened by the fact, and the opening that follows stops the run that lives.
    let taken = s(vec![]).run_taken_over(&RecordRunTakenOver {
        run: run_name(1),
        conversation: "c".into(),
        opening: opening(Kind::Child),
        setup: setup(),
    });
    let open_after = s(taken.clone()).open(&cmd, at(0)).unwrap();
    assert_eq!(names(&open_after), ["StopAsked"]);
}

#[test]
fn a_late_end_of_an_old_run_and_a_healthy_start_are_not_taken_for_a_lost_runner() {
    // The owner's word of 30 December: a run is looked at from the moment its runner holds the lock, so a runner that is gone in the
    // starting phase is lost, and the daemon sees to it that a runner that has not come yet is not told as gone. The id of the
    // conversation of a lost run is kept.
    let starting = then(resting(), vec![wanted_ev(1, StartWhy::First), made_ev(1)]);
    assert_eq!(
        names(&s(starting.clone()).runner_gone(&RecordRunnerGone { run: run_name(1) }, at(0))),
        ["RunnerLost"]
    );
    let lost = then(
        starting,
        vec![RunnerLost {
            again: false,
            run: run_name(1),
            until: at(70),
        }
        .into()],
    );
    let events = s(lost.clone()).run_started(&RecordRunStarted {
        run: run_name(1),
        conversation: "kept".into(),
    });
    assert_eq!(names(&events), ["RunStarted"]);
    let mut f = ended_fact(1, Ending::RunnerLost, 100);
    f.turn_cut = true;
    let (_, state) = after(then(lost, events), f);
    let restart = state.alarm_at("restart", state.planned().unwrap_or(at(0)));
    assert!(matches!(&restart[..], [SessionEvent::StartWanted(w)] if w.conversation == "kept"));
}

// ---- the table "The fold, step by step"

#[test]
fn the_fold_of_a_child_that_crashes_once_and_goes_on_is_the_one_of_the_page() {
    let mut events = vec![
        opened_ev(Kind::Child, false),
        wanted_ev(1, StartWhy::Message),
    ];
    let r = s(events.clone());
    assert_eq!(
        (r.for_message(), r.phase_name(), r.ends_in_a_row()),
        (true, "making", 0)
    );
    events.extend([made_ev(1), started_ev(1, "c1")]);
    assert_eq!(
        (
            s(events.clone()).phase_name(),
            s(events.clone()).ends_in_a_row()
        ),
        ("running", 0)
    );
    events.push(
        RunnerLost {
            again: false,
            run: run_name(1),
            until: at(70),
        }
        .into(),
    );
    assert_eq!(s(events.clone()).phase_name(), "settling");
    let mut f = ended_fact(1, Ending::RunnerLost, 14);
    f.turn_cut = true;
    f.left = true;
    events.extend(s(events.clone()).run_ended_when(&f));
    let r = s(events.clone());
    assert_eq!(
        (r.phase_name(), r.ends_in_a_row(), r.planned()),
        ("waiting", 1, Some(at(19)))
    );
    events.extend(r.alarm_at("restart", at(19)));
    events.extend([made_ev(2), started_ev(2, "c1")]);
    let r = s(events.clone());
    assert_eq!(
        (r.run(), r.phase_name(), r.for_message(), r.ends_in_a_row()),
        ("brisk-copper-moth.2.2", "running", true, 1)
    );
    // A completed turn in that run answers the start for the message, and the ends in a row begin again with this one.
    let mut done = ended_fact(2, Ending::Exited, 300);
    done.turn_completed = true;
    events.extend(s(events.clone()).run_ended_when(&done));
    let r = s(events);
    assert_eq!((r.for_message(), r.ends_in_a_row()), (false, 1));
}

// ---- the generated handlers go the same way as the decisions, and the refusals have words

#[test]
fn the_generated_trait_returns_what_the_decision_records() {
    let ctx = Context::default();
    let r = s(resting());
    let emits = r.start_session(&message_cmd(""), &ctx).unwrap();
    assert!(matches!(emits, StartSessionEmits::Each(v) if v.len() == 1));
}

#[test]
fn the_catalog_has_a_message_for_every_refusal_and_no_other() {
    assert_eq!(
        angzarr_embedded::coded_diagnostic::catalog::check(EN_US.0, EN_US.1, &diagnostic_samples()),
        vec![]
    );
}

// ---- the review of 29 December: each finding by its number

fn unsettled_given_up() -> Vec<SessionEvent> {
    then(
        running(),
        vec![
            RunnerLost {
                again: false,
                run: run_name(1),
                until: at(70),
            }
            .into(),
            SessionGivenUp {
                run: run_name(1),
                since: at(0),
                tries: 0,
                cause: Cause::Crash,
                why: GiveUpWhy::OldAgentRuns,
                r#where: "pid 7".into(),
            }
            .into(),
        ],
    )
}

#[test]
fn finding_1_a_take_over_after_the_opening_with_the_run_is_recorded_and_a_repeat_of_it_is_not() {
    let opened_with_run = SessionOpened {
        opening: opening(Kind::Child),
        setup: setup(),
        yes: false,
        may_miss: false,
        sleeps: false,
        run_goes_on: run_name(1),
        request: String::new(),
    };
    let fact = RecordRunTakenOver {
        run: run_name(1),
        conversation: "c2".into(),
        opening: opening(Kind::Child),
        setup: setup(),
    };
    let r = s(vec![opened_with_run.into()]);
    let events = r.run_taken_over(&fact);
    assert_eq!(names(&events), ["RunTakenOver"]);
    assert_eq!(
        s(then(vec![], events.clone())).run_taken_over(&fact),
        vec![]
    );
}

#[test]
fn finding_2_what_is_told_late_makes_its_start_time_from_the_moment_of_telling() {
    let mut f = ended_fact(1, Ending::Upgrade, 100);
    f.turn_cut = false;
    let events = s(running()).run_ended(&f, at(100 + 3 * 3600));
    let SessionEvent::StartWanted(w) = &events[1] else {
        panic!()
    };
    assert_eq!(w.until, at(100 + 3 * 3600 + 120));
    let planned = then(running(), vec![crashed_ev(1, 100, 105)]);
    let events = s(planned).alarm("restart", at(105), at(105 + 3 * 3600));
    assert!(
        matches!(&events[0], SessionEvent::StartWanted(w) if w.until == at(105 + 3 * 3600 + 120))
    );
}

#[test]
fn finding_3_a_clear_or_a_close_of_a_run_that_could_not_be_settled_ends_the_session_when_it_ends() {
    for (wait, how) in [
        (ClearAsked { run: run_name(1) }.into(), EndHow::Cleared),
        (
            EndAsked {
                run: run_name(1),
                until: at(9),
            }
            .into(),
            EndHow::Closed,
        ),
    ] {
        let given = then(unsettled_given_up(), vec![wait]);
        let (events, state) = after(given, ended_fact(1, Ending::RunnerLost, 100));
        assert_eq!(names(&events), ["RunEnded", "SessionEnded"]);
        assert!(matches!(&events[1], SessionEvent::SessionEnded(e) if e.how == how));
        assert!(state.is_over());
    }
}

#[test]
fn finding_4_a_stop_over_a_clear_leaves_the_clear_waited_for() {
    let given = then(
        running(),
        vec![
            ClearAsked { run: run_name(1) }.into(),
            StopAsked {
                run: run_name(1),
                until: at(9),
            }
            .into(),
        ],
    );
    let (events, _) = after(given, ended_fact(1, Ending::Stopped, 100));
    assert_eq!(names(&events), ["RunEnded", "SessionEnded"]);
}

#[test]
fn finding_5_a_resume_while_the_run_is_being_stopped_is_awaited_and_starts_when_it_has_ended() {
    let stopped = then(
        running(),
        vec![StopAsked {
            run: run_name(1),
            until: at(9),
        }
        .into()],
    );
    let events = s(stopped.clone())
        .start(&start_cmd(StartWhy::Resume), at(1))
        .unwrap();
    assert_eq!(names(&events), ["StartAwaited"]);
    let (events, _) = after(then(stopped, events), ended_fact(1, Ending::Stopped, 100));
    assert_eq!(names(&events), ["RunEnded", "StartWanted"]);
}

#[test]
fn finding_5_a_message_for_a_run_that_is_being_stopped_waits_for_its_end_and_starts_the_next_run() {
    let stopped = then(
        running(),
        vec![StopAsked {
            run: run_name(1),
            until: at(9),
        }
        .into()],
    );
    let events = s(stopped).start(&message_cmd(""), at(1)).unwrap();
    assert_eq!(names(&events), ["StartAwaited"]);
}

#[test]
fn finding_6_a_stop_or_a_close_in_settling_leaves_the_time_for_settling() {
    let settling = then(
        running(),
        vec![RunnerLost {
            again: false,
            run: run_name(1),
            until: at(70),
        }
        .into()],
    );
    let stopped = then(
        settling.clone(),
        vec![StopAsked {
            run: run_name(1),
            until: at(20),
        }
        .into()],
    );
    assert!(
        matches!(&s(stopped).alarm("runner", at(70), at(70))[..], [SessionEvent::RunnerEndWanted(e)] if e.why == RunnerEndWhy::DoesNotSettle)
    );
    let closed = then(
        settling,
        vec![EndAsked {
            run: run_name(1),
            until: at(30),
        }
        .into()],
    );
    assert_eq!(
        names(&s(closed).alarm("runner", at(70), at(70))),
        ["RunnerEndWanted"]
    );
}

#[test]
fn finding_7_a_title_wanted_after_one_set_by_hand_can_be_set_by_the_program_and_the_model_is_asked_once(
) {
    let by_hand = then(
        resting(),
        vec![TitleSet {
            title: "mine".into(),
            by: TitleBy::Person,
        }
        .into()],
    );
    let wanted = then(
        by_hand.clone(),
        s(by_hand)
            .retitle(&Retitle {
                title: String::new(),
                model_set: true,
            })
            .unwrap(),
    );
    let events = s(wanted).title_fact(&RecordTitle {
        title: "new".into(),
        by: TitleBy::Ctxloom,
    });
    assert_eq!(names(&events), ["TitleSet"]);
}

#[test]
fn finding_9_a_message_of_a_child_starts_a_session_that_rests_and_is_awake() {
    let events = s(resting()).start(&message_cmd(""), at(0)).unwrap();
    assert_eq!(names(&events), ["StartWanted"]);
}

#[test]
fn finding_14_commands_to_a_session_that_was_never_opened_are_refused() {
    let r = s(vec![]);
    assert_eq!(
        r.start(&message_cmd(""), at(0)),
        Err(SessionIsOver {}.into())
    );
    assert_eq!(
        r.start(&start_cmd(StartWhy::Resume), at(0)),
        Err(SessionIsOver {}.into())
    );
    assert_eq!(r.stop(&StopSession { until: at(0) }), Err(SessionIsOver {}));
    assert_eq!(r.clear(at(0)), Err(SessionIsOver {}));
    assert_eq!(
        r.end(&EndSession { until: at(0) }, at(0)),
        Err(SessionIsOver {})
    );
}

#[test]
fn a_clear_after_runs_that_died_leaves_nothing_with_the_session_to_hand_on() {
    // The session holds no message: a clear with no run ends it, and the worker has all that is owed.
    let mut f = ended_fact(1, Ending::Killed, 100);
    f.turn_cut = true;
    f.left = true;
    let (_, state) = after(running(), f);
    let ended = state.clear(at(0)).unwrap();
    assert_eq!(names(&ended), ["ClearAsked", "SessionEnded"]);
}

#[test]
fn a_limit_that_names_no_time_takes_the_growing_wait_and_not_a_start_at_once() {
    let f = ended_fact(1, Ending::Limit, 100);
    let (events, _) = after(running(), f);
    let SessionEvent::RunEnded(e) = &events[0] else {
        panic!()
    };
    assert!(
        e.plans && e.next_try == at(105),
        "5 s, the first wait, and not the epoch"
    );
}

#[test]
fn something_left_with_a_run_that_was_stopped_is_owed_when_a_message_wakes_the_session_after_it() {
    let given = then(
        running(),
        vec![
            StopAsked {
                run: run_name(1),
                until: at(9),
            }
            .into(),
            StartAwaited {
                why: StartWhy::Message,
                yes: false,
                may_miss: false,
                for_message: true,
            }
            .into(),
        ],
    );
    let mut f = ended_fact(1, Ending::Stopped, 100);
    f.left = true;
    let (events, _) = after(given, f);
    assert_eq!(names(&events), ["RunEnded", "StartWanted"]);
}

#[test]
fn what_the_inbox_reads_is_a_code_and_never_a_sentence() {
    let launch_failed = then(resting(), vec![wanted_ev(1, StartWhy::First)]);
    let events = s(launch_failed).alarm("runner", at(120), at(120));
    assert!(
        matches!(&events[0], SessionEvent::StartRefused(r) if r.why == RefusedWhy::StartNotMade)
    );
}

// ---- SESSION-START-001: an alarm that comes late is no evidence that nothing happened

fn made_again(n: u32, until: i64) -> SessionEvent {
    StartMade::once_more(&run_name(n), at(until)).into()
}

fn lost_ev(until: i64, again: bool) -> SessionEvent {
    RunnerLost {
        run: run_name(1),
        until: at(until),
        again,
    }
    .into()
}

fn starting() -> Vec<SessionEvent> {
    then(resting(), vec![wanted_ev(1, StartWhy::First), made_ev(1)])
}

#[test]
fn a_start_that_has_not_been_reported_begins_its_time_anew_when_its_alarm_is_more_than_10_seconds_late(
) {
    // The start's time ended at 240; the alarm comes at 251, with only the run and the later end.
    let events = s(starting()).alarm("runner", at(240), at(251));
    assert_eq!(events, vec![made_again(1, 371)]);
    // Exactly 10 seconds is on time: the time is really over.
    let on_time = s(starting()).alarm("runner", at(240), at(250));
    assert!(
        matches!(&on_time[..], [SessionEvent::RunnerEndWanted(e)] if e.why == RunnerEndWhy::DidNotStart)
    );
}

#[test]
fn the_start_that_is_made_once_more_changes_nothing_but_its_end() {
    let once_more = s(then(starting(), vec![made_again(1, 371)]));
    let new_end = s(then(
        resting(),
        vec![
            wanted_ev(1, StartWhy::First),
            StartMade {
                launch: Launch {
                    run: run_name(1),
                    waits: waits(),
                    ..bare_launch()
                },
                until: at(371),
                again: false,
            }
            .into(),
        ],
    ));
    assert_eq!(once_more, new_end);
}

#[test]
fn the_same_alarm_twice_and_a_report_after_the_new_end_record_nothing_more() {
    let renewed = s(then(starting(), vec![made_again(1, 371)]));
    assert_eq!(
        renewed.alarm("runner", at(240), at(260)),
        vec![],
        "the second names an end that the fold has left behind"
    );
    // The new end passes with the daemon here: the runner is ended.
    let events = renewed.alarm("runner", at(371), at(372));
    assert!(
        matches!(&events[..], [SessionEvent::RunnerEndWanted(e)] if e.why == RunnerEndWhy::DidNotStart)
    );
    // And away again past it: the time begins anew once more.
    assert_eq!(
        renewed.alarm("runner", at(371), at(5000)),
        vec![made_again(1, 5120)]
    );
}

#[test]
fn the_report_before_or_after_the_start_made_once_more_ends_the_wait_as_usual() {
    let before = then(starting(), vec![started_ev(1, "c1")]);
    assert_eq!(s(before).alarm("runner", at(240), at(251)), vec![]);
    let after = then(starting(), vec![made_again(1, 371), started_ev(1, "c1")]);
    assert_eq!(s(after.clone()).alarm("runner", at(371), at(372)), vec![]);
    assert_eq!(s(after).phase_name(), "running");
}

#[test]
fn a_stop_meanwhile_does_not_begin_its_time_anew() {
    let stopped = then(
        starting(),
        vec![StopAsked {
            run: run_name(1),
            until: at(250),
        }
        .into()],
    );
    let events = s(stopped).alarm("runner", at(250), at(900));
    assert!(
        matches!(&events[..], [SessionEvent::RunnerEndWanted(e)] if e.why == RunnerEndWhy::DidNotStop),
        "{events:?}"
    );
}

#[test]
fn a_start_that_is_being_made_begins_anew_and_a_second_time_changes_nothing_else() {
    let making = then(resting(), vec![wanted_ev(1, StartWhy::First)]);
    let events = s(making.clone()).alarm("runner", at(120), at(500));
    let again = StartWanted::once_more(&run_name(1), at(620));
    assert_eq!(events, vec![again.clone().into()]);
    let renewed = s(then(making.clone(), events));
    assert_eq!(renewed.phase_name(), "making", "nothing but the end moved");
    assert_eq!(renewed.run(), run_name(1));
    assert_eq!(renewed.alarm("runner", at(120), at(130)), vec![]);
    // The maker's own answer still counts, and the page's refusal still comes on time.
    assert_eq!(
        names(&s(making).alarm("runner", at(120), at(130))),
        ["StartRefused"]
    );
    assert_eq!(
        names(&renewed.alarm("runner", at(620), at(621))),
        ["StartRefused"]
    );
}

#[test]
fn a_run_that_is_settled_begins_anew_and_the_second_time_counts_no_loss() {
    let settling = then(running(), vec![lost_ev(70, false)]);
    let events = s(settling.clone()).alarm("runner", at(70), at(500));
    assert_eq!(events, vec![lost_ev(560, true)]);
    // One loss is counted and stays one: the third would give the session up.
    let renewed = then(settling, vec![lost_ev(560, true), lost_ev(1000, true)]);
    let gone = s(renewed).runner_gone(&RecordRunnerGone { run: run_name(1) }, at(1100));
    assert_eq!(names(&gone), ["RunnerLost"], "{gone:?}");
}

#[test]
fn a_clear_that_waits_does_not_begin_the_time_of_a_start_anew() {
    let clearing = then(starting(), vec![ClearAsked { run: run_name(1) }.into()]);
    let events = s(clearing).alarm("runner", at(240), at(900));
    assert!(
        matches!(&events[..], [SessionEvent::RunnerEndWanted(e)] if e.why == RunnerEndWhy::DidNotStart),
        "{events:?}"
    );
}
