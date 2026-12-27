//! The checks that read what the program prints, each given the right answer and a wrong one, and a program that prints nothing.

#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: its files are the test's own"
)]

mod common;

use common::{fails_as_wrong, passes, start, world_that_hears, world_with};
use next_acceptance::driver::Ran;
use next_acceptance::reasons::Why;
use next_acceptance::sentences::dispatch;
use serde_json::json;

const SEAT: &str = "brisk-copper-moth";

fn show(how: &str, until: Option<&str>) -> String {
    json!({"name": SEAT, "role": "developer", "state": "stopped", "orchestrator": "-", "title": "-",
           "runs": [{"number": 1, "since": "00:00", "until": until, "how": how}]})
    .to_string()
}

const SHOW: &str = "seat show brisk-copper-moth --json";
const ENDED: &str = r#"the run of "brisk-copper-moth" is shown ended once, because it was stopped"#;

#[test]
fn a_run_is_shown_ended_the_way_it_ended() {
    let events = [(10, start(0))];
    let right = show("stopped by you", Some("00:03"));
    passes(
        &mut world_that_hears(SEAT, &events, &[(SHOW, &right, 0)]),
        ENDED,
    );
    // Wrong: it ended, but by an exit.
    let exited = show("exited (code 0)", Some("00:03"));
    fails_as_wrong(
        &mut world_that_hears(SEAT, &events, &[(SHOW, &exited, 0)]),
        ENDED,
    );
    // Wrong: it is still working.
    let working = show("working", None);
    fails_as_wrong(
        &mut world_that_hears(SEAT, &events, &[(SHOW, &working, 0)]),
        ENDED,
    );
}

#[test]
fn a_run_that_is_on_record_twice_is_not_ended_once() {
    let events = [(10, start(0))];
    let twice = json!({"name": SEAT, "runs": [
        {"number": 1, "since": "00:00", "until": "00:03", "how": "stopped by you"},
        {"number": 1, "since": "00:00", "until": "00:03", "how": "stopped by you"}]})
    .to_string();
    fails_as_wrong(
        &mut world_that_hears(SEAT, &events, &[(SHOW, &twice, 0)]),
        ENDED,
    );
}

#[test]
fn a_command_that_prints_nothing_is_one_the_program_does_not_have() {
    let mut world = world_that_hears(SEAT, &[(10, start(0))], &[]);
    let failure = dispatch(&mut world, ENDED).expect_err("nothing was printed");
    assert_eq!(failure.why, Why::NotBuilt, "{failure}");
}

#[test]
fn a_command_that_prints_what_is_not_json_is_a_wrong_answer() {
    let mut world = world_that_hears(SEAT, &[(10, start(0))], &[(SHOW, "no such seat", 1)]);
    fails_as_wrong(&mut world, ENDED);
}

#[test]
fn the_times_that_config_show_prints_are_checked_against_the_defaults() {
    let sentence = r#"the output says that the time that an ask waits for an answer is 5 minutes, by ctxloom's own choice"#;
    let shown = |out: &str| Ran {
        line: "ctxloom config show".into(),
        code: Some(0),
        stdout: out.into(),
        ..Ran::default()
    };
    let mut right = world_with(SEAT, &[]);
    right.last = Some(shown("ask.wait  5m  default\n"));
    passes(&mut right, sentence);
    let mut set = world_with(SEAT, &[]);
    set.last = Some(shown(
        "ask.wait  5m  /home/alice/.ctxloom-next/config.json\n",
    ));
    fails_as_wrong(&mut set, sentence);
    let mut other = world_with(SEAT, &[]);
    other.last = Some(shown("ask.wait  2m  default\n"));
    fails_as_wrong(&mut other, sentence);
}

#[test]
fn a_refusal_has_the_code_for_a_refusal_and_a_stable_code() {
    let refused = |code, said: &str| Ran {
        line: "ctxloom seat resume x".into(),
        code: Some(code),
        stderr: said.into(),
        ..Ran::default()
    };
    let sentence = "the command exits with the code for a refusal";
    let mut right = world_with(SEAT, &[]);
    right.last = Some(refused(1, "x is in use. (seat-in-use)\n"));
    passes(&mut right, sentence);
    let mut ok = world_with(SEAT, &[]);
    ok.last = Some(refused(0, "x is in use. (seat-in-use)\n"));
    fails_as_wrong(&mut ok, sentence);
}

#[test]
fn what_the_inbox_shows_is_looked_for_by_kind_and_by_seat() {
    let list = json!([
        {"name": "keen-violet-finch", "kind": "may be lost", "from": "amber-quiet-heron", "until": "-", "what": "\"check the tests\""},
    ])
    .to_string();
    let args = "inbox list --json";
    let shows = r#"Alice's inbox shows "check the tests" for "amber-quiet-heron" as perhaps lost"#;
    passes(&mut world_that_hears(SEAT, &[], &[(args, &list, 0)]), shows);
    // Wrong: the entry is from another seat.
    let other = list.replace("amber-quiet-heron", "calm-silver-newt");
    fails_as_wrong(
        &mut world_that_hears(SEAT, &[], &[(args, &other, 0)]),
        shows,
    );
    // Wrong: an empty inbox shows nothing.
    fails_as_wrong(&mut world_that_hears(SEAT, &[], &[(args, "[]", 0)]), shows);
    let gone = r#"Alice's inbox no longer shows "check the tests""#;
    passes(&mut world_that_hears(SEAT, &[], &[(args, "[]", 0)]), gone);
    fails_as_wrong(&mut world_that_hears(SEAT, &[], &[(args, &list, 0)]), gone);
}
