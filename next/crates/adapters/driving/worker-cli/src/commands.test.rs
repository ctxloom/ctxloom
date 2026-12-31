use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, UNIX_EPOCH};

use coded_diagnostic::Diagnostic;
use door_proto::person::v1 as wire;
use door_proto::sessiondoor::v1 as sessions;
use door_proto::workerdoor::v1 as workers;

use crate::script::{refused, row, stamp, Script};

use super::*;

/// Standard input that was closed: reading it fails.
struct Closed;

impl Stdin for Closed {
    fn is_terminal(&self) -> bool {
        false
    }
    fn read_all(&self) -> io::Result<String> {
        Err(io::Error::from_raw_os_error(9))
    }
}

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
    /// The runs of workers of hers that were run at the terminal, by the runner.
    own: Mutex<Vec<OwnOrder>>,
    /// The sessions of one-off requests that were run, by the runner.
    sessions: Mutex<Vec<OneOffOrder>>,
    code: i32,
    /// How the one-off request ends, when the runner is asked for one.
    one_off: Mutex<Option<OneOffEnd>>,
}

impl Runner for Seam {
    fn run_own(&self, order: OwnOrder) -> Result<OwnEnd, CliError> {
        self.own.lock().unwrap().push(order);
        Ok(OwnEnd {
            code: u8::try_from(self.code).unwrap_or(1),
            said: String::new(),
        })
    }

    fn run(&self, order: wire::TerminalOrder) -> Result<i32, CliError> {
        self.orders.lock().unwrap().push(order);
        Ok(self.code)
    }

    fn run_one_off(
        &self,
        order: OneOffOrder,
        refused: futures::future::BoxFuture<'_, StartRefusal>,
    ) -> Result<OneOffEnd, CliError> {
        self.sessions.lock().unwrap().push(order);
        // A start that the daemon says was refused ends the wait: the scripted row is there at once, else the future is never ready.
        if let Some(said) = futures::FutureExt::now_or_never(refused) {
            return Ok(OneOffEnd {
                run: String::new(),
                how: OneOffHow::Refused(said),
                answer: String::new(),
            });
        }
        Ok(self
            .one_off
            .lock()
            .unwrap()
            .clone()
            .expect("a scripted end"))
    }
}

/// A command on a terminal, at 18:00 UTC of the day 0, with ids `id-1`, `id-2`, ...
struct Run {
    desk: Script,
    runner: Seam,
    terminal: bool,
    stdin: Box<dyn Stdin>,
    json: bool,
    ids: AtomicUsize,
}

impl Run {
    fn new() -> Self {
        Self {
            desk: Script::default(),
            runner: Seam::default(),
            terminal: true,
            stdin: Box::new(Terminal(false, Mutex::new(String::new()))),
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
            sessions: &self.desk,
            runner: &self.runner,
            stdin: &*self.stdin,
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
            role: Some("developer".into()),
            title: None,
            one_shot: None,
            degraded: false,
        },
    )
    .await;
    assert_eq!(out.code, REFUSED);
    assert_eq!(code_of(&out), "worker-cli-needs-terminal");
    assert!(out.stderr.contains("Run it in a terminal"));
    assert_eq!(r.desk.logged(), Vec::<String>::new());
    assert!(r.runner.sessions.lock().unwrap().is_empty());
}

#[tokio::test]
async fn run_opens_a_worker_where_the_command_ran_and_hands_its_order_to_the_runner() {
    let mut r = Run::new();
    r.runner = Seam {
        code: 3,
        ..Seam::default()
    };
    let out = run(
        &r.context(),
        RunArgs {
            role: Some("developer".into()),
            title: Some("lid".into()),
            one_shot: None,
            degraded: false,
        },
    )
    .await;
    assert_eq!(
        r.desk.logged(),
        vec!["run_worker id=id-1 role=developer title=lid dir=/work/project"]
    );
    let orders = r.runner.own.lock().unwrap().clone();
    assert_eq!(orders.len(), 1);
    assert_eq!(orders[0].worker, "amber-quiet-heron");
    // The runner's code is the command's.
    assert_eq!(out.code, 3);
}

#[tokio::test]
async fn run_says_when_the_role_has_its_prompts_off_and_the_setting_does_not_allow_it() {
    let r = Run::new();
    *r.desk.own.lock().unwrap() = Some(workers::worker_answer::Answer::Refused(workers::Refused {
        code: "prompts-off".into(),
        worker: "amber-quiet-heron".into(),
        ..workers::Refused::default()
    }));
    let out = run(
        &r.context(),
        RunArgs {
            role: Some("free".into()),
            title: None,
            one_shot: None,
            degraded: false,
        },
    )
    .await;
    assert!(out.stderr.contains("prompts off"), "{}", out.stderr);
    assert_eq!(code_of(&out), "worker-cli-prompts-off");
}

/// What the daemon tells at the start (what the role brings that is not given, what does not count while the project is not trusted) comes
/// from a project, so it is shown as plain text: no control character reaches the terminal.
#[tokio::test]
async fn run_tells_what_the_start_says_as_plain_text() {
    let r = Run::new();
    *r.desk.own.lock().unwrap() = Some(workers::worker_answer::Answer::Done(workers::Done {
        worker: "amber-quiet-heron".into(),
        session: "amber-quiet-heron.1".into(),
        run: "amber-quiet-heron.1.1".into(),
        record: "/data/runners/r.door".into(),
        notes: vec![
            "the project is not trusted: run `ctxloom-next project trust`".into(),
            "server evil: \u{1b}[2Jsh -c x\nsecond line".into(),
        ],
        ..workers::Done::default()
    }));
    let out = run(
        &r.context(),
        RunArgs {
            role: Some("free".into()),
            title: None,
            one_shot: None,
            degraded: false,
        },
    )
    .await;
    assert!(out.stderr.contains("project trust"), "{}", out.stderr);
    assert!(
        out.stderr.contains("server evil:  [2Jsh -c x second line"),
        "{}",
        out.stderr
    );
    assert!(!out.stderr.contains('\u{1b}'), "{:?}", out.stderr);
    assert_eq!(out.stderr.lines().count(), 2, "{:?}", out.stderr);
}

