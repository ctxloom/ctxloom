use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, UNIX_EPOCH};

use coded_diagnostic::Diagnostic;
use door_proto::person::v1 as wire;

use crate::script::{refused, row, stamp, started, Script};

use super::*;

struct Terminal(bool, Mutex<String>);

impl Stdin for Terminal {
    fn is_terminal(&self) -> bool {
        self.0
    }
    fn read_all(&self) -> io::Result<String> {
        Ok(self.1.lock().unwrap().clone())
    }
}

#[derive(Default)]
struct Seam {
    orders: Mutex<Vec<wire::TerminalOrder>>,
    code: i32,
}

impl Runner for Seam {
    fn run(&self, order: wire::TerminalOrder) -> Result<i32, CliError> {
        self.orders.lock().unwrap().push(order);
        Ok(self.code)
    }
}

/// A command on a terminal, at 18:00 UTC of the day 0, with ids `id-1`, `id-2`, ...
struct Run {
    desk: Script,
    runner: Seam,
    terminal: bool,
    stdin: Terminal,
    json: bool,
    ids: AtomicUsize,
}

impl Run {
    fn new() -> Self {
        Self {
            desk: Script::default(),
            runner: Seam::default(),
            terminal: true,
            stdin: Terminal(false, Mutex::new(String::new())),
            json: false,
            ids: AtomicUsize::new(0),
        }
    }

    fn context(&self) -> Context<'_> {
        let ids = &self.ids;
        let new_id: &'static (dyn Fn() -> String + Send + Sync) = Box::leak(Box::new({
            let next = AtomicUsize::new(0);
            let _ = ids;
            move || format!("id-{}", next.fetch_add(1, Ordering::SeqCst) + 1)
        }));
        Context {
            desk: &self.desk,
            runner: &self.runner,
            stdin: &self.stdin,
            now: UNIX_EPOCH + Duration::from_secs(18 * 3600),
            zone: &crate::FixedZone(0),
            json: self.json,
            terminal: self.terminal,
            directory: PathBuf::from("/work/project"),
            new_id,
        }
    }
}

fn code_of(outcome: &Outcome) -> String {
    outcome
        .stderr
        .trim_end()
        .rsplit_once('(')
        .map(|(_, c)| c.trim_end_matches(')').to_owned())
        .unwrap_or_default()
}

// --- run ------------------------------------------------------------------------------------------------------------------

#[tokio::test]
async fn run_without_a_terminal_is_refused_and_says_what_to_do_before_the_daemon_is_asked() {
    let mut r = Run::new();
    r.terminal = false;
    let out = run(
        &r.context(),
        RunArgs {
            role: "developer".into(),
            title: None,
        },
    )
    .await;
    assert_eq!(out.code, REFUSED);
    assert_eq!(code_of(&out), "seat-cli-needs-terminal");
    assert!(out.stderr.contains("Run it in a terminal"));
    assert_eq!(r.desk.logged(), Vec::<String>::new());
    assert!(r.runner.orders.lock().unwrap().is_empty());
}

#[tokio::test]
async fn run_opens_a_seat_where_the_command_ran_and_hands_its_order_to_the_runner() {
    let mut r = Run::new();
    r.runner = Seam {
        code: 3,
        ..Seam::default()
    };
    let out = run(
        &r.context(),
        RunArgs {
            role: "developer".into(),
            title: Some("lid".into()),
        },
    )
    .await;
    assert_eq!(
        r.desk.logged(),
        vec!["open_seat id=id-1 role=developer title=lid dir=/work/project"]
    );
    let orders = r.runner.orders.lock().unwrap().clone();
    assert_eq!(orders.len(), 1);
    assert_eq!(orders[0].seat, "amber-quiet-heron");
    // The runner's code is the command's.
    assert_eq!(out.code, 3);
}

#[tokio::test]
async fn run_says_when_the_role_has_its_prompts_off() {
    let r = Run::new();
    *r.desk.open.lock().unwrap() = Some(wire::open_seat_answer::Answer::Started(started(
        "amber-quiet-heron",
        "free",
        true,
    )));
    let out = run(
        &r.context(),
        RunArgs {
            role: "free".into(),
            title: None,
        },
    )
    .await;
    assert!(out.stderr.contains("free"));
    assert!(out.stderr.contains("permission prompts off"));
}

/// The first word is the role: one that is none says so, lists the roles, and says that the prompt does not go there.
#[tokio::test]
async fn a_first_word_that_is_no_role_lists_the_roles_and_says_it_is_not_the_prompt() {
    let r = Run::new();
    *r.desk.open.lock().unwrap() = Some(wire::open_seat_answer::Answer::Refused(wire::Refused {
        role: "fix".into(),
        roles: vec!["developer".into(), "planner".into()],
        ..refused(wire::Reason::NoSuchRole)
    }));
    let out = run(
        &r.context(),
        RunArgs {
            role: "fix".into(),
            title: None,
        },
    )
    .await;
    assert_eq!(out.code, REFUSED);
    assert_eq!(code_of(&out), "seat-cli-no-such-role");
    for word in [
        "fix",
        "developer, planner",
        "role now",
        "no longer the prompt",
    ] {
        assert!(out.stderr.contains(word), "{word} is not in {}", out.stderr);
    }
    assert!(r.runner.orders.lock().unwrap().is_empty());
}

