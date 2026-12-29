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

const WORKER: &str = "brisk-copper-moth";

fn show(how: &str, until: Option<&str>) -> String {
    json!({"name": WORKER, "role": "developer", "state": "stopped", "orchestrator": "-", "title": "-",
           "runs": [{"number": 1, "since": "00:00", "until": until, "how": how}]})
    .to_string()
}

const SHOW: &str = "worker show brisk-copper-moth --format json";
const ENDED: &str = r#"the run of "brisk-copper-moth" is shown ended once, because it was stopped"#;

#[test]
fn a_run_is_shown_ended_the_way_it_ended() {
    let events = [(10, start(0))];
    let right = show("stopped by you", Some("00:03"));
    passes(
        &mut world_that_hears(WORKER, &events, &[(SHOW, &right, 0)]),
        ENDED,
    );
    // Wrong: it ended, but by an exit.
    let exited = show("exited (code 0)", Some("00:03"));
    fails_as_wrong(
        &mut world_that_hears(WORKER, &events, &[(SHOW, &exited, 0)]),
        ENDED,
    );
    // Wrong: it is still working.
    let working = show("working", None);
    fails_as_wrong(
        &mut world_that_hears(WORKER, &events, &[(SHOW, &working, 0)]),
        ENDED,
    );
}

#[test]
fn a_run_that_is_on_record_twice_is_not_ended_once() {
    let events = [(10, start(0))];
    let twice = json!({"name": WORKER, "runs": [
        {"number": 1, "since": "00:00", "until": "00:03", "how": "stopped by you"},
        {"number": 1, "since": "00:00", "until": "00:03", "how": "stopped by you"}]})
    .to_string();
    fails_as_wrong(
        &mut world_that_hears(WORKER, &events, &[(SHOW, &twice, 0)]),
        ENDED,
    );
}

#[test]
fn a_command_that_prints_nothing_is_one_the_program_does_not_have() {
    let mut world = world_that_hears(WORKER, &[(10, start(0))], &[]);
    let failure = dispatch(&mut world, ENDED).expect_err("nothing was printed");
    assert_eq!(failure.why, Why::NotBuilt, "{failure}");
}

#[test]
fn a_command_that_prints_what_is_not_json_is_a_wrong_answer() {
    let mut world = world_that_hears(WORKER, &[(10, start(0))], &[(SHOW, "no such worker", 1)]);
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
    let mut right = world_with(WORKER, &[]);
    right.last = Some(shown("ask.wait  5m  default\n"));
    passes(&mut right, sentence);
    let mut set = world_with(WORKER, &[]);
    set.last = Some(shown(
        "ask.wait  5m  /home/alice/.ctxloom-next/config.json\n",
    ));
    fails_as_wrong(&mut set, sentence);
    let mut other = world_with(WORKER, &[]);
    other.last = Some(shown("ask.wait  2m  default\n"));
    fails_as_wrong(&mut other, sentence);
}

#[test]
fn a_refusal_has_the_code_for_a_refusal_and_a_stable_code() {
    let refused = |code, said: &str| Ran {
        line: "ctxloom worker resume x".into(),
        code: Some(code),
        stderr: said.into(),
        ..Ran::default()
    };
    let sentence = "the command exits with the code for a refusal";
    let mut right = world_with(WORKER, &[]);
    right.last = Some(refused(1, "x is in use. (worker-in-use)\n"));
    passes(&mut right, sentence);
    let mut ok = world_with(WORKER, &[]);
    ok.last = Some(refused(0, "x is in use. (worker-in-use)\n"));
    fails_as_wrong(&mut ok, sentence);
}

/// A world whose waits for the lists are short: the step that is wrong is wrong at the first look that the wait ends on.
fn quick(mut world: next_acceptance::world::World) -> next_acceptance::world::World {
    world.list_wait = std::time::Duration::from_millis(50);
    world
}

#[test]
fn what_the_inbox_shows_is_looked_for_by_kind_and_by_worker() {
    let list = json!([
        {"name": "keen-violet-finch", "kind": "may be lost", "from": "amber-quiet-heron", "until": "-", "what": "\"check the tests\""},
    ])
    .to_string();
    let args = "inbox list --format json";
    let shows = r#"Alice's inbox shows "check the tests" for "amber-quiet-heron" as perhaps lost"#;
    passes(
        &mut quick(world_that_hears(WORKER, &[], &[(args, &list, 0)])),
        shows,
    );
    // Wrong: the entry is from another worker.
    let other = list.replace("amber-quiet-heron", "calm-silver-newt");
    fails_as_wrong(
        &mut quick(world_that_hears(WORKER, &[], &[(args, &other, 0)])),
        shows,
    );
    // Wrong: an empty inbox shows nothing.
    fails_as_wrong(
        &mut quick(world_that_hears(WORKER, &[], &[(args, "[]", 0)])),
        shows,
    );
    let gone = r#"Alice's inbox no longer shows "check the tests""#;
    passes(
        &mut quick(world_that_hears(WORKER, &[], &[(args, "[]", 0)])),
        gone,
    );
    fails_as_wrong(
        &mut quick(world_that_hears(WORKER, &[], &[(args, &list, 0)])),
        gone,
    );
}

const CLOCK_START: u64 = 1_798_761_600;

