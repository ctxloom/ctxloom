//! Messages to a worker: whom they start, what waits, and what is posted to a run that lives.

use crate::domain::*;
use crate::testing::*;
use words::domain::{Ending, TurnEnd, Way};

fn refusal<R: std::any::Any + Clone>(told: Told) -> R {
    told.expect_err("refused")
        .rejection::<R>()
        .expect("its own typed refusal")
        .clone()
}

/// A child whose first run ended on its own after it answered: idle, nothing due.
fn idle() -> World {
    let mut w = World::working();
    w.fact(turn_done(RUN1, &["t1"], words::domain::TurnEnd::Answered));
    w.fact(ended(RUN1, Ending::Exited, 100));
    w
}

/// A child that was stopped.
fn stopped() -> World {
    let mut w = World::working();
    w.fact(turn_done(RUN1, &["t1"], TurnEnd::Answered));
    w.cmd(stop(person())).expect("stopped");
    w.fact(ended(RUN1, Ending::Stopped, 100));
    w
}

#[test]
fn a_message_to_a_run_that_lives_is_posted_to_it() {
    let mut w = World::working();
    let events = w.cmd(send("m1", Way::Steer, person())).expect("accepted");
    assert_eq!(names(&events), ["MessageAccepted"]);
    let WorkerEvent::MessageAccepted(accepted) = &events[0] else {
        panic!()
    };
    assert_eq!(accepted.run, RUN1, "posted to the run that lives");
    assert_eq!(accepted.text.id, "m1");
    assert_eq!(accepted.text.way, Way::Steer);
}

#[test]
fn the_same_id_is_the_same_message_and_changes_nothing() {
    let mut w = World::working();
    w.cmd(send("m1", Way::Wake, person())).expect("accepted");
    let again = w.cmd(send("m1", Way::Wake, person())).expect("accepted");
    assert!(again.is_empty(), "{again:?}");
}

#[test]
fn an_idle_child_starts_again_with_its_next_message() {
    let mut w = idle();
    let events = w
        .cmd(send("m1", Way::Wake, agent("someone-else")))
        .expect("accepted");
    assert_eq!(names(&events), ["MessageAccepted", "RunWished"]);
    let WorkerEvent::RunWished(wished) = &events[1] else {
        panic!()
    };
    assert_eq!(
        (wished.run.as_str(), wished.why, wished.resume.as_str()),
        (RUN2, Wish::Message, "conv-1")
    );
}

#[test]
fn a_stopped_child_starts_for_its_person_and_its_orchestrator_and_for_nobody_else() {
    for (caller, starts) in [
        (person(), true),
        (agent(BOSS), true),
        (agent("someone-else"), false),
    ] {
        let mut w = stopped();
        let events = w
            .cmd(send("m1", Way::Wake, caller.clone()))
            .expect("accepted");
        let expected: &[&str] = if starts {
            &["MessageAccepted", "RunWished"]
        } else {
            &["MessageAccepted"]
        };
        assert_eq!(names(&events), expected, "{caller:?}");
    }
}

#[test]
fn what_waits_for_a_stopped_child_is_given_when_it_is_resumed() {
    let mut w = stopped();
    w.cmd(send("m1", Way::Wake, agent("someone-else")))
        .expect("accepted");
    assert_eq!(w.state().mail.waiting().len(), 1);
    let events = w.cmd(ResumeWorker { times: times() }).expect("resumed");
    assert_eq!(names(&events), ["RunWished"]);
    assert_eq!(
        w.state().mail.waiting().len(),
        1,
        "it waits for the run that was wished, which fetches it"
    );
}

#[test]
fn a_worker_that_a_person_types_into_is_started_by_a_resume_alone() {
    let mut w = World::new();
    w.cmd(open_terminal()).expect("opened");
    w.fact(connected(RUN1));
    w.cmd(stop(person())).expect("stopped");
    w.fact(ended(RUN1, Ending::Stopped, 100));
    let events = w.cmd(send("m1", Way::Wake, person())).expect("accepted");
    assert_eq!(names(&events), ["MessageAccepted", "TitleWanted"]);
    let events = w.cmd(ResumeWorker { times: times() }).expect("resumed");
    assert_eq!(names(&events), ["RunWished"]);
}

#[test]
fn a_message_that_comes_while_a_restart_is_due_waits_for_it() {
    let mut w = World::working();
    w.fact(ended(RUN1, Ending::Killed, 100));
    assert!(w.state().due.is_some());
    let events = w.cmd(send("m1", Way::Wake, person())).expect("accepted");
    assert_eq!(names(&events), ["MessageAccepted"]);
}