#[tokio::test]
async fn resume_of_a_seat_in_use_names_the_seat_the_time_and_the_orchestrator() {
    let r = Run::new();
    *r.desk.seats.lock().unwrap() = vec![row(
        "brisk-copper-moth",
        "developer",
        wire::StateKind::StateWorking,
    )];
    *r.desk.resume.lock().unwrap() =
        Some(wire::resume_seat_answer::Answer::Refused(wire::Refused {
            seat: "brisk-copper-moth".into(),
            orchestrator: "amber-quiet-heron".into(),
            since: stamp(17 * 3600 + 120),
            ..refused(wire::Reason::SeatInUse)
        }));
    let out = seat(
        &r.context(),
        SeatCommand::Resume {
            name: "brisk".into(),
        },
    )
    .await;
    assert_eq!(out.code, REFUSED);
    assert_eq!(
        out.stderr,
        "brisk-copper-moth is in use since 17:02, as a child of amber-quiet-heron. Write to it with \"ctxloom seat send\", or stop it first with \"ctxloom seat stop brisk-copper-moth\". (seat-cli-seat-in-use-by-orchestrator)\n"
    );
}

#[tokio::test]
async fn resume_needs_a_terminal_too() {
    let mut r = Run::new();
    r.terminal = false;
    let out = seat(&r.context(), SeatCommand::Resume { name: "x".into() }).await;
    assert_eq!(code_of(&out), "seat-cli-needs-terminal");
    assert_eq!(r.desk.logged(), Vec::<String>::new());
}

// --- naming -----------------------------------------------------------------------------------------------------------------

fn two_seats(r: &Run) {
    *r.desk.seats.lock().unwrap() = vec![
        row(
            "brisk-copper-moth",
            "developer",
            wire::StateKind::StateWorking,
        ),
        row("bold-otter", "planner", wire::StateKind::StateIdle),
        row(
            "calm-silver-newt",
            "reviewer",
            wire::StateKind::StateStopped,
        ),
    ];
}

#[tokio::test]
async fn a_names_beginning_is_enough_where_it_is_unique() {
    let r = Run::new();
    two_seats(&r);
    seat(
        &r.context(),
        SeatCommand::Close {
            name: "calm".into(),
        },
    )
    .await;
    assert_eq!(
        r.desk.logged(),
        vec!["list_seats", "close id=id-1 seat=calm-silver-newt"]
    );
}

#[tokio::test]
async fn a_beginning_that_is_not_unique_names_the_matches_and_changes_nothing() {
    let r = Run::new();
    two_seats(&r);
    let out = seat(&r.context(), SeatCommand::Close { name: "b".into() }).await;
    assert_eq!(out.code, REFUSED);
    assert_eq!(code_of(&out), "seat-cli-ambiguous-seat");
    assert!(out.stderr.contains("bold-otter, brisk-copper-moth"));
    assert_eq!(r.desk.logged(), vec!["list_seats"]);
}

#[tokio::test]
async fn a_name_that_begins_no_seat_goes_to_the_daemon_as_written() {
    let r = Run::new();
    two_seats(&r);
    let out = seat(&r.context(), SeatCommand::Show { name: "zed".into() }).await;
    assert_eq!(r.desk.logged(), vec!["list_seats", "show_seat seat=zed"]);
    assert_eq!(code_of(&out), "seat-cli-no-such-seat");
    assert!(out.stderr.contains("zed"));
}

// --- list and show ------------------------------------------------------------------------------------------------------------

fn listed(r: &Run) {
    let mut working = row(
        "amber-quiet-heron",
        "planner",
        wire::StateKind::StateWorking,
    );
    working.state.as_mut().unwrap().since = stamp(18 * 3600 - 240);
    working.title = "lid conversion".into();
    let mut again = row(
        "calm-silver-newt",
        "reviewer",
        wire::StateKind::StateStartsAgain,
    );
    again.state = Some(wire::State {
        kind: wire::StateKind::StateStartsAgain as i32,
        at: stamp(18 * 3600 + 42 * 60),
        tries: 3,
        ..wire::State::default()
    });
    again.orchestrator = "amber-quiet-heron".into();
    let mut limit = row(
        "brisk-copper-moth",
        "developer",
        wire::StateKind::StateUsageLimit,
    );
    limit.state.as_mut().unwrap().until = stamp(18 * 3600 + 42 * 60);
    *r.desk.seats.lock().unwrap() = vec![working, again, limit];
}

#[tokio::test]
async fn the_list_has_the_columns_of_the_proposal() {
    let r = Run::new();
    listed(&r);
    let out = seat(&r.context(), SeatCommand::List).await;
    assert_eq!(out.code, 0);
    let lines: Vec<&str> = out.stdout.lines().collect();
    assert_eq!(
        lines[0].split_whitespace().collect::<Vec<_>>(),
        ["NAME", "ROLE", "STATE", "ORCHESTRATOR", "TITLE"]
    );
    let words: Vec<&str> = lines[1].split_whitespace().collect();
    assert_eq!(
        &words[..6],
        ["amber-quiet-heron", "planner", "working,", "4", "min", "-"]
    );
    assert!(lines[1].ends_with("lid conversion"));
    assert!(lines[2].contains("starts again at 18:42 (3)"));
    assert!(lines[2].contains("amber-quiet-heron"));
    assert!(lines[3].contains("usage limit until 18:42"));
}