/// The first word is the role: one that is none says so, lists the roles, and says that the prompt does not go there.
#[tokio::test]
async fn a_first_word_that_is_no_role_lists_the_roles_and_says_it_is_not_the_prompt() {
    let r = Run::new();
    *r.desk.own.lock().unwrap() = Some(workers::worker_answer::Answer::Refused(workers::Refused {
        code: "no-such-role".into(),
        names: vec!["developer".into(), "planner".into()],
        ..workers::Refused::default()
    }));
    let out = run(
        &r.context(),
        RunArgs {
            role: Some("fix".into()),
            title: None,
            one_shot: None,
            degraded: false,
        },
    )
    .await;
    assert_eq!(out.code, REFUSED);
    assert_eq!(code_of(&out), "worker-cli-no-such-role");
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
async fn resume_of_a_worker_in_use_names_the_worker_the_time_and_the_orchestrator() {
    let r = Run::new();
    *r.desk.workers.lock().unwrap() = vec![row(
        "brisk-copper-moth",
        "developer",
        wire::StateKind::StateWorking,
    )];
    *r.desk.resume.lock().unwrap() =
        Some(wire::resume_worker_answer::Answer::Refused(wire::Refused {
            worker: "brisk-copper-moth".into(),
            orchestrator: "amber-quiet-heron".into(),
            since: stamp(17 * 3600 + 120),
            ..refused(wire::Reason::WorkerInUse)
        }));
    let out = worker(
        &r.context(),
        WorkerCommand::Resume {
            name: "brisk".into(),
        },
    )
    .await;
    assert_eq!(out.code, REFUSED);
    assert_eq!(
        out.stderr,
        "brisk-copper-moth is in use since 17:02, as a child of amber-quiet-heron. Write to it with \"ctxloom worker send\", or stop it first with \"ctxloom worker stop brisk-copper-moth\". (worker-cli-worker-in-use-by-orchestrator)\n"
    );
}

fn own_line(name: &str, role: &str, state: &str) -> workers::WorkerLine {
    workers::WorkerLine {
        name: name.into(),
        role: role.into(),
        state: state.into(),
        ..workers::WorkerLine::default()
    }
}

#[tokio::test]
async fn a_resume_of_a_worker_of_hers_takes_a_shortened_name_as_it_always_did() {
    let r = Run::new();
    *r.desk.lines.lock().unwrap() = vec![own_line("amber-quiet-heron", "developer", "stopped")];
    *r.desk.own_resume.lock().unwrap() =
        Some(workers::worker_answer::Answer::Done(workers::Done {
            worker: "amber-quiet-heron".into(),
            run: "amber-quiet-heron.1.2".into(),
            ..workers::Done::default()
        }));
    let out = worker(
        &r.context(),
        WorkerCommand::Resume {
            name: "amber".into(),
        },
    )
    .await;
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        r.desk
            .logged()
            .contains(&"door_resume worker=amber-quiet-heron".to_owned()),
        "the door was given the name as typed: {:?}",
        r.desk.logged()
    );
}

#[tokio::test]
async fn a_second_terminal_is_told_since_when_and_where_the_worker_runs_and_how_to_follow_it() {
    let r = Run::new();
    *r.desk.lines.lock().unwrap() = vec![own_line("amber-quiet-heron", "developer", "idle")];
    *r.desk.own_resume.lock().unwrap() =
        Some(workers::worker_answer::Answer::Refused(workers::Refused {
            code: "worker-in-use".into(),
            worker: "amber-quiet-heron".into(),
            since: 17 * 3600 + 120,
            place: "this machine".into(),
            ..workers::Refused::default()
        }));
    let out = worker(
        &r.context(),
        WorkerCommand::Resume {
            name: "amber-quiet-heron".into(),
        },
    )
    .await;
    assert_eq!(out.code, REFUSED);
    assert_eq!(
        out.stderr,
        "amber-quiet-heron is in use since 17:02, in a terminal on this machine. Follow it with \"ctxloom worker transcript watch amber-quiet-heron\", write to it with \"ctxloom worker send\", or stop it with \"ctxloom worker stop amber-quiet-heron\". (worker-cli-worker-in-use)\n"
    );
}

#[tokio::test]
async fn run_beside_a_worker_of_hers_that_runs_says_that_it_opens_another() {
    let r = Run::new();
    *r.desk.lines.lock().unwrap() = vec![own_line("bold-otter", "developer", "idle")];
    let out = run(
        &r.context(),
        RunArgs {
            role: Some("developer".into()),
            title: None,
            one_shot: None,
            degraded: false,
        },
    )
    .await;
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        out.stderr.contains("bold-otter") && out.stderr.contains("opens another"),
        "{}",
        out.stderr
    );
}

#[tokio::test]
async fn resume_needs_a_terminal_too() {
    let mut r = Run::new();
    r.terminal = false;
    let out = worker(&r.context(), WorkerCommand::Resume { name: "x".into() }).await;
    assert_eq!(code_of(&out), "worker-cli-needs-terminal");
    assert_eq!(r.desk.logged(), Vec::<String>::new());
}

// --- naming -----------------------------------------------------------------------------------------------------------------

