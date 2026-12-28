//! The worker names its runs, learns its conversation from the agent, and takes a finished turn of any of its runs.

use crate::domain::*;
use crate::testing::*;
use words::domain::{Ending, TurnEnd, Way};

fn wished(events: &[WorkerEvent]) -> RunWished {
    events
        .iter()
        .find_map(|e| match e {
            WorkerEvent::RunWished(w) => Some(w.clone()),
            _ => None,
        })
        .expect("a run is wished")
}

fn again(w: &World) -> Vec<String> {
    w.state().again.iter().map(ToString::to_string).collect()
}

#[test]
fn the_worker_names_every_run_by_its_own_name_and_a_count_whoever_wishes_it() {
    let mut w = World::new();
    assert_eq!(wished(&w.cmd(open_child()).expect("opened")).run, RUN1);
    w.fact(connected(RUN1));
    w.fact(ended(RUN1, Ending::Killed, 100));
    assert_eq!(
        wished(&w.fact(alarm("restart", 105))).run,
        RUN2,
        "by the alarm"
    );
    w.fact(ended(RUN2, Ending::Stopped, 200));
    assert_eq!(
        wished(&w.cmd(ResumeWorker { times: times() }).expect("resumed")).run,
        RUN3,
        "by a resume"
    );
    w.fact(ended(RUN3, Ending::Stopped, 300));
    let events = w.cmd(send("m1", Way::Wake, person())).expect("accepted");
    assert_eq!(wished(&events).run, run(4), "by a message");
}

#[test]
fn two_workers_never_name_the_same_run() {
    let mut a = World::new();
    let mut b = World::new();
    let other = OpenWorker {
        name: "amber-quiet-heron".to_string(),
        ..open_child()
    };
    let first = wished(&a.cmd(open_child()).expect("opened")).run;
    let second = wished(&b.cmd(other).expect("opened")).run;
    assert_ne!(first, second);
}

#[test]
fn a_name_that_would_make_an_id_ambiguous_is_refused() {
    for bad in ["", "amber.2", "Amber Quiet"] {
        let told = World::new().cmd(OpenWorker {
            name: bad.to_string(),
            ..open_child()
        });
        let refused = told.expect_err("refused");
        let name = refused.rejection::<BadName>().expect("its own refusal");
        assert_eq!(name.name, bad);
    }
}

#[test]
fn a_run_that_is_killed_after_its_agent_started_is_resumed_in_that_conversation() {
    let mut w = World::working();
    w.fact(ended(RUN1, Ending::Killed, 100));
    let events = w.fact(alarm("restart", 105));
    let wish = wished(&events);
    assert_eq!(wish.resume, "conv-1");
    assert_eq!(wish.again, ["t1"]);
}

#[test]
fn a_run_that_is_killed_before_its_agent_started_begins_anew_with_everything_given_again() {
    let mut w = World::new();
    w.cmd(open_child()).expect("opened");
    w.fact(connected(RUN1));
    w.fact(handed(RUN1, "t1"));
    let events = w.fact(gone(RUN1, 100));
    assert_eq!(names(&events), ["RunEnded", "RestartDue"]);
    let wish = wished(&w.fact(alarm("restart", 105)));
    assert_eq!(wish.resume, "", "no conversation was ever learnt");
    assert_eq!(wish.again, ["t1"]);
}

#[test]
fn a_conversation_that_changed_after_a_clear_is_the_one_that_stands() {
    let mut w = World::working();
    assert!(
        w.fact(started(RUN1, "conv-1")).is_empty(),
        "the same conversation is nothing new"
    );
    assert_eq!(names(&w.fact(started(RUN1, "conv-2"))), ["AgentStarted"]);
    w.fact(ended(RUN1, Ending::Killed, 100));
    assert_eq!(wished(&w.fact(alarm("restart", 105))).resume, "conv-2");
}

#[test]
fn an_agent_that_started_in_a_run_that_is_not_the_present_one_says_nothing() {
    let mut w = World::working();
    assert!(w.fact(started("brisk-copper-moth.9", "conv-9")).is_empty());
    assert!(w.fact(started("other-worker.1", "conv-9")).is_empty());
    w.fact(ended(RUN1, Ending::Killed, 100));
    assert!(w.fact(started(RUN1, "conv-9")).is_empty(), "after its end");
}

/// A crash with "m1" given and not answered: "m1" is to be given again.
fn crashed_with_m1() -> World {
    let mut w = World::working();
    w.cmd(send("m1", Way::Wake, person())).expect("accepted");
    w.fact(handed(RUN1, "m1"));
    w.fact(turn_done(RUN1, &["t1"], TurnEnd::Answered));
    w.fact(ended(RUN1, Ending::Killed, 100));
    w
}