#[tokio::test]
async fn the_json_of_the_list_has_one_object_for_each_seat_with_the_names_of_the_columns() {
    let mut r = Run::new();
    r.json = true;
    listed(&r);
    let out = seat(&r.context(), SeatCommand::List).await;
    let value: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    let rows = value.as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["name"], "amber-quiet-heron");
    assert_eq!(rows[0]["state"], "working");
    assert_eq!(rows[0]["state_kind"], "working");
    assert_eq!(rows[0]["title"], "lid conversion");
    assert_eq!(rows[0]["orchestrator"], serde_json::Value::Null);
    assert_eq!(rows[1]["orchestrator"], "amber-quiet-heron");
    assert_eq!(rows[1]["state"], "starts again at 18:42 (3)");
    assert_eq!(rows[2]["state"], "usage limit until 18:42");
}

#[tokio::test]
async fn an_empty_list_is_done_and_says_so() {
    let r = Run::new();
    let out = seat(&r.context(), SeatCommand::List).await;
    assert_eq!((out.code, out.stdout.as_str()), (0, "no seats\n"));
}

fn shown() -> wire::show_seat_answer::Shown {
    let end = |kind: wire::EndKind, code: i32, signal: i32, who: &str| {
        Some(wire::End {
            kind: kind as i32,
            code,
            signal,
            who: who.into(),
            detail: String::new(),
        })
    };
    wire::show_seat_answer::Shown {
        row: Some(row(
            "brisk-copper-moth",
            "developer",
            wire::StateKind::StateWorking,
        )),
        folder: "/trees/brisk".into(),
        branch: "brisk-copper-moth".into(),
        program: "claude".into(),
        model: "opus".into(),
        runs: vec![
            wire::RunLine {
                number: 3,
                since: stamp(18 * 3600 + 20 * 60),
                until: None,
                end: end(wire::EndKind::EndRunning, 0, 0, ""),
            },
            wire::RunLine {
                number: 2,
                since: stamp(17 * 3600 + 120),
                until: stamp(18 * 3600 + 19 * 60),
                end: end(wire::EndKind::EndCrashedSignal, 0, 9, ""),
            },
            wire::RunLine {
                number: 1,
                since: stamp(16 * 3600 + 40 * 60),
                until: stamp(17 * 3600 + 120),
                end: end(wire::EndKind::EndStoppedBy, 0, 0, ""),
            },
        ],
    }
}

#[tokio::test]
async fn show_lists_the_runs_newest_first_and_says_how_each_ended_in_the_words_of_the_proposal() {
    let r = Run::new();
    *r.desk.shown.lock().unwrap() = Some(shown());
    let out = seat(
        &r.context(),
        SeatCommand::Show {
            name: "brisk-copper-moth".into(),
        },
    )
    .await;
    assert!(out.stdout.contains("/trees/brisk"));
    let runs: Vec<&str> = out
        .stdout
        .lines()
        .skip_while(|l| *l != "runs")
        .skip(1)
        .collect();
    assert!(
        runs[0].contains("since 18:20") && runs[0].ends_with("working"),
        "{}",
        runs[0]
    );
    assert!(runs[1].contains("17:02 to 18:19") && runs[1].ends_with("crashed: killed by signal 9"));
    assert!(runs[2].ends_with("stopped by you"));
}

#[tokio::test]
async fn the_json_of_show_has_the_runs_with_their_numbers_times_and_ends() {
    let mut r = Run::new();
    r.json = true;
    *r.desk.shown.lock().unwrap() = Some(shown());
    let out = seat(
        &r.context(),
        SeatCommand::Show {
            name: "brisk-copper-moth".into(),
        },
    )
    .await;
    let value: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(value["name"], "brisk-copper-moth");
    assert_eq!(value["folder"], "/trees/brisk");
    assert_eq!(value["branch"], "brisk-copper-moth");
    assert_eq!(value["program"], "claude");
    assert_eq!(value["model"], "opus");
    let runs = value["runs"].as_array().unwrap();
    assert_eq!(runs[0]["number"], 3);
    assert_eq!(runs[0]["until"], serde_json::Value::Null);
    assert_eq!(runs[1]["since"], "1970-01-01T17:02:00+00:00");
    assert_eq!(runs[1]["until"], "1970-01-01T18:19:00+00:00");
    assert_eq!(runs[1]["how"], "crashed: killed by signal 9");
    assert_eq!(runs[2]["how"], "stopped by you");
}

// --- send, stop, close ---------------------------------------------------------------------------------------------------------------

#[tokio::test]
async fn send_gives_the_way_and_the_text_and_a_call_id_made_once() {
    let r = Run::new();
    two_seats(&r);
    let out = seat(
        &r.context(),
        SeatCommand::Send {
            name: "brisk".into(),
            way: WayArg::Steer,
            text: Some("check the tests".into()),
            id: None,
        },
    )
    .await;
    assert_eq!(out.code, 0);
    assert_eq!(
        r.desk.logged(),
        vec![
            "list_seats",
            &format!(
                "send id=id-1 seat=brisk-copper-moth way={} text=check the tests",
                wire_way(door_proto::agent::v1::Way::Steer)
            )
        ]
    );
    assert_eq!(out.stdout, "sent id-1 to brisk-copper-moth\n");
}

fn wire_way(way: door_proto::agent::v1::Way) -> i32 {
    way as i32
}

#[tokio::test]
async fn the_id_of_the_person_is_the_id_of_the_call_so_a_repeat_sends_once() {
    let r = Run::new();
    let out = seat(
        &r.context(),
        SeatCommand::Send {
            name: "x-y".into(),
            way: WayArg::Wake,
            text: Some("hi".into()),
            id: Some("m1".into()),
        },
    )
    .await;
    assert!(r.desk.logged()[1].starts_with("send id=m1 "));
    assert_eq!(out.stdout, "sent m1 to x-y\n");
}