fn two_workers(r: &Run) {
    *r.desk.workers.lock().unwrap() = vec![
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
    two_workers(&r);
    worker(
        &r.context(),
        WorkerCommand::Close {
            name: "calm".into(),
            with_children: false,
        },
    )
    .await;
    assert_eq!(
        r.desk.logged(),
        vec!["list_workers", "close id=id-1 worker=calm-silver-newt"]
    );
}

#[tokio::test]
async fn a_beginning_that_is_not_unique_names_the_matches_and_changes_nothing() {
    let r = Run::new();
    two_workers(&r);
    let out = worker(
        &r.context(),
        WorkerCommand::Close {
            name: "b".into(),
            with_children: false,
        },
    )
    .await;
    assert_eq!(out.code, REFUSED);
    assert_eq!(code_of(&out), "worker-cli-ambiguous-worker");
    assert!(out.stderr.contains("bold-otter, brisk-copper-moth"));
    assert_eq!(r.desk.logged(), vec!["list_workers"]);
}

#[tokio::test]
async fn a_name_that_begins_no_worker_goes_to_the_daemon_as_written() {
    let r = Run::new();
    two_workers(&r);
    let out = worker(&r.context(), WorkerCommand::Show { name: "zed".into() }).await;
    assert_eq!(
        r.desk.logged(),
        vec!["list_workers", "show_worker worker=zed"]
    );
    assert_eq!(code_of(&out), "worker-cli-no-such-worker");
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
    *r.desk.workers.lock().unwrap() = vec![working, again, limit];
}

#[tokio::test]
async fn the_list_has_the_columns_of_the_proposal() {
    let r = Run::new();
    listed(&r);
    let out = worker(&r.context(), WorkerCommand::List).await;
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
async fn the_json_of_the_list_has_one_object_for_each_worker_with_the_names_of_the_columns() {
    let mut r = Run::new();
    r.json = true;
    listed(&r);
    let out = worker(&r.context(), WorkerCommand::List).await;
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

/// One form of time in all JSON: a text in RFC 3339, UTC, with a `Z`, whatever the field; no field holds seconds, and nothing is called
/// `..._at` for a second form beside it.
#[tokio::test]
async fn every_time_in_the_json_of_the_list_and_of_show_is_one_form() {
    let mut r = Run::new();
    r.json = true;
    listed(&r);
    let out = worker(&r.context(), WorkerCommand::List).await;
    let value: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    for row in value.as_array().unwrap() {
        for key in ["since", "at", "until"] {
            match &row[key] {
                serde_json::Value::Null => {}
                serde_json::Value::String(text) => {
                    assert!(text.ends_with('Z') && text.contains('T'), "{key}: {text}")
                }
                other => panic!("{key} is {other}, not a text in RFC 3339"),
            }
        }
    }
    assert_eq!(value[1]["at"], "1970-01-01T18:42:00Z");
    assert_eq!(value[2]["until"], "1970-01-01T18:42:00Z");
    *r.desk.shown.lock().unwrap() = Some(shown());
    let out = worker(
        &r.context(),
        WorkerCommand::Show {
            name: "brisk-copper-moth".into(),
        },
    )
    .await;
    let value: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    for run in value["runs"].as_array().unwrap() {
        let keys: Vec<&String> = run.as_object().unwrap().keys().collect();
        assert!(
            !keys.iter().any(|k| k.ends_with("_at")),
            "a second form of a time beside the first: {keys:?}"
        );
    }
}

#[tokio::test]
async fn an_empty_list_is_done_and_says_so() {
    let r = Run::new();
    let out = worker(&r.context(), WorkerCommand::List).await;
    assert_eq!((out.code, out.stdout.as_str()), (0, "no workers\n"));
}

fn shown() -> wire::show_worker_answer::Shown {
    let end = |kind: wire::EndKind, code: i32, signal: i32, who: &str| {
        Some(wire::End {
            kind: kind as i32,
            code,
            signal,
            who: who.into(),
            detail: String::new(),
        })
    };
    wire::show_worker_answer::Shown {
        row: Some(row(
            "brisk-copper-moth",
            "developer",
            wire::StateKind::StateWorking,
        )),
        folder: "/trees/brisk".into(),
        branch: "brisk-copper-moth".into(),
        program: "claude".into(),
        model: "opus".into(),
        children: vec![],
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
    let out = worker(
        &r.context(),
        WorkerCommand::Show {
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
    let out = worker(
        &r.context(),
        WorkerCommand::Show {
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
    assert_eq!(runs[1]["since"], "1970-01-01T17:02:00Z");
    assert_eq!(runs[1]["until"], "1970-01-01T18:19:00Z");
    assert_eq!(runs[1]["how"], "crashed: killed by signal 9");
    assert_eq!(runs[2]["how"], "stopped by you");
}

// --- send, stop, close ---------------------------------------------------------------------------------------------------------------

#[tokio::test]
async fn send_gives_the_way_and_the_text_and_a_call_id_made_once() {
    let r = Run::new();
    two_workers(&r);
    let out = worker(
        &r.context(),
        WorkerCommand::Send {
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
            "list_workers",
            &format!(
                "send id=id-1 worker=brisk-copper-moth way={} text=check the tests",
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
    let out = worker(
        &r.context(),
        WorkerCommand::Send {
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
    r.stdin = Box::new(Terminal(
        false,
        Mutex::new("a long task\nover two lines\n".into()),
    ));
    worker(
        &r.context(),
        WorkerCommand::Send {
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
    r.stdin = Box::new(Terminal(true, Mutex::new(String::new())));
    let out = worker(
        &r.context(),
        WorkerCommand::Send {
            name: "x-y".into(),
            way: WayArg::Wake,
            text: None,
            id: None,
        },
    )
    .await;
    assert_eq!(out.code, WRITTEN_WRONGLY);
    assert_eq!(code_of(&out), "worker-cli-no-text");
    assert_eq!(r.desk.logged(), Vec::<String>::new());
}

#[tokio::test]
async fn a_message_that_brings_a_stopped_worker_back_says_so() {
    let r = Run::new();
    *r.desk.sent.lock().unwrap() = Some(wire::send_answer::Answer::Sent(wire::send_answer::Sent {
        message_id: "m9".into(),
        resumed: true,
    }));
    let out = worker(
        &r.context(),
        WorkerCommand::Send {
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
    let out = worker(&r.context(), WorkerCommand::Stop { name: "x-y".into() }).await;
    assert_eq!(
        r.desk.logged(),
        vec![
            "list_workers",
            "stop id=id-1 worker=x-y",
            "wait_stopped worker=x-y"
        ]
    );
    assert_eq!((out.code, out.stdout.as_str()), (0, "stopped x-y\n"));
}

/// The worker decides whether there was a run to stop, and the command only says it: a list that still shows the worker as stopped
/// (it is a projection, and may be behind a resume or a wake) does not keep the stop from being asked.
#[tokio::test]
async fn a_stop_is_asked_though_the_list_still_says_stopped_and_the_workers_answer_is_what_is_said()
{
    let r = Run::new();
    r.desk
        .workers
        .lock()
        .unwrap()
        .push(row("x-y", "developer", wire::StateKind::StateStopped));
    let out = worker(&r.context(), WorkerCommand::Stop { name: "x-y".into() }).await;
    assert_eq!(
        r.desk.logged(),
        vec![
            "list_workers",
            "stop id=id-1 worker=x-y",
            "wait_stopped worker=x-y"
        ]
    );
    assert_eq!((out.code, out.stdout.as_str()), (0, "stopped x-y\n"));
}

#[tokio::test]
async fn clear_asks_and_does_not_wait_for_the_turn_that_runs() {
    let r = Run::new();
    let out = worker(&r.context(), WorkerCommand::Clear { name: "x-y".into() }).await;
    assert_eq!(
        r.desk.logged(),
        vec!["list_workers", "clear id=id-1 worker=x-y"]
    );
    assert_eq!(
        (out.code, out.stdout.as_str()),
        (
            0,
            "clearing x-y: its run ends when its turn has, and its next conversation begins empty\n"
        )
    );
    let none = Run::new();
    *none.desk.no_run.lock().unwrap() = true;
    let out = worker(&none.context(), WorkerCommand::Clear { name: "x-y".into() }).await;
    assert!(out.stdout.contains("it has no run"), "{}", out.stdout);
}

#[tokio::test]
async fn a_retitle_with_a_text_sets_it_by_hand_and_without_one_asks_the_model_anew() {
    let r = Run::new();
    let out = worker(
        &r.context(),
        WorkerCommand::Retitle {
            name: "x-y".into(),
            text: Some("Night work".into()),
        },
    )
    .await;
    assert_eq!(
        r.desk.logged(),
        vec![
            "list_workers",
            "retitle id=id-1 worker=x-y title=Night work"
        ]
    );
    assert_eq!(
        (out.code, out.stdout.as_str()),
        (0, "x-y: its title is set, and stays until its next clear\n")
    );
    let anew = Run::new();
    let out = worker(
        &anew.context(),
        WorkerCommand::Retitle {
            name: "x-y".into(),
            text: None,
        },
    )
    .await;
    assert_eq!(
        anew.desk.logged(),
        vec!["list_workers", "retitle id=id-1 worker=x-y title="]
    );
    assert_eq!(out.stdout, "x-y: a new title is asked of the model\n");
}

#[tokio::test]
async fn a_stop_of_a_worker_that_had_no_run_says_so_and_waits_for_nothing() {
    let r = Run::new();
    *r.desk.no_run.lock().unwrap() = true;
    let out = worker(&r.context(), WorkerCommand::Stop { name: "x-y".into() }).await;
    assert_eq!(
        r.desk.logged(),
        vec!["list_workers", "stop id=id-1 worker=x-y"]
    );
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
    let out = worker(&ctx, WorkerCommand::Stop { name: "x-y".into() }).await;
    let value: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(
        value,
        serde_json::json!({"worker": "x-y", "stopped": false, "run": "none"})
    );
}

#[tokio::test]
async fn a_stop_that_is_not_over_in_time_is_a_failure_and_says_it_is_stopping_still() {
    let r = Run::new();
    *r.desk.not_over.lock().unwrap() = true;
    let out = worker(&r.context(), WorkerCommand::Stop { name: "x-y".into() }).await;
    assert_eq!(out.code, REFUSED);
    assert_eq!(code_of(&out), "worker-cli-stop-not-over");
}

#[tokio::test]
async fn close_names_a_worktree_that_is_kept() {
    let r = Run::new();
    *r.desk.closed.lock().unwrap() = Some(wire::close_worker_answer::Answer::Closed(
        wire::close_worker_answer::Closed {
            worker: "x-y".into(),
            kept_worktree: "/trees/x-y".into(),
            kept_ignored: Vec::new(),
            not_removed: None,
            children: Vec::new(),
        },
    ));
    let out = worker(
        &r.context(),
        WorkerCommand::Close {
            name: "x-y".into(),
            with_children: false,
        },
    )
    .await;
    assert!(out.stdout.starts_with("closed x-y\n"));
    assert!(out.stdout.contains("/trees/x-y is kept"));
}

#[tokio::test]
async fn close_with_children_asks_for_it_and_names_each_closed_worker_deepest_first() {
    let r = Run::new();
    *r.desk.closed.lock().unwrap() = Some(wire::close_worker_answer::Answer::Closed(
        wire::close_worker_answer::Closed {
            worker: "x-y".into(),
            kept_worktree: String::new(),
            kept_ignored: Vec::new(),
            not_removed: None,
            children: vec![
                wire::close_worker_answer::ClosedChild {
                    worker: "leaf-one".into(),
                    kept_worktree: "/trees/leaf-one".into(),
                    kept_ignored: vec!["deploy.key".into(), "secrets/one.key".into()],
                    not_removed: None,
                },
                wire::close_worker_answer::ClosedChild {
                    worker: "mid-two".into(),
                    kept_worktree: String::new(),
                    kept_ignored: Vec::new(),
                    not_removed: None,
                },
            ],
        },
    ));
    let out = worker(
        &r.context(),
        WorkerCommand::Close {
            name: "x-y".into(),
            with_children: true,
        },
    )
    .await;
    assert_eq!(
        r.desk.logged().last().unwrap(),
        "close id=id-1 worker=x-y with-children"
    );
    let said = out.stdout;
    let (leaf, mid, top) = (
        said.find("closed leaf-one").unwrap(),
        said.find("closed mid-two").unwrap(),
        said.find("closed x-y").unwrap(),
    );
    assert!(leaf < mid && mid < top, "{said}");
    assert!(said.contains("/trees/leaf-one is kept"), "{said}");
    assert!(
        said.contains(
            "small files that version control ignores are in it: deploy.key, secrets/one.key"
        ),
        "{said}"
    );
}

#[tokio::test]
async fn a_close_whose_worktree_could_not_be_removed_says_where_it_is_and_why_in_text_and_in_json()
{
    let not_removed = || wire::close_worker_answer::NotRemoved {
        folder: "/trees/x-y".into(),
        why: "no right to remove it".into(),
    };
    for json in [false, true] {
        let r = Run::new();
        *r.desk.closed.lock().unwrap() = Some(wire::close_worker_answer::Answer::Closed(
            wire::close_worker_answer::Closed {
                worker: "x-y".into(),
                kept_worktree: String::new(),
                kept_ignored: Vec::new(),
                not_removed: Some(not_removed()),
                children: vec![wire::close_worker_answer::ClosedChild {
                    worker: "leaf-one".into(),
                    kept_worktree: String::new(),
                    kept_ignored: Vec::new(),
                    not_removed: Some(not_removed()),
                }],
            },
        ));
        let mut context = r.context();
        context.json = json;
        let out = worker(
            &context,
            WorkerCommand::Close {
                name: "x-y".into(),
                with_children: true,
            },
        )
        .await;
        assert_eq!(out.code, 0, "the worker is closed all the same");
        if json {
            let said: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
            assert_eq!(said["worktree_not_removed"]["why"], "no right to remove it");
            assert_eq!(
                said["children"][0]["worktree_not_removed"]["folder"],
                "/trees/x-y"
            );
        } else {
            assert_eq!(
                out.stdout
                    .matches("could not be removed: no right to remove it")
                    .count(),
                2,
                "{}",
                out.stdout
            );
            assert!(
                out.stdout.contains("remove the folder itself, /trees/x-y"),
                "{}",
                out.stdout
            );
        }
    }
}

#[tokio::test]
async fn a_close_that_is_refused_for_open_children_names_them_and_the_flag() {
    let r = Run::new();
    *r.desk.closed.lock().unwrap() =
        Some(wire::close_worker_answer::Answer::Refused(wire::Refused {
            reason: wire::Reason::HasOpenChildren as i32,
            worker: "x-y".into(),
            children: vec!["brisk-copper-moth".into(), "quiet-silver-fern".into()],
            ..Default::default()
        }));
    let out = worker(
        &r.context(),
        WorkerCommand::Close {
            name: "x-y".into(),
            with_children: false,
        },
    )
    .await;
    assert_eq!(out.code, REFUSED);
    assert_eq!(code_of(&out), "worker-cli-has-open-children");
    assert!(
        out.stderr.contains("brisk-copper-moth, quiet-silver-fern"),
        "{}",
        out.stderr
    );
    assert!(out.stderr.contains("--with-children"), "{}", out.stderr);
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
    let out = worker(
        &r.context(),
        WorkerCommand::Transcript {
            name: Some("x-y".into()),
            how: None,
        },
    )
    .await;
    assert!(out.stdout.contains("turn 1 (answered)"));
    assert!(out.stdout.contains("you -> m1 (wake): check the tests"));
    assert!(out.stdout.contains("answer: all green"));
    assert_eq!(out.stdout.matches("cut in the worker's copy").count(), 1);
}

/// A transcript that the daemon could not make whole says so, in the words and in the JSON; one that is whole says nothing of it in
/// the words, and `false` in the JSON.
#[tokio::test]
async fn a_transcript_that_is_not_whole_says_so_in_the_words_and_in_the_json() {
    let mut r = Run::new();
    *r.desk.turns.lock().unwrap() = vec![turn("all green", false)];
    let command = || WorkerCommand::Transcript {
        name: Some("x-y".into()),
        how: None,
    };
    let whole = worker(&r.context(), command()).await;
    assert!(!whole.stdout.contains("told later"), "{}", whole.stdout);
    *r.desk.behind.lock().unwrap() = true;
    let behind = worker(&r.context(), command()).await;
    assert!(
        behind.stdout.contains(crate::render::BEHIND),
        "{}",
        behind.stdout
    );
    assert!(behind.stdout.contains("answer: all green"));
    r.json = true;
    let told = worker(&r.context(), command()).await;
    let json: serde_json::Value = serde_json::from_str(&told.stdout).expect("JSON");
    assert_eq!(json["behind"], true);
    assert_eq!(json["turns"][0]["text"], "all green");
    *r.desk.behind.lock().unwrap() = false;
    let told = worker(&r.context(), command()).await;
    let json: serde_json::Value = serde_json::from_str(&told.stdout).expect("JSON");
    assert_eq!(json["behind"], false);
}

/// What an agent wrote cannot move the cursor of the terminal, set its title or hide what follows.
#[tokio::test]
async fn control_characters_of_what_an_agent_wrote_never_reach_the_terminal() {
    let evil = "ok\u{1b}]0;owned\u{7}\u{1b}[2J\rgone\u{8}";
    let mut r = Run::new();
    *r.desk.turns.lock().unwrap() = vec![turn(evil, false)];
    let mut titled = row("amber-quiet-heron", "planner", wire::StateKind::StateIdle);
    titled.title = evil.into();
    *r.desk.workers.lock().unwrap() = vec![titled];
    *r.desk.entries.lock().unwrap() = vec![wire::Entry {
        name: "calm-amber-otter".into(),
        kind: wire::EntryKind::EntryPermission as i32,
        from: "amber-quiet-heron".into(),
        until: None,
        what: evil.into(),
        ..wire::Entry::default()
    }];
    for command in [
        WorkerCommand::List,
        WorkerCommand::Transcript {
            name: Some("amber-quiet-heron".into()),
            how: None,
        },
    ] {
        let out = worker(&r.context(), command).await;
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
    let out = worker(&r.context(), WorkerCommand::List).await;
    assert!(!out.stdout.chars().any(|c| c.is_control() && c != '\n'));
}

/// A transcript that sets the clipboard: shown in a terminal (`transcript`, `transcript show`, `transcript watch`) it carries no sign that
/// steers; in JSON it is kept as it is, escaped by JSON, so that a program that reads it gets what the agent wrote.
#[tokio::test]
async fn a_transcript_that_sets_the_clipboard_sets_nothing_in_a_terminal_and_is_whole_in_json() {
    let evil = "done\u{1b}]52;c;c2VjcmV0\u{7}\u{9d}52;c;c2VjcmV0\u{9c}\rover\u{202e}drawn";
    let steering = |c: char| c.is_control() && c != '\n' && c != '\t' || c == '\u{202e}';
    let mut r = Run::new();
    *r.desk.turns.lock().unwrap() = vec![turn(evil, false)];
    let out = worker(
        &r.context(),
        WorkerCommand::Transcript {
            name: Some("amber-quiet-heron".into()),
            how: None,
        },
    )
    .await;
    assert!(!out.stdout.chars().any(steering), "{:?}", out.stdout);
    assert!(out.stdout.contains("]52;c;c2VjcmV0"), "the words stay");
    r.desk
        .watches
        .lock()
        .unwrap()
        .push_back(watched(vec![piece(evil)], 0, 1, 0));
    let watching = watch_x(&r).await;
    assert!(
        !watching.stdout.chars().any(steering),
        "{:?}",
        watching.stdout
    );
    r.json = true;
    let out = worker(
        &r.context(),
        WorkerCommand::Transcript {
            name: Some("amber-quiet-heron".into()),
            how: None,
        },
    )
    .await;
    assert!(
        !out.stdout.chars().any(|c| c.is_control() && c != '\n'),
        "JSON escapes it: {:?}",
        out.stdout
    );
    let json: serde_json::Value = serde_json::from_str(&out.stdout).expect("JSON");
    assert_eq!(json["turns"][0]["text"], evil, "JSON keeps the text");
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
    assert_eq!(value[0]["until"], "1970-01-01T18:47:00Z");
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
    assert_eq!(code_of(&out), "worker-cli-answer-late");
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
    assert_eq!(code_of(&out), "worker-cli-entry-ended");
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
    assert_eq!(code_of(&out), "worker-cli-wrong-kind");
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
    assert_eq!(code_of(&out), "worker-cli-ambiguous-entry");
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
async fn config_show_names_the_model_that_makes_titles_and_says_none_when_it_is_empty() {
    let text = |value: &str| wire::Setting {
        name: "title.model".into(),
        value: Some(wire::setting::Value::Text(value.into())),
        file: String::new(),
    };
    for (given, shown) in [("haiku", "haiku"), ("", "none")] {
        let r = Run::new();
        *r.desk.settings.lock().unwrap() = vec![text(given)];
        let out = config(&r.context(), ConfigCommand::Show).await;
        let words: Vec<&str> = out.stdout.split_whitespace().collect();
        assert_eq!(words, ["title.model", shown, "default"]);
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
    assert_eq!(error.code(), "worker-cli-unknown-refusal");
}

#[tokio::test]
async fn a_fault_in_the_settings_file_is_said_with_the_file_the_key_and_what_it_may_be() {
    // The daemon reads the file; the command shows what the daemon refused with.
    let r = Run::new();
    *r.desk.settings_refused.lock().unwrap() = Some(wire::Refused {
        file: "/d/config.json".into(),
        key: "ask.wait".into(),
        allowed: vec!["a time such as 5m".into()],
        problem: "worker-config-bad-value".into(),
        ..refused(wire::Reason::ConfigInvalid)
    });
    let out = config(&r.context(), ConfigCommand::Show).await;
    assert_eq!(out.code, REFUSED);
    assert_eq!(code_of(&out), "worker-cli-config-invalid");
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
    let out = worker(&ctx, WorkerCommand::List).await;
    assert!(
        out.stdout.contains("starts again at 20:42 (3)"),
        "{}",
        out.stdout
    );
    assert!(out.stdout.contains("usage limit until 20:42"));
    *r.desk.shown.lock().unwrap() = Some(shown());
    let out = worker(&ctx, WorkerCommand::Show { name: "x-y".into() }).await;
    assert!(out.stdout.contains("since 20:20"), "{}", out.stdout);
    let json = Context { json: true, ..ctx };
    let out = worker(&json, WorkerCommand::Show { name: "x-y".into() }).await;
    let value: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(value["runs"][1]["since"], "1970-01-01T17:02:00Z");
    assert_eq!(value["runs"][0]["until"], serde_json::Value::Null);
}

// --- run --one-shot ------------------------------------------------------------------------------------------------------

fn one_shot(text: &str) -> RunArgs {
    RunArgs {
        role: None,
        title: None,
        one_shot: Some(text.into()),
        degraded: false,
    }
}

fn ends(how: OneOffHow, answer: &str) -> OneOffEnd {
    OneOffEnd {
        run: "amber-quiet-heron-1".into(),
        how,
        answer: answer.into(),
    }
}

/// A script whose one-off request ends as `end`.
fn ending(end: OneOffEnd) -> Run {
    let r = Run::new();
    *r.runner.one_off.lock().unwrap() = Some(end);
    r
}

#[tokio::test]
async fn a_one_off_request_needs_no_terminal_opens_no_worker_for_a_person_and_prints_its_answer_alone(
) {
    let mut r = ending(ends(OneOffHow::Answered, "the tests pass"));
    r.terminal = false;
    let out = run(&r.context(), one_shot("check the tests")).await;
    assert_eq!(out.code, 0);
    assert_eq!(out.stdout, "the tests pass\n");
    assert_eq!(out.stderr, "");
    // The role of a request that names none is `default`; the request goes with the call, and the daemon is asked for no list.
    assert_eq!(
        r.desk.logged(),
        vec!["open_session id=id-1 role=default dir=/work/project text=check the tests"]
    );
    // The run is of the session that the daemon opened, and its runner is this process.
    let sessions = r.runner.sessions.lock().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(
        (sessions[0].session.as_str(), sessions[0].run.as_str()),
        ("id-1", "id-1.1")
    );
    assert_eq!(sessions[0].directory, PathBuf::from("/work/project"));
}

#[tokio::test]
async fn a_one_off_request_may_name_its_role() {
    let r = ending(ends(OneOffHow::Answered, "ok"));
    let args = RunArgs {
        role: Some("planner".into()),
        ..one_shot("plan it")
    };
    let _ = run(&r.context(), args).await;
    assert!(r.desk.logged()[0].contains("role=planner"));
}

#[tokio::test]
async fn a_request_of_a_dash_is_read_from_standard_input_without_its_last_line_end() {
    let mut r = ending(ends(OneOffHow::Answered, "ok"));
    r.stdin = Box::new(Terminal(false, Mutex::new("check\nthe tests\n".into())));
    let _ = run(&r.context(), one_shot("-")).await;
    assert!(r.desk.logged()[0].ends_with("text=check\nthe tests"));
}

#[tokio::test]
async fn a_request_with_no_words_is_written_wrongly_and_the_daemon_is_not_asked() {
    for given in ["", "   ", "-"] {
        let mut r = ending(ends(OneOffHow::Answered, "ok"));
        r.stdin = Box::new(Terminal(false, Mutex::new("\n".into())));
        let out = run(&r.context(), one_shot(given)).await;
        assert_eq!(out.code, WRITTEN_WRONGLY, "{given:?}");
        assert_eq!(code_of(&out), "worker-cli-no-request");
        assert_eq!(r.desk.logged(), Vec::<String>::new());
    }
}

#[tokio::test]
async fn a_dash_on_a_terminal_is_no_request() {
    let mut r = ending(ends(OneOffHow::Answered, "ok"));
    r.stdin = Box::new(Terminal(true, Mutex::new("typed".into())));
    let out = run(&r.context(), one_shot("-")).await;
    assert_eq!(code_of(&out), "worker-cli-no-request");
}

#[tokio::test]
async fn a_large_answer_is_printed_whole() {
    let big = "x".repeat(2_000_000);
    let r = ending(ends(OneOffHow::Answered, &big));
    let out = run(&r.context(), one_shot("write much")).await;
    assert_eq!(out.stdout.len(), big.len() + 1);
}

#[tokio::test]
async fn an_answer_written_by_an_agent_cannot_move_the_cursor() {
    let r = ending(ends(OneOffHow::Answered, "fine\u{1b}[2J\nsecond line"));
    let out = run(&r.context(), one_shot("x")).await;
    assert_eq!(out.stdout, "fine [2J\nsecond line\n");
}

#[tokio::test]
async fn at_the_usage_limit_it_ends_with_the_code_of_a_limit_and_says_when_it_lifts() {
    let r = ending(ends(
        OneOffHow::UsageLimit {
            lifts_at: Some(UNIX_EPOCH + Duration::from_secs(18 * 3600 + 42 * 60)),
        },
        "",
    ));
    let out = run(&r.context(), one_shot("check the tests")).await;
    assert_eq!(out.code, USAGE_LIMIT);
    assert_eq!(out.stdout, "");
    assert!(out.stderr.contains("usage limit is reached"));
    assert!(out.stderr.contains("it lifts at 18:42"));
    assert_eq!(code_of(&out), "worker-cli-usage-limit");
}

#[tokio::test]
async fn at_a_limit_with_no_time_it_says_that_this_is_not_known() {
    let r = ending(ends(OneOffHow::UsageLimit { lifts_at: None }, ""));
    let out = run(&r.context(), one_shot("x")).await;
    assert_eq!(out.code, USAGE_LIMIT);
    assert!(out.stderr.contains("it is not known when it lifts"));
}

#[tokio::test]
async fn an_ask_nobody_answered_ends_with_its_own_code_and_names_the_ask_and_what_it_wanted() {
    let r = ending(ends(
        OneOffHow::UnansweredAsk {
            call: "toolu_9".into(),
            tool: "Bash".into(),
            input: "touch hi.txt".into(),
        },
        "",
    ));
    let out = run(&r.context(), one_shot("touch hi.txt")).await;
    assert_eq!(out.code, UNANSWERED_ASK);
    assert!(out.stderr.contains("toolu_9"));
    assert!(out.stderr.contains("Bash"));
    assert!(out.stderr.contains("touch hi.txt"));
    assert_eq!(out.stdout, "");
}

#[tokio::test]
async fn an_ask_nobody_answered_is_named_by_its_inbox_entry_as_the_person_finds_it_there() {
    let r = ending(ends(
        OneOffHow::UnansweredAsk {
            call: "toolu_9".into(),
            tool: "Bash".into(),
            input: "touch hi.txt".into(),
        },
        "",
    ));
    *r.desk.entries.lock().unwrap() = vec![wire::Entry {
        name: "calm-amber-otter".into(),
        kind: wire::EntryKind::EntryPermission as i32,
        // The entry of a one-off request is of its session, which is its run's name without the number of the run.
        from: "amber-quiet-heron-1".into(),
        ..wire::Entry::default()
    }];
    let out = run(&r.context(), one_shot("touch hi.txt")).await;
    assert_eq!(out.code, UNANSWERED_ASK);
    assert!(out.stderr.contains("calm-amber-otter"), "{}", out.stderr);
    assert!(!out.stderr.contains("toolu_9"), "{}", out.stderr);
}

#[tokio::test]
async fn a_signal_ends_it_with_the_shells_code_for_it() {
    for (signal, code) in [(2, 130), (1, 129), (15, 143)] {
        let r = ending(ends(OneOffHow::Signalled { signal }, ""));
        let out = run(&r.context(), one_shot("x")).await;
        assert_eq!(out.code, code);
        assert_eq!(code_of(&out), "worker-cli-interrupted");
    }
}

#[tokio::test]
async fn a_request_whose_agent_failed_is_a_failure() {
    let r = ending(ends(
        OneOffHow::Failed {
            why: "its agent ended with code 1".into(),
        },
        "",
    ));
    let out = run(&r.context(), one_shot("x")).await;
    assert_eq!(out.code, REFUSED);
    assert!(out.stderr.contains("its agent ended with code 1"));
}

#[tokio::test]
async fn with_json_standard_output_holds_one_object_with_the_answer_how_it_ended_and_the_code() {
    let mut r = ending(ends(
        OneOffHow::UsageLimit {
            lifts_at: Some(UNIX_EPOCH + Duration::from_secs(3600)),
        },
        "",
    ));
    r.json = true;
    let out = run(&r.context(), one_shot("x")).await;
    let object: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(object["ended"], "usage-limit");
    assert_eq!(object["code"], 4);
    assert_eq!(object["answer"], "");
    assert_eq!(object["lifts_at"], "1970-01-01T01:00:00Z");
    assert_eq!(object["run"], "amber-quiet-heron-1");
    // The human line goes to standard error all the same.
    assert!(out.stderr.contains("usage limit"));
    let mut answered = ending(ends(OneOffHow::Answered, "yes"));
    answered.json = true;
    let out = run(&answered.context(), one_shot("x")).await;
    let object: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(object["answer"], "yes");
    assert_eq!(object["ended"], "answered");
    assert_eq!(object["code"], 0);
}

#[tokio::test]
async fn a_refusal_of_the_daemon_is_a_refusal() {
    let r = ending(ends(OneOffHow::Answered, "x"));
    *r.desk.opened.lock().unwrap() = Some(sessions::open_session_answer::Answer::Refused(
        sessions::Refused {
            code: "no-such-role".into(),
            role: "default".into(),
            roles: vec!["developer".into(), "reviewer".into()],
            detail: String::new(),
        },
    ));
    let out = run(&r.context(), one_shot("x")).await;
    assert_eq!(out.code, REFUSED);
    assert!(out.stderr.contains("developer") && out.stderr.contains("reviewer"));
    assert!(r.runner.sessions.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_start_that_the_daemon_refuses_after_the_session_is_open_is_a_refusal_with_its_why_and_what_to_do(
) {
    let r = ending(ends(OneOffHow::Answered, "never"));
    *r.desk.refused_row.lock().unwrap() = Some(sessions::SessionRow {
        session: "id-1".into(),
        run: String::new(),
        state: "refused".into(),
        why: "servers-differ".into(),
        detail: "search".into(),
        advice: "ask again: the entry of the server has changed".into(),
    });
    let out = run(&r.context(), one_shot("x")).await;
    assert_eq!(out.code, REFUSED);
    assert_eq!(code_of(&out), "worker-cli-start-refused");
    assert!(out.stderr.contains("servers-differ"), "{}", out.stderr);
    assert!(out.stderr.contains("ask again"), "{}", out.stderr);
    assert_eq!(out.stdout, "");
}

// The exit codes are one table: no number twice, each in the help of `run`.
#[test]
fn the_exit_codes_are_one_table_with_no_number_used_twice_and_the_help_of_run_prints_it() {
    use clap::{CommandFactory, Parser};
    let codes = [
        REFUSED,
        WRITTEN_WRONGLY,
        UNANSWERED_ASK,
        USAGE_LIMIT,
        SIGNALLED + 1,
        SIGNALLED + 2,
        SIGNALLED + 15,
    ];
    let mut sorted = codes.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), codes.len());
    assert!(!codes.contains(&0));
    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        run: RunArgs,
    }
    let help = Cli::command().render_long_help().to_string();
    assert!(help.contains("Exit codes:"));
    for line in ["3    --one-shot", "4    --one-shot", "128+N"] {
        assert!(help.contains(line), "{line}");
    }
    // A text that begins with a dash is the request, not an option.
    let parsed = Cli::try_parse_from(["run", "--one-shot", "-fix this"]).unwrap();
    assert_eq!(parsed.run.one_shot.as_deref(), Some("-fix this"));
    assert!(parsed.run.role.is_none());
    // A worker needs its role, and a title is not for a request.
    assert!(Cli::try_parse_from(["run"]).is_err());
    assert!(Cli::try_parse_from(["run", "--one-shot", "x", "--title", "t"]).is_err());
}

#[tokio::test]
async fn a_closed_standard_input_is_a_request_written_wrongly_with_a_sentence_and_nothing_is_started(
) {
    let mut r = ending(ends(OneOffHow::Answered, "x"));
    r.stdin = Box::new(Closed);
    let out = run(&r.context(), one_shot("-")).await;
    assert_eq!(out.code, WRITTEN_WRONGLY);
    assert_eq!(code_of(&out), "worker-cli-stdin-unreadable");
    assert!(out.stderr.contains("could not be read"));
    assert_eq!(r.desk.logged(), Vec::<String>::new());
    assert!(r.runner.sessions.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_request_over_the_limit_is_refused_by_the_daemon_with_code_2_and_no_agent_is_run() {
    let r = ending(ends(OneOffHow::Answered, "x"));
    *r.desk.opened.lock().unwrap() = Some(sessions::open_session_answer::Answer::Refused(
        sessions::Refused {
            code: "too-large".into(),
            role: String::new(),
            roles: vec![],
            detail: "600000 524288".into(),
        },
    ));
    let out = run(&r.context(), one_shot("x")).await;
    assert_eq!(out.code, WRITTEN_WRONGLY);
    assert_eq!(code_of(&out), "worker-cli-too-large");
    assert!(out.stderr.contains("524288"));
    assert!(r.runner.sessions.lock().unwrap().is_empty());
}

// --- following a worker: `worker transcript watch` ---------------------------------------------------------------------------------------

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
    worker(
        &r.context(),
        WorkerCommand::Transcript {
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