#[test]
fn a_worker_that_was_given_up_starts_as_a_stopped_one_does() {
    let mut w = World::working();
    // The first crash is long ago: the next one is past the time of giving up.
    w.fact(ended(RUN1, Ending::Killed, 100));
    w.fact(alarm("restart", 105));
    w.fact(ended(RUN2, Ending::Killed, 100 + 3600));
    assert!(w.state().given_up, "{:?}", names(&w.events()));
    let events = w
        .cmd(send("m1", Way::Wake, agent("someone-else")))
        .expect("accepted");
    assert_eq!(names(&events), ["MessageAccepted"]);
    let events = w.cmd(send("m2", Way::Wake, agent(BOSS))).expect("accepted");
    assert_eq!(names(&events), ["MessageAccepted", "RunWished"]);
    assert!(!w.state().given_up);
}

#[test]
fn a_closed_worker_takes_no_message_and_no_resume() {
    let mut w = idle();
    w.cmd(CloseWorker {
        caller: person(),
        stop_by: at(1_000),
        call: String::new(),
        family: String::new(),
    })
    .expect("closed");
    let shut: IsClosed = refusal(w.cmd(send("m1", Way::Wake, person())));
    assert_eq!(shut.worker, WORKER);
    let shut: IsClosed = refusal(w.cmd(ResumeWorker { times: times() }));
    assert_eq!(shut.worker, WORKER);
}

#[test]
fn a_worker_that_was_never_opened_is_refused_by_name() {
    let mut w = World::new();
    let no: NoSuchWorker = refusal(w.cmd(send("m1", Way::Wake, person())));
    assert_eq!(no.worker, "");
    let _: NoSuchWorker = refusal(w.cmd(ResumeWorker { times: times() }));
    let _: NoSuchWorker = refusal(w.cmd(stop(person())));
}

#[test]
fn a_resume_of_a_worker_in_use_says_since_when_and_how() {
    let mut w = World::working();
    let in_use: WorkerInUse = refusal(w.cmd(ResumeWorker { times: times() }));
    assert_eq!(
        (
            in_use.worker.as_str(),
            in_use.kind,
            in_use.orchestrator.as_str()
        ),
        (WORKER, Kind::Child, BOSS)
    );
    assert_ne!(in_use.since, angzarr_embedded::Timestamp::UNIX_EPOCH);
}

#[test]
fn a_resume_goes_on_in_the_conversation_and_gives_the_crashed_messages_again() {
    let mut w = World::working();
    w.fact(ended(RUN1, Ending::Killed, 100));
    let events = w.cmd(ResumeWorker { times: times() }).expect("resumed");
    let WorkerEvent::RunWished(wished) = &events[0] else {
        panic!()
    };
    assert_eq!(
        (wished.why, wished.resume.as_str()),
        (Wish::Resumed, "conv-1")
    );
    assert_eq!(wished.again, ["t1"]);
    assert!(w.state().due.is_none(), "the restart that was due is void");
}

#[test]
fn the_times_of_a_command_are_kept_when_they_changed() {
    let mut w = World::working();
    let mut cmd = send("m1", Way::Wake, person());
    cmd.times.give_up_after = secs(7200);
    let events = w.cmd(cmd).expect("accepted");
    assert_eq!(names(&events), ["TimesSet", "MessageAccepted"]);
    let events = w.cmd(send("m2", Way::Wake, person())).expect("accepted");
    assert_eq!(
        names(&events)[0],
        "TimesSet",
        "back to the ones of the later command"
    );
    let events = w.cmd(send("m3", Way::Wake, person())).expect("accepted");
    assert_eq!(
        names(&events),
        ["MessageAccepted"],
        "unchanged times are no event"
    );
}

/// A message that was posted to a run that then ended is refused by that run (it is over), and the refusal is answered with
/// nothing: the worker never hears of it. The message waits all the same, and the next run is given it, whichever of the two,
/// the run's end and the refusal, the worker learns of first (the refusal leaves nothing to learn).
#[test]
fn a_message_posted_to_a_run_that_ended_waits_for_the_next_run() {
    let mut w = World::working();
    w.cmd(send("m2", Way::Wake, person())).expect("accepted");
    w.fact(ended(RUN1, Ending::Killed, 100));
    w.fact(alarm("restart", 105));
    let state = w.state();
    let waiting: Vec<String> = state
        .mail
        .waiting()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert!(waiting.contains(&"m2".to_string()), "{waiting:?}");
    let wished = w
        .events()
        .into_iter()
        .rev()
        .find_map(|e| match e {
            WorkerEvent::RunWished(w) => Some(w),
            _ => None,
        })
        .expect("a run was wished");
    assert_eq!(wished.run, RUN2);
    assert_eq!(
        wished.again,
        ["t1"],
        "what was given and not answered is given again"
    );
}