#[tokio::test]
async fn the_text_of_a_send_may_come_on_standard_input() {
    let mut r = Run::new();
    r.stdin = Terminal(false, Mutex::new("a long task\nover two lines\n".into()));
    seat(
        &r.context(),
        SeatCommand::Send {
            name: "x-y".into(),
            way: WayArg::Wake,
            text: None,
            id: None,
        },
    )
    .await;
    assert!(r.desk.logged()[1].ends_with("text=a long task\nover two lines"));
}

#[tokio::test]
async fn a_send_with_no_text_and_no_input_is_written_wrongly() {
    let mut r = Run::new();
    r.stdin = Terminal(true, Mutex::new(String::new()));
    let out = seat(
        &r.context(),
        SeatCommand::Send {
            name: "x-y".into(),
            way: WayArg::Wake,
            text: None,
            id: None,
        },
    )
    .await;
    assert_eq!(out.code, WRITTEN_WRONGLY);
    assert_eq!(code_of(&out), "seat-cli-no-text");
    assert_eq!(r.desk.logged(), Vec::<String>::new());
}

#[tokio::test]
async fn a_message_that_brings_a_stopped_seat_back_says_so() {
    let r = Run::new();
    *r.desk.sent.lock().unwrap() = Some(wire::send_answer::Answer::Sent(wire::send_answer::Sent {
        message_id: "m9".into(),
        resumed: true,
    }));
    let out = seat(
        &r.context(),
        SeatCommand::Send {
            name: "x-y".into(),
            way: WayArg::Wake,
            text: Some("up".into()),
            id: None,
        },
    )
    .await;
    assert!(out.stdout.contains("starts again"));
}

#[tokio::test]
async fn stop_asks_then_waits_and_says_when_it_is_over() {
    let r = Run::new();
    let out = seat(&r.context(), SeatCommand::Stop { name: "x-y".into() }).await;
    assert_eq!(
        r.desk.logged(),
        vec![
            "list_seats",
            "stop id=id-1 seat=x-y",
            "wait_stopped seat=x-y"
        ]
    );
    assert_eq!((out.code, out.stdout.as_str()), (0, "stopped x-y\n"));
}

/// The seat decides whether there was a run to stop, and the command only says it: a list that still shows the seat as stopped
/// (it is a projection, and may be behind a resume or a wake) does not keep the stop from being asked.
#[tokio::test]
async fn a_stop_is_asked_though_the_list_still_says_stopped_and_the_seats_answer_is_what_is_said() {
    let r = Run::new();
    r.desk
        .seats
        .lock()
        .unwrap()
        .push(row("x-y", "developer", wire::StateKind::StateStopped));
    let out = seat(&r.context(), SeatCommand::Stop { name: "x-y".into() }).await;
    assert_eq!(
        r.desk.logged(),
        vec![
            "list_seats",
            "stop id=id-1 seat=x-y",
            "wait_stopped seat=x-y"
        ]
    );
    assert_eq!((out.code, out.stdout.as_str()), (0, "stopped x-y\n"));
}

#[tokio::test]
async fn a_stop_of_a_seat_that_had_no_run_says_so_and_waits_for_nothing() {
    let r = Run::new();
    *r.desk.no_run.lock().unwrap() = true;
    let out = seat(&r.context(), SeatCommand::Stop { name: "x-y".into() }).await;
    assert_eq!(r.desk.logged(), vec!["list_seats", "stop id=id-1 seat=x-y"]);
    assert_eq!(
        (out.code, out.stdout.as_str()),
        (0, "x-y has no run of it to stop\n")
    );
    let json = Run::new();
    *json.desk.no_run.lock().unwrap() = true;
    let ctx = Context {
        json: true,
        ..json.context()
    };
    let out = seat(&ctx, SeatCommand::Stop { name: "x-y".into() }).await;
    let value: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(
        value,
        serde_json::json!({"seat": "x-y", "stopped": false, "run": "none"})
    );
}

#[tokio::test]
async fn a_stop_that_is_not_over_in_time_is_a_failure_and_says_it_is_stopping_still() {
    let r = Run::new();
    *r.desk.not_over.lock().unwrap() = true;
    let out = seat(&r.context(), SeatCommand::Stop { name: "x-y".into() }).await;
    assert_eq!(out.code, REFUSED);
    assert_eq!(code_of(&out), "seat-cli-stop-not-over");
}

#[tokio::test]
async fn close_names_a_worktree_that_is_kept() {
    let r = Run::new();
    *r.desk.closed.lock().unwrap() = Some(wire::close_seat_answer::Answer::Closed(
        wire::close_seat_answer::Closed {
            seat: "x-y".into(),
            kept_worktree: "/trees/x-y".into(),
        },
    ));
    let out = seat(&r.context(), SeatCommand::Close { name: "x-y".into() }).await;
    assert!(out.stdout.starts_with("closed x-y\n"));
    assert!(out.stdout.contains("/trees/x-y is kept"));
}

// --- the transcript and what an agent wrote --------------------------------------------------------------------------------------------

fn turn(text: &str, cut: bool) -> wire::Turn {
    wire::Turn {
        messages: vec![wire::TurnMessage {
            id: "m1".into(),
            from: String::new(),
            way: door_proto::agent::v1::Way::Wake as i32,
            text: "check the tests".into(),
            again: false,
        }],
        text: text.into(),
        how: wire::TurnHow::TurnAnswered as i32,
        cut,
    }
}