#[test]
fn a_worker_at_its_usage_limit_is_shown_with_the_time_the_provider_named() {
    let list = |state: &str| {
        json!([{"name": WORKER, "role": "developer", "state": state, "orchestrator": "-", "title": "-"}])
            .to_string()
    };
    let sentence = r#"the worker list and the deck show "brisk-copper-moth" at its usage limit, and the time that the provider named"#;
    let args = "worker list --format json";
    let hears = |state: &str| {
        let mut world = world_that_hears(WORKER, &[], &[(args, &list(state), 0)]);
        world.limit_lifts_at = Some(CLOCK_START + 3600);
        world.list_wait = std::time::Duration::from_millis(50);
        world
    };
    passes(&mut hears("usage limit until 01:00"), sentence);
    // Wrong: another time, no limit at all, and a worker that works.
    fails_as_wrong(&mut hears("usage limit until 02:00"), sentence);
    fails_as_wrong(&mut hears("working, 4 min"), sentence);
    let gone =
        r#"the worker list and the deck no longer show "brisk-copper-moth" at its usage limit"#;
    passes(&mut hears("working, 4 min"), gone);
    fails_as_wrong(&mut hears("usage limit until 01:00"), gone);
}

fn tagged(text: &str, again: bool) -> serde_json::Value {
    let attribute = if again { r#" again="true""# } else { "" };
    json!({"ev": "received", "text": format!(r#"<message id="m1" from="you" way="wake"{attribute}>{text}</message>"#)})
}

#[test]
fn a_message_given_again_is_marked_so() {
    let sentence = r#"its agent received "check the tests" once, marked as a retry"#;
    let given = |again| {
        world_with(
            WORKER,
            &[(10, start(0)), (10, tagged("check the tests", again))],
        )
    };
    let mut right = given(true);
    right.cur = WORKER.into();
    passes(&mut right, sentence);
    let mut unmarked = given(false);
    unmarked.cur = WORKER.into();
    fails_as_wrong(&mut unmarked, sentence);
    let not = r#"its agent received "check the tests" once, not marked as a retry"#;
    let mut first = given(false);
    first.cur = WORKER.into();
    passes(&mut first, not);
    let mut marked = given(true);
    marked.cur = WORKER.into();
    fails_as_wrong(&mut marked, not);
}

#[test]
fn an_ask_that_nobody_answered_is_declined_with_a_word_to_the_agent() {
    let sentence =
        "the child's agent was told once that nobody has answered and to go on with something else";
    let denied =
        |told: &str| json!({"ev": "tool-denied", "tool": "Bash", "input": {}, "told": told});
    let asked = json!({"ev": "asking", "tool": "Bash"});
    let said = "Nobody has answered. Go on with something else.";
    let world = |events: Vec<serde_json::Value>| {
        let events: Vec<(u32, serde_json::Value)> = std::iter::once((10, start(0)))
            .chain(events.into_iter().map(|e| (10, e)))
            .collect();
        let mut world = world_with(WORKER, &events);
        world.cur = WORKER.into();
        world
    };
    passes(&mut world(vec![asked.clone(), denied(said)]), sentence);
    // Wrong: told something else, told twice, the tool was run.
    fails_as_wrong(&mut world(vec![asked.clone(), denied("Denied.")]), sentence);
    fails_as_wrong(
        &mut world(vec![asked.clone(), denied(said), denied(said)]),
        sentence,
    );
    let ran = json!({"ev": "tool-ran", "tool": "Bash", "input": {}});
    fails_as_wrong(&mut world(vec![asked, denied(said), ran]), sentence);
}

#[test]
fn an_ask_that_waits_has_told_its_agent_nothing_and_its_turn_goes_on() {
    let sentence = "the child's agent has been told nothing, and its turn has not ended";
    let alive = std::process::id();
    let waiting = [
        (alive, start(0)),
        (
            alive,
            json!({"ev": "turn-begun", "texts": ["check the tests"]}),
        ),
        (alive, json!({"ev": "asking", "tool": "Bash"})),
    ];
    let mut right = world_with(WORKER, &waiting);
    right.cur = WORKER.into();
    passes(&mut right, sentence);
    let mut answered_events = waiting.to_vec();
    answered_events.push((alive, json!({"ev": "tool-ran", "tool": "Bash"})));
    let mut told = world_with(WORKER, &answered_events);
    told.cur = WORKER.into();
    fails_as_wrong(&mut told, sentence);
    // Wrong: nothing asked at all, which a program that does nothing would show.
    let mut never = world_with(WORKER, &waiting[..2]);
    never.cur = WORKER.into();
    fails_as_wrong(&mut never, sentence);
}

#[test]
fn a_command_that_the_parser_does_not_know_is_a_command_the_program_does_not_have() {
    let said = "error: unrecognized subcommand 'worker'\n\nUsage: ctxloom-next [OPTIONS] <COMMAND>";
    let mut world = world_with(WORKER, &[(10, start(0))]);
    world.last = Some(Ran {
        line: "ctxloom config show".into(),
        code: Some(2),
        stderr: said.into(),
        ..Ran::default()
    });
    let failure = dispatch(&mut world, r#"the output contains "5m""#).expect_err("not a command");
    assert_eq!(failure.why, Why::NotBuilt, "{failure}");
}
