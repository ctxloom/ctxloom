//! The permission asks of a worker: told once by the run, answered once by the person (recorded before it is passed on), ended
//! once however, and none left open by the end of its run.

use crate::domain::*;
use crate::testing::*;
use words::domain::Ending;

fn refusal<R: std::any::Any + Clone>(told: Told) -> R {
    told.expect_err("refused")
        .rejection::<R>()
        .expect("its own typed refusal")
        .clone()
}

fn asked(run: &str, call: &str) -> RecordAsked {
    RecordAsked {
        run: run.to_owned(),
        call: call.to_owned(),
        tool: "Bash".to_owned(),
        input: br#"{"command":"rm -rf build/"}"#.to_vec(),
        options: vec!["allow-once".to_owned(), "deny".to_owned()],
        at: at(100),
        until: at(400),
    }
}

fn ended_by_run(run: &str, call: &str, how: AskHow, option: &str) -> RecordAskEnded {
    RecordAskEnded {
        run: run.to_owned(),
        call: call.to_owned(),
        how,
        option: option.to_owned(),
        at: at(200),
    }
}

fn answer(call: &str, option: &str, caller: Caller) -> AnswerAsk {
    AnswerAsk {
        call: call.to_owned(),
        option: option.to_owned(),
        caller,
        at: at(150),
    }
}

#[test]
fn an_ask_of_the_run_that_lives_is_raised_once_for_each_call() {
    let mut w = World::working();
    assert_eq!(names(&w.fact(asked(RUN1, "c1"))), ["AskRaised"]);
    assert!(
        w.fact(asked(RUN1, "c1")).is_empty(),
        "a repeated call is the same ask"
    );
    assert_eq!(names(&w.fact(asked(RUN1, "c2"))), ["AskRaised"]);
}

#[test]
fn an_ask_of_a_run_that_does_not_live_is_not_raised() {
    let mut w = World::working();
    assert!(w.fact(asked(RUN2, "c1")).is_empty());
}

#[test]
fn the_person_answers_and_the_answer_is_recorded_before_the_run_is_told() {
    let mut w = World::working();
    w.fact(asked(RUN1, "c1"));
    let events = w
        .cmd(answer("c1", "allow-once", person()))
        .expect("recorded");
    assert_eq!(names(&events), ["AskAnswered"]);
    assert!(
        w.cmd(answer("c1", "allow-once", person()))
            .expect("the same answer")
            .is_empty(),
        "the same answer again is no second answer"
    );
    let taken: AskTaken = refusal(w.cmd(answer("c1", "deny", person())));
    assert_eq!(taken.option, "allow-once");
}

#[test]
fn an_answer_is_for_an_offered_option_of_a_known_ask() {
    let mut w = World::working();
    w.fact(asked(RUN1, "c1"));
    let not: NotAnOption = refusal(w.cmd(answer("c1", "always", person())));
    assert_eq!(not.options, ["allow-once", "deny"]);
    let none: NoSuchAsk = refusal(w.cmd(answer("nope", "deny", person())));
    assert_eq!(none.call, "nope");
}

#[test]
fn no_agent_answers_an_ask_not_its_own_and_not_another() {
    let mut w = World::working();
    w.fact(asked(RUN1, "c1"));
    let not: NotThePerson = refusal(w.cmd(answer("c1", "allow-once", agent(WORKER))));
    assert_eq!(not.call, "c1");
    let not: NotThePerson = refusal(w.cmd(answer("c1", "allow-once", agent(BOSS))));
    assert_eq!(not.call, "c1");
    assert!(
        w.cmd(answer("c1", "deny", person())).is_ok(),
        "the refusals left the ask open"
    );
}

#[test]
fn an_ask_ends_once_as_its_run_says_and_a_later_answer_is_told_how_and_when() {
    let mut w = World::working();
    w.fact(asked(RUN1, "c1"));
    assert_eq!(
        names(&w.fact(ended_by_run(RUN1, "c1", AskHow::Declined, ""))),
        ["AskEnded"]
    );
    assert!(
        w.fact(ended_by_run(RUN1, "c1", AskHow::Answered, "deny"))
            .is_empty(),
        "it ends once"
    );
    let over: AskOver = refusal(w.cmd(answer("c1", "allow-once", person())));
    assert_eq!((over.how, over.at), (AskHow::Declined, at(200)));
}

#[test]
fn an_answer_that_the_run_refused_as_too_late_leaves_the_ask_to_end_as_the_run_says() {
    let mut w = World::working();
    w.fact(asked(RUN1, "c1"));
    w.cmd(answer("c1", "allow-once", person()))
        .expect("recorded");
    let ended = w.fact(ended_by_run(RUN1, "c1", AskHow::Declined, ""));
    let [WorkerEvent::AskEnded(e)] = ended.as_slice() else {
        panic!("one end, not {ended:?}")
    };
    assert_eq!(e.how, AskHow::Declined);
}

#[test]
fn the_end_of_a_run_ends_its_open_asks_and_only_those() {
    let mut w = World::working();
    w.fact(asked(RUN1, "c1"));
    w.fact(asked(RUN1, "c2"));
    w.fact(ended_by_run(RUN1, "c2", AskHow::Answered, "deny"));
    let events = w.fact(ended(RUN1, Ending::Killed, 300));
    let closed: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            WorkerEvent::AskEnded(e) => Some((e.call.as_str(), e.how)),
            _ => None,
        })
        .collect();
    assert_eq!(closed, [("c1", AskHow::Closed)], "c2 ended already");
    assert!(
        events
            .iter()
            .position(|e| matches!(e, WorkerEvent::AskEnded(_)))
            > events
                .iter()
                .position(|e| matches!(e, WorkerEvent::RunEnded(_))),
        "after the end that closes it"
    );
}

#[test]
fn a_runner_that_is_gone_leaves_no_ask_open() {
    let mut w = World::working();
    w.fact(asked(RUN1, "c1"));
    let events = w.fact(gone(RUN1, 300));
    assert!(events.iter().any(
        |e| matches!(e, WorkerEvent::AskEnded(e) if e.call == "c1" && e.how == AskHow::Closed)
    ));
}