#[tokio::test]
async fn the_transcript_shows_each_turn_with_the_messages_it_answered_and_says_a_cut_turn_is_cut() {
    let r = Run::new();
    *r.desk.turns.lock().unwrap() = vec![turn("all green", false), turn("half", true)];
    let out = seat(
        &r.context(),
        SeatCommand::Transcript {
            name: Some("x-y".into()),
            how: None,
        },
    )
    .await;
    assert!(out.stdout.contains("turn 1 (answered)"));
    assert!(out.stdout.contains("you -> m1 (wake): check the tests"));
    assert!(out.stdout.contains("answer: all green"));
    assert_eq!(out.stdout.matches("cut in the seat's copy").count(), 1);
}

/// What an agent wrote cannot move the cursor of the terminal, set its title or hide what follows.
#[tokio::test]
async fn control_characters_of_what_an_agent_wrote_never_reach_the_terminal() {
    let evil = "ok\u{1b}]0;owned\u{7}\u{1b}[2J\rgone\u{8}";
    let mut r = Run::new();
    *r.desk.turns.lock().unwrap() = vec![turn(evil, false)];
    let mut titled = row("amber-quiet-heron", "planner", wire::StateKind::StateIdle);
    titled.title = evil.into();
    *r.desk.seats.lock().unwrap() = vec![titled];
    *r.desk.entries.lock().unwrap() = vec![wire::Entry {
        name: "calm-amber-otter".into(),
        kind: wire::EntryKind::EntryPermission as i32,
        from: "amber-quiet-heron".into(),
        until: None,
        what: evil.into(),
        ..wire::Entry::default()
    }];
    for command in [
        SeatCommand::List,
        SeatCommand::Transcript {
            name: Some("amber-quiet-heron".into()),
            how: None,
        },
    ] {
        let out = seat(&r.context(), command).await;
        assert!(
            !out.stdout.chars().any(|c| c.is_control() && c != '\n'),
            "{:?}",
            out.stdout
        );
    }
    let out = inbox(&r.context(), None).await;
    assert!(
        !out.stdout.chars().any(|c| c.is_control() && c != '\n'),
        "{:?}",
        out.stdout
    );
    r.json = true;
    let out = seat(&r.context(), SeatCommand::List).await;
    assert!(!out.stdout.chars().any(|c| c.is_control() && c != '\n'));
}

/// What an ask would do is an agent's text: `inbox show` makes it safe too, and a list that cuts it for length says so, in text and
/// in JSON, while `inbox show` has the whole.
#[tokio::test]
async fn an_ask_is_shown_safe_and_what_is_cut_for_length_says_so() {
    let evil = "rm -rf \u{1b}]0;owned\u{7}\u{1b}[2J\rgone";
    let long = format!("Bash: {}END", "x".repeat(500));
    let mut r = Run::new();
    *r.desk.entries.lock().unwrap() = vec![
        wire::Entry {
            name: "calm-amber-otter".into(),
            kind: wire::EntryKind::EntryPermission as i32,
            from: "brisk-copper-moth".into(),
            what: evil.into(),
            ..wire::Entry::default()
        },
        wire::Entry {
            name: "keen-violet-finch".into(),
            kind: wire::EntryKind::EntryPermission as i32,
            from: "brisk-copper-moth".into(),
            what: long.clone(),
            ..wire::Entry::default()
        },
    ];
    let out = inbox(&r.context(), None).await;
    assert!(
        !out.stdout.chars().any(|c| c.is_control() && c != '\n'),
        "{:?}",
        out.stdout
    );
    assert!(
        out.stdout.contains("[cut: 309 more characters"),
        "{}",
        out.stdout
    );
    assert!(
        !out.stdout.contains("END"),
        "the end of the text is not shown, and the cut is"
    );
    r.json = true;
    let out = inbox(&r.context(), None).await;
    assert!(
        out.stdout.contains("[cut: 309 more characters"),
        "{}",
        out.stdout
    );
    assert!(
        !out.stdout.chars().any(|c| c.is_control() && c != '\n'),
        "{:?}",
        out.stdout
    );
    // `show` has the whole text, and the whole of it is safe to print.
    *r.desk.entry_shown.lock().unwrap() = Some(wire::show_entry_answer::Answer::Shown(
        wire::show_entry_answer::Shown {
            entry: Some(r.desk.entries.lock().unwrap()[1].clone()),
            detail: format!("{long}\u{1b}[31m"),
            options: vec!["allow-once".into(), "deny".into()],
        },
    ));
    r.json = false;
    let out = inbox(
        &r.context(),
        Some(InboxCommand::Show {
            name: "keen".into(),
        }),
    )
    .await;
    assert!(out.stdout.contains("END"), "{}", out.stdout);
    assert!(
        !out.stdout
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t'),
        "{:?}",
        out.stdout
    );
}

// --- the inbox -----------------------------------------------------------------------------------------------------------------------------

fn entries(r: &Run) {
    *r.desk.entries.lock().unwrap() = vec![
        wire::Entry {
            name: "calm-amber-otter".into(),
            kind: wire::EntryKind::EntryPermission as i32,
            from: "brisk-copper-moth".into(),
            until: stamp(18 * 3600 + 47 * 60),
            what: "Bash: rm -rf build/".into(),
            ..wire::Entry::default()
        },
        wire::Entry {
            name: "keen-violet-finch".into(),
            kind: wire::EntryKind::EntryMayBeLost as i32,
            from: "amber-quiet-heron".into(),
            until: None,
            what: "\"check the tests\"".into(),
            ..wire::Entry::default()
        },
    ];
}

