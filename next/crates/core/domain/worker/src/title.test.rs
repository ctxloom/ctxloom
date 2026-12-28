//! Titles: asked for once for each conversation, taken once, and the person's own stays until the next clear.

use angzarr_embedded::Timestamp;

use crate::domain::*;
use crate::testing::*;
use words::domain::{Ending, Way};

fn clear(caller: Caller) -> ClearWorker {
    ClearWorker { caller }
}

fn wanted(events: &[WorkerEvent]) -> Vec<(u32, String)> {
    events
        .iter()
        .filter_map(|e| match e {
            WorkerEvent::TitleWanted(w) => Some((w.key, w.text.clone())),
            _ => None,
        })
        .collect()
}

fn title(key: u32, title: &str) -> RecordTitle {
    RecordTitle {
        key,
        title: title.to_owned(),
    }
}

fn failed(key: u32, why: &str) -> RecordTitleFailed {
    RecordTitleFailed {
        key,
        why: why.to_owned(),
        retry_at: Timestamp::UNIX_EPOCH,
    }
}

fn called(key: u32, attempt: u32) -> RecordTitleCalled {
    RecordTitleCalled { key, attempt }
}

fn retitle(title: &str, caller: Caller) -> RetitleWorker {
    RetitleWorker {
        title: title.to_owned(),
        caller,
    }
}

#[test]
fn the_task_is_the_first_message_and_a_title_is_wanted_of_it_once() {
    let mut w = World::new();
    let events = w.cmd(open_child()).expect("opened");
    assert_eq!(wanted(&events), [(0, "text of t1".to_owned())]);
    let events = w.cmd(send("m2", Way::Wake, person())).expect("accepted");
    assert!(wanted(&events).is_empty(), "one ask for a conversation");
}

#[test]
fn the_answer_is_taken_once_and_made_safe() {
    let mut w = World::working();
    let events = w.fact(title(0, "\u{1b}[31m\"Checking tests\"\nmore"));
    let [WorkerEvent::TitleSet(set)] = events.as_slice() else {
        panic!("{events:?}")
    };
    assert_eq!((set.title.as_str(), set.by_hand), ("Checking tests", false));
    assert!(
        w.fact(title(0, "Another")).is_empty(),
        "a replay or a second answer sets nothing"
    );
}

#[test]
fn an_answer_for_a_conversation_that_was_not_asked_or_is_over_sets_nothing() {
    let mut w = World::working();
    assert!(w.fact(title(7, "Never asked")).is_empty());
    w.cmd(clear(person())).expect("cleared");
    assert!(
        w.fact(title(0, "Late")).is_empty(),
        "the conversation before it"
    );
}

#[test]
fn a_failed_call_ends_the_asking_and_asks_no_more() {
    let mut w = World::working();
    let failed = failed(0, "usage limit");
    assert_eq!(names(&w.fact(failed.clone())), ["TitleFailed"]);
    assert!(w.fact(failed).is_empty());
    assert!(
        w.fact(title(0, "After")).is_empty(),
        "no title after a call that is over"
    );
    let events = w.cmd(send("m2", Way::Wake, person())).expect("accepted");
    assert!(wanted(&events).is_empty(), "no loop of asking");
}

#[test]
fn a_clear_begins_the_next_conversation_whose_first_message_is_asked_of_again() {
    let mut w = World::working();
    w.cmd(clear(person())).expect("cleared");
    let events = w.cmd(send("m3", Way::Wake, person())).expect("accepted");
    assert_eq!(wanted(&events), [(1, "text of m3".to_owned())]);
    w.fact(ended(RUN1, Ending::Cleared, 100));
    let events = w.fact(title(1, "Writing docs"));
    let [WorkerEvent::TitleSet(set)] = events.as_slice() else {
        panic!()
    };
    assert_eq!(set.key, 1);
}