#[test]
fn a_turn_that_the_dead_run_could_not_send_reaches_the_transcript_and_is_not_given_again() {
    let mut w = crashed_with_m1();
    assert_eq!(again(&w), ["m1"]);
    // The next runner sends it, before any run was wished with "m1".
    let events = w.fact(turn_done(RUN1, &["m1"], TurnEnd::Answered));
    assert_eq!(names(&events), ["TurnDone"]);
    assert!(again(&w).is_empty());
    assert!(wished(&w.fact(alarm("restart", 105))).again.is_empty());
}

#[test]
fn a_turn_that_comes_after_the_message_was_given_again_leaves_it_so() {
    let mut w = crashed_with_m1();
    let wish = wished(&w.fact(alarm("restart", 105)));
    assert_eq!(wish.again, ["m1"]);
    // The runner of the new run is there: the order of what it is given may have been made.
    w.fact(connected(RUN2));
    let events = w.fact(turn_done(RUN1, &["m1"], TurnEnd::Answered));
    assert_eq!(names(&events), ["TurnDone"], "still the transcript's");
    w.fact(handed(RUN2, "m1"));
    w.fact(ended(RUN2, Ending::Killed, 200));
    assert_eq!(again(&w), ["m1"], "it was given again, and goes on being");
}

#[test]
fn a_turn_of_a_run_that_is_not_this_workers_is_nothing() {
    let mut w = crashed_with_m1();
    assert!(w
        .fact(turn_done("other-worker.1", &["m1"], TurnEnd::Answered))
        .is_empty());
    assert!(
        w.fact(turn_done(&run(7), &["m1"], TurnEnd::Answered))
            .is_empty(),
        "a run that was never wished"
    );
    assert!(w
        .fact(turn_done("brisk-copper-moth.0", &["m1"], TurnEnd::Answered))
        .is_empty());
    assert_eq!(again(&w), ["m1"]);
}

#[test]
fn a_message_says_in_its_acceptance_which_run_it_is_posted_to() {
    let mut w = World::working();
    let events = w.cmd(send("m1", Way::Wake, person())).expect("accepted");
    let WorkerEvent::MessageAccepted(accepted) = &events[0] else {
        panic!()
    };
    assert_eq!(accepted.run, RUN1);
    w.cmd(stop(person())).expect("stopped");
    let events = w.cmd(send("m2", Way::Wake, person())).expect("accepted");
    let WorkerEvent::MessageAccepted(accepted) = &events[0] else {
        panic!()
    };
    assert_eq!(
        accepted.run, "",
        "a run that is being stopped is posted nothing"
    );
    w.fact(ended(RUN1, Ending::Stopped, 100));
    let events = w
        .cmd(send("m3", Way::Wake, agent("other")))
        .expect("accepted");
    let WorkerEvent::MessageAccepted(accepted) = &events[0] else {
        panic!()
    };
    assert_eq!(accepted.run, "", "it waits for the run that fetches it");
}

#[test]
fn the_task_of_a_new_worker_waits_for_its_first_run() {
    let events = World::new().cmd(open_child()).expect("opened");
    let WorkerEvent::MessageAccepted(accepted) = &events[1] else {
        panic!()
    };
    assert_eq!(accepted.run, "");
}

#[test]
fn a_message_accepted_before_the_runner_has_started_is_posted_to_the_run_that_was_wished() {
    let mut w = World::new();
    w.cmd(open_child()).expect("opened");
    let events = w.cmd(send("m1", Way::Wake, person())).expect("accepted");
    let WorkerEvent::MessageAccepted(accepted) = &events[0] else {
        panic!()
    };
    assert_eq!(
        accepted.run, RUN1,
        "the run is wished and has not begun: it takes the post, and its texts may hold it too"
    );
}

/// An interrupt that was handed over before the cut turn's end was told is not in the conversation: if the agent dies, it is given again.
#[test]
fn an_interrupt_handed_over_before_the_cut_turn_was_told_is_given_again_when_the_agent_dies() {
    let mut w = World::working();
    w.cmd(send("m1", Way::Interrupt, person()))
        .expect("accepted");
    w.fact(handed(RUN1, "m1"));
    w.fact(turn_done(RUN1, &["t1"], TurnEnd::Cut));
    w.fact(ended(RUN1, Ending::Killed, 100));
    assert_eq!(again(&w), ["m1"]);
}