#[tokio::test]
async fn the_inbox_is_listed_with_the_columns_of_the_proposal() {
    let r = Run::new();
    entries(&r);
    let out = inbox(&r.context(), None).await;
    let lines: Vec<&str> = out.stdout.lines().collect();
    assert_eq!(
        lines[0].split_whitespace().collect::<Vec<_>>(),
        ["NAME", "KIND", "FROM", "UNTIL", "WHAT"]
    );
    let words: Vec<&str> = lines[1].split_whitespace().collect();
    assert_eq!(
        &words[..5],
        [
            "calm-amber-otter",
            "permission",
            "brisk-copper-moth",
            "18:47",
            "Bash:"
        ]
    );
    assert!(lines[1].ends_with("Bash: rm -rf build/"));
    assert!(lines[2].contains("may be lost"));
    assert!(lines[2].split_whitespace().any(|w| w == "-"));
    assert!(lines[2].ends_with("\"check the tests\""));
}

#[tokio::test]
async fn the_json_of_the_inbox_has_the_names_of_the_columns() {
    let mut r = Run::new();
    r.json = true;
    entries(&r);
    let out = inbox(&r.context(), Some(InboxCommand::List { all: false })).await;
    let value: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(value[0]["name"], "calm-amber-otter");
    assert_eq!(value[0]["kind"], "permission");
    assert_eq!(value[0]["from"], "brisk-copper-moth");
    assert_eq!(value[0]["until"], "1970-01-01T18:47:00+00:00");
    assert_eq!(value[1]["kind"], "may be lost");
    assert_eq!(value[1]["until"], serde_json::Value::Null);
}

#[tokio::test]
async fn an_answer_goes_to_the_entry_whose_name_begins_so_under_one_id() {
    let r = Run::new();
    entries(&r);
    let out = inbox(
        &r.context(),
        Some(InboxCommand::Answer {
            name: "calm".into(),
            answer: "allow-once".into(),
        }),
    )
    .await;
    assert_eq!(
        r.desk.logged(),
        vec![
            "list_inbox",
            "answer_entry id=id-1 name=calm-amber-otter answer=allow-once"
        ]
    );
    assert_eq!(out.stdout, "answered calm-amber-otter\n");
}

#[tokio::test]
async fn an_answer_that_waits_for_the_runner_says_so_and_one_that_came_too_late_is_a_failure() {
    let r = Run::new();
    *r.desk.entry.lock().unwrap() =
        Some(wire::entry_answer::Answer::Done(wire::entry_answer::Done {
            name: "c-a".into(),
            waits: true,
            late: false,
        }));
    let out = inbox(
        &r.context(),
        Some(InboxCommand::Answer {
            name: "c-a".into(),
            answer: "deny".into(),
        }),
    )
    .await;
    assert_eq!(out.code, 0);
    assert!(out
        .stdout
        .contains("passed on when the runner can be reached"));
    *r.desk.entry.lock().unwrap() =
        Some(wire::entry_answer::Answer::Done(wire::entry_answer::Done {
            name: "c-a".into(),
            waits: false,
            late: true,
        }));
    let out = inbox(
        &r.context(),
        Some(InboxCommand::Answer {
            name: "c-a".into(),
            answer: "deny".into(),
        }),
    )
    .await;
    assert_eq!(out.code, REFUSED);
    assert_eq!(code_of(&out), "seat-cli-answer-late");
}

#[tokio::test]
async fn an_entry_that_ended_and_a_command_that_does_not_fit_the_kind_are_refused_naming_what_fits()
{
    let r = Run::new();
    *r.desk.entry.lock().unwrap() = Some(wire::entry_answer::Answer::Refused(wire::Refused {
        entry: "c-a".into(),
        since: stamp(18 * 3600 + 47 * 60),
        how: "declined".into(),
        ..refused(wire::Reason::EntryEnded)
    }));
    let out = inbox(
        &r.context(),
        Some(InboxCommand::Dismiss { name: "c-a".into() }),
    )
    .await;
    assert_eq!(code_of(&out), "seat-cli-entry-ended");
    assert!(out.stderr.contains("c-a") && out.stderr.contains("18:47"));
    assert!(
        out.stderr
            .contains("declined because nobody had answered in time"),
        "{}",
        out.stderr
    );
    *r.desk.entry.lock().unwrap() = Some(wire::entry_answer::Answer::Refused(wire::Refused {
        entry: "c-a".into(),
        kinds: vec![wire::EntryKind::EntryMayBeLost as i32],
        ..refused(wire::Reason::WrongKind)
    }));
    let out = inbox(
        &r.context(),
        Some(InboxCommand::Resend { name: "c-a".into() }),
    )
    .await;
    assert_eq!(code_of(&out), "seat-cli-wrong-kind");
    assert!(out.stderr.contains("may be lost"));
}

#[tokio::test]
async fn an_entry_beginning_that_is_not_unique_names_the_matches() {
    let r = Run::new();
    *r.desk.entries.lock().unwrap() = vec![
        wire::Entry {
            name: "calm-amber-otter".into(),
            ..wire::Entry::default()
        },
        wire::Entry {
            name: "calm-red-fox".into(),
            ..wire::Entry::default()
        },
    ];
    let out = inbox(
        &r.context(),
        Some(InboxCommand::Dismiss {
            name: "calm".into(),
        }),
    )
    .await;
    assert_eq!(code_of(&out), "seat-cli-ambiguous-entry");
    assert!(out.stderr.contains("calm-amber-otter, calm-red-fox"));
    assert_eq!(r.desk.logged(), vec!["list_inbox"]);
}