#[test]
fn the_title_that_the_person_set_stays_and_the_model_does_not_replace_it() {
    let mut w = World::working();
    let events = w.cmd(retitle("Night work", person())).expect("set");
    let [WorkerEvent::TitleSet(set)] = events.as_slice() else {
        panic!()
    };
    assert_eq!(
        (set.title.as_str(), set.by_hand, set.key),
        ("Night work", true, 0)
    );
    assert!(w.fact(title(0, "Made")).is_empty());
}

#[test]
fn only_the_person_sets_a_title_by_hand() {
    let mut w = World::working();
    let refused = w
        .cmd(retitle("x", agent(BOSS)))
        .expect_err("refused")
        .rejection::<NotThePerson>()
        .is_some();
    assert!(refused);
    assert!(w
        .cmd(retitle("  \u{1b}[0m ", person()))
        .expect("nothing to set")
        .is_empty());
}

#[test]
fn a_clear_that_a_person_types_is_the_next_conversation_too() {
    let mut w = World::working();
    w.fact(started(RUN1, "conv-2"));
    let events = w.cmd(send("m2", Way::Wake, person())).expect("accepted");
    assert_eq!(wanted(&events)[0].0, 1);
}

#[test]
fn a_call_is_recorded_before_it_is_made_and_a_second_record_of_the_same_try_is_nothing() {
    let mut w = World::working();
    assert_eq!(names(&w.fact(called(0, 0))), ["TitleCalled"]);
    assert!(
        w.fact(called(0, 0)).is_empty(),
        "a duplicate or a replay makes no call"
    );
}

#[test]
fn no_call_is_recorded_for_a_try_that_was_not_asked_or_whose_conversation_is_over_or_titled() {
    let mut w = World::working();
    assert!(w.fact(called(7, 0)).is_empty(), "never asked");
    assert!(w.fact(called(0, 1)).is_empty(), "a try that was not wanted");
    w.fact(title(0, "Made"));
    assert!(w.fact(called(0, 0)).is_empty(), "already titled");
    let mut w = World::working();
    w.cmd(retitle("By hand", person())).expect("set");
    assert!(w.fact(called(0, 0)).is_empty(), "set by hand");
    let mut w = World::working();
    w.cmd(clear(person())).expect("cleared");
    assert!(w.fact(called(0, 0)).is_empty(), "the conversation before");
}

fn limited(key: u32, retry_at: i64) -> RecordTitleFailed {
    RecordTitleFailed {
        retry_at: at(retry_at),
        ..failed(key, "usage limit")
    }
}

#[test]
fn a_call_that_met_a_usage_limit_is_tried_again_once_when_the_limit_has_lifted() {
    let mut w = World::working();
    w.fact(called(0, 0));
    let events = w.fact(limited(0, 5000));
    assert_eq!(names(&events), ["TitleFailed", "TitleRetryDue"]);
    // The alarm at another moment is no alarm of this retry.
    assert!(w.fact(alarm("title-retry", 4999)).is_empty());
    let events = w.fact(alarm("title-retry", 5000));
    let [WorkerEvent::TitleWanted(wanted)] = events.as_slice() else {
        panic!("{events:?}")
    };
    assert_eq!(
        (
            wanted.key,
            wanted.attempt,
            wanted.text.as_str(),
            wanted.by_person
        ),
        (0, 1, "text of t1", false)
    );
    assert_eq!(names(&w.fact(called(0, 1))), ["TitleCalled"]);
    assert_eq!(names(&w.fact(title(0, "Made late"))), ["TitleSet"]);
}

#[test]
fn a_title_is_retried_once_only_so_that_no_loop_of_asking_starts() {
    let mut w = World::working();
    w.fact(called(0, 0));
    w.fact(limited(0, 5000));
    w.fact(alarm("title-retry", 5000));
    w.fact(called(0, 1));
    assert_eq!(names(&w.fact(limited(0, 9000))), ["TitleFailed"]);
    assert!(w.fact(alarm("title-retry", 9000)).is_empty());
}