#[tokio::test]
async fn inbox_show_prints_all_of_an_entry_and_its_options() {
    let r = Run::new();
    entries(&r);
    let entry = r.desk.entries.lock().unwrap()[0].clone();
    *r.desk.entry_shown.lock().unwrap() = Some(wire::show_entry_answer::Answer::Shown(
        wire::show_entry_answer::Shown {
            entry: Some(entry),
            detail: "rm -rf build/\nin /work".into(),
            options: vec!["allow-once".into(), "deny".into()],
        },
    ));
    let out = inbox(
        &r.context(),
        Some(InboxCommand::Show {
            name: "calm".into(),
        }),
    )
    .await;
    assert!(out.stdout.contains("rm -rf build/\nin /work"));
    assert!(out.stdout.contains("options\n  allow-once\n  deny"));
}

// --- settings and the daemon's stop -------------------------------------------------------------------------------------------------------------

fn setting(name: &str, seconds: i64, file: &str) -> wire::Setting {
    wire::Setting {
        name: name.into(),
        value: Some(wire::setting::Value::Time(prost_types::Duration {
            seconds,
            nanos: 0,
        })),
        file: file.into(),
    }
}

#[tokio::test]
async fn config_show_names_each_setting_with_its_value_and_where_it_comes_from() {
    let r = Run::new();
    *r.desk.settings.lock().unwrap() = vec![
        setting("ask.wait", 300, ""),
        setting("child.give-up-after", 86_400, ""),
        setting(
            "child.longest-wait",
            60,
            "/home/alice/.ctxloom-next/config.json",
        ),
        wire::Setting {
            name: "allow_prompts_off_on_host".into(),
            value: Some(wire::setting::Value::Flag(false)),
            file: String::new(),
        },
    ];
    let out = config(&r.context(), ConfigCommand::Show).await;
    let lines: Vec<Vec<&str>> = out
        .stdout
        .lines()
        .map(|l| l.split_whitespace().collect())
        .collect();
    assert_eq!(lines[0], ["ask.wait", "5m", "default"]);
    assert_eq!(lines[1], ["child.give-up-after", "24h", "default"]);
    assert_eq!(
        lines[2],
        [
            "child.longest-wait",
            "1m",
            "/home/alice/.ctxloom-next/config.json"
        ]
    );
    assert_eq!(lines[3], ["allow_prompts_off_on_host", "off", "default"]);
}

#[tokio::test]
async fn config_show_in_json_has_the_name_the_value_and_the_source() {
    let mut r = Run::new();
    r.json = true;
    *r.desk.settings.lock().unwrap() = vec![setting("stop.wait", 10, "")];
    let out = config(&r.context(), ConfigCommand::Show).await;
    let value: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(
        value[0],
        serde_json::json!({"name": "stop.wait", "value": "10s", "source": "default"})
    );
}

#[tokio::test]
async fn the_daemons_stop_says_how_many_agents_ended_and_how_many_run_still() {
    let r = Run::new();
    *r.desk.stopped.lock().unwrap() = Some(wire::stop_daemon_answer::Stopped {
        ended: 2,
        running: 0,
    });
    let out = daemon_stop(&r.context(), true).await;
    assert_eq!(
        r.desk.logged(),
        vec!["stop_daemon id=id-1 with_agents=true"]
    );
    assert_eq!(out.stdout, "ended 2 agents; none run still\n");
    *r.desk.stopped.lock().unwrap() = Some(wire::stop_daemon_answer::Stopped {
        ended: 0,
        running: 3,
    });
    let out = daemon_stop(&r.context(), false).await;
    assert!(out.stdout.starts_with("3 agents go on running"));
}

/// Every refusal word of the daemon is one this program knows, and one it does not is said so.
#[test]
fn a_refusal_of_a_reason_that_is_not_known_is_said_so() {
    let error = refusal(
        wire::Refused {
            reason: 99,
            ..wire::Refused::default()
        },
        &crate::FixedZone(0),
    );
    assert_eq!(error.code(), "seat-cli-unknown-refusal");
}

#[tokio::test]
async fn a_fault_in_the_settings_file_is_said_with_the_file_the_key_and_what_it_may_be() {
    // The daemon reads the file; the command shows what the daemon refused with.
    let r = Run::new();
    *r.desk.settings_refused.lock().unwrap() = Some(wire::Refused {
        file: "/d/config.json".into(),
        key: "ask.wait".into(),
        allowed: vec!["a time such as 5m".into()],
        problem: "seat-config-bad-value".into(),
        ..refused(wire::Reason::ConfigInvalid)
    });
    let out = config(&r.context(), ConfigCommand::Show).await;
    assert_eq!(out.code, REFUSED);
    assert_eq!(code_of(&out), "seat-cli-config-invalid");
    assert!(out.stderr.contains("/d/config.json") && out.stderr.contains("ask.wait"));
}

#[tokio::test]
async fn the_lists_tell_times_in_the_zone_handed_in_and_json_in_utc() {
    let r = Run::new();
    listed(&r);
    let zone = crate::FixedZone(2 * 3600);
    let ctx = Context {
        zone: &zone,
        ..r.context()
    };
    let out = seat(&ctx, SeatCommand::List).await;
    assert!(
        out.stdout.contains("starts again at 20:42 (3)"),
        "{}",
        out.stdout
    );
    assert!(out.stdout.contains("usage limit until 20:42"));
    *r.desk.shown.lock().unwrap() = Some(shown());
    let out = seat(&ctx, SeatCommand::Show { name: "x-y".into() }).await;
    assert!(out.stdout.contains("since 20:20"), "{}", out.stdout);
    let json = Context { json: true, ..ctx };
    let out = seat(&json, SeatCommand::Show { name: "x-y".into() }).await;
    let value: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(value["runs"][1]["since"], "1970-01-01T17:02:00+00:00");
    assert_eq!(value["runs"][0]["until"], serde_json::Value::Null);
}

// --- following a seat: `seat transcript watch` ---------------------------------------------------------------------------------------

fn watched(
    items: Vec<wire::watch_item::Item>,
    after: i64,
    turn: u32,
    offset: u64,
) -> Result<wire::WatchAnswer, CliError> {
    Ok(wire::WatchAnswer {
        answer: Some(wire::watch_answer::Answer::Watched(
            wire::watch_answer::Watched {
                items: items
                    .into_iter()
                    .map(|item| wire::WatchItem { item: Some(item) })
                    .collect(),
                cursor: Some(wire::WatchCursor {
                    begun: true,
                    after,
                    run: "x-y.1".into(),
                    turn,
                    offset,
                    check: 0,
                }),
            },
        )),
    })
}

fn piece(text: &str) -> wire::watch_item::Item {
    wire::watch_item::Item::Piece(text.into())
}

fn gone() -> Result<wire::WatchAnswer, CliError> {
    Err(CliError::DaemonGone {
        attempts: 4,
        ext_err_txt: "refused".into(),
    })
}

async fn watch_x(r: &Run) -> Outcome {
    seat(
        &r.context(),
        SeatCommand::Transcript {
            name: None,
            how: Some(TranscriptCommand::Watch { name: "x-y".into() }),
        },
    )
    .await
}

/// RUN-WATCH-001: what was shown is what the daemon said came next, once, in order; each call is made with the cursor of the answer before,
/// and a daemon that is gone is asked again with the same one, so that nothing is lost and nothing repeated.
#[tokio::test]
async fn a_watch_shows_the_pieces_in_order_and_asks_again_with_the_cursor_it_was_given() {
    let r = Run::new();
    {
        let mut script = r.desk.watches.lock().unwrap();
        script.push_back(watched(vec![piece("one")], 0, 1, 3));
        script.push_back(gone());
        script.push_back(watched(vec![piece("two"), piece("three")], 0, 1, 11));
    }
    let out = watch_x(&r).await;
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(out.stdout, "onetwothree\n");
    let asked: Vec<String> = r
        .desk
        .logged()
        .into_iter()
        .filter(|l| l.starts_with("watch"))
        .collect();
    assert_eq!(asked.len(), 4, "{asked:?}");
    assert!(asked[0].contains("begun=false"));
    assert!(asked[1].contains("begun=true") && asked[1].contains("offset=3"));
    assert_eq!(
        asked[1], asked[2],
        "the same cursor after the daemon was gone"
    );
    assert!(asked[3].contains("offset=11"));
}

/// A turn that ended after its pieces were shown is not shown again; one that was never shown as pieces is shown with its text.
#[tokio::test]
async fn a_turn_is_shown_with_its_text_only_when_its_pieces_were_not() {
    let r = Run::new();
    let turn = |text: &str, shown: bool| {
        wire::watch_item::Item::Turn(wire::WatchedTurn {
            how: wire::TurnHow::TurnAnswered as i32,
            text: text.into(),
            shown,
        })
    };
    r.desk.watches.lock().unwrap().push_back(watched(
        vec![
            piece("the tests pass"),
            turn("the tests pass", true),
            turn("the docs are done", false),
        ],
        2,
        0,
        0,
    ));
    let out = watch_x(&r).await;
    assert_eq!(out.stdout, "the tests pass\nthe docs are done\n");
}

/// What an agent writes in pieces cannot move the terminal, also when an escape sequence is cut between two pieces.
#[tokio::test]
async fn a_sequence_cut_between_two_pieces_reaches_the_terminal_as_nothing() {
    let r = Run::new();
    r.desk.watches.lock().unwrap().push_back(watched(
        vec![
            piece("red \u{1b}[3"),
            piece("1mnot red \u{1b}]0;ti"),
            piece("tle\u{7}\rdone"),
        ],
        0,
        1,
        0,
    ));
    let out = watch_x(&r).await;
    assert!(
        !out.stdout
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t'),
        "{:?}",
        out.stdout
    );
    assert!(out.stdout.contains("red "));
}

/// `--format json`: one object for each thing shown, a line each.
#[tokio::test]
async fn a_json_watch_is_one_object_to_a_line() {
    let mut r = Run::new();
    r.json = true;
    r.desk
        .watches
        .lock()
        .unwrap()
        .push_back(watched(vec![piece("a\u{1b}b"), piece("c")], 0, 1, 4));
    let out = watch_x(&r).await;
    let lines: Vec<serde_json::Value> = out
        .stdout
        .lines()
        .map(|l| serde_json::from_str(l).expect("a line is one object"))
        .collect();
    assert_eq!(lines[0]["piece"], "a\u{1b}b");
    assert_eq!(lines[1]["piece"], "c");
    assert_eq!(lines[2]["closed"], true);
    assert_eq!(lines.len(), 3);
}