#[test]
fn a_retry_that_a_clear_or_a_title_by_hand_crossed_asks_nothing() {
    let mut w = World::working();
    w.fact(called(0, 0));
    w.fact(limited(0, 5000));
    w.cmd(retitle("Night work", person())).expect("set");
    assert!(w.fact(alarm("title-retry", 5000)).is_empty());
    let mut w = World::working();
    w.fact(called(0, 0));
    w.fact(limited(0, 5000));
    w.cmd(clear(person())).expect("cleared");
    assert!(w.fact(alarm("title-retry", 5000)).is_empty());
}

#[test]
fn a_retitle_without_a_title_asks_the_model_anew_under_a_new_try_and_gives_way_to_the_title_by_hand(
) {
    let mut w = World::working();
    w.fact(called(0, 0));
    w.fact(title(0, "First"));
    w.cmd(retitle("Night work", person())).expect("set by hand");
    let events = w.cmd(retitle("", person())).expect("asked anew");
    let [WorkerEvent::TitleWanted(wanted)] = events.as_slice() else {
        panic!("{events:?}")
    };
    assert_eq!(
        (wanted.key, wanted.attempt, wanted.by_person),
        (0, 1, true),
        "a try of its own"
    );
    assert_eq!(names(&w.fact(called(0, 1))), ["TitleCalled"]);
    let events = w.fact(title(0, "Second"));
    let [WorkerEvent::TitleSet(set)] = events.as_slice() else {
        panic!("{events:?}")
    };
    assert_eq!((set.title.as_str(), set.by_hand), ("Second", false));
}

#[test]
fn only_the_person_asks_for_a_new_title_and_a_clear_conversation_with_no_message_has_nothing_to_ask_of(
) {
    let mut w = World::working();
    assert!(w
        .cmd(retitle("", agent(BOSS)))
        .expect_err("refused")
        .rejection::<NotThePerson>()
        .is_some());
    w.cmd(clear(person())).expect("cleared");
    assert!(
        w.cmd(retitle("", person())).expect("nothing").is_empty(),
        "the next conversation has no first message yet"
    );
}

#[test]
fn a_notice_of_ctxloom_is_no_first_message_to_make_a_title_of() {
    let mut w = World::new();
    w.cmd(open_terminal()).expect("opened");
    let mut notice = send("n1", Way::Wake, agent(BOSS));
    notice.text.from = "ctxloom".to_owned();
    assert!(
        wanted(&w.cmd(notice).expect("accepted")).is_empty(),
        "what ctxloom itself says titles nothing"
    );
    let events = w.cmd(send("m2", Way::Wake, person())).expect("accepted");
    assert_eq!(wanted(&events), [(0, "text of m2".to_owned())]);
}

/// Review of 28 December (second round), finding 13: the conversation that a resume asked for was never written, so the run begins
/// another. That is no clear of the person's: the title of the conversation stays the worker's one, and is not dropped and paid for again.
#[test]
fn a_new_conversation_in_place_of_one_that_was_never_written_is_no_clear() {
    let mut w = World::working();
    w.fact(started(RUN1, "conv-1"));
    assert_eq!(w.state().cleared, 0);
    w.cmd(stop(person())).expect("stopped");
    w.fact(ended(RUN1, Ending::Stopped, 100));
    w.cmd(ResumeWorker { times: times() }).expect("resumed");
    // The run asked to resume conv-1, whose file was never written: its agent begins conv-2.
    let events = w.fact(started(RUN2, "conv-2"));
    assert_eq!(names(&events), ["AgentStarted"]);
    assert_eq!(
        w.state().cleared,
        0,
        "the first conversation of a run is no typed clear"
    );
    // A conversation of the same run that is another one is a clear that the person typed.
    w.fact(started(RUN2, "conv-3"));
    assert_eq!(w.state().cleared, 1);
}
