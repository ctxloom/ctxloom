//! What the pin carries, proved on the real thing: two or three processes of one program on angzarr, their
//! stores on SQLite files of a temporary directory, the real nats-server that `worker-bus` prepares with its one
//! shared key. A process is killed (SIGKILL) where a test says it is.
//!
//! Waiting in these tests is for a thing that happens in another process on its own (a clock task, a timer, a
//! server that starts); each wait is bounded by a safety net that never decides a result.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::too_many_lines,
    reason = "a spike's tests start processes and read their output; they are removed again when `run` exists"
)]

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use bearer_token::Token;
use file_system::{Fs, Os};
use futures::StreamExt as _;
use test_dir::TestDir;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use worker_bus::{answers, client_options, Bus, Expected, KeyFile, Keys as _, Pings};
use worker_ports::Clock as _;
use worker_test_support::SharedClock;

const SAFETY_NET: Duration = Duration::from_secs(30);
const DAY: Duration = Duration::from_secs(86_400);

fn fs() -> Arc<dyn Fs> {
    Arc::new(Os::new(os::host(), Path::new("/")).expect("the real file system"))
}

/// The nats-server that `just nats-server` fetched, or the one that `CTXLOOM_NATS_SERVER` names.
fn nats_server() -> PathBuf {
    if let Some(path) = std::env::var_os("CTXLOOM_NATS_SERVER") {
        return path.into();
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../..");
    root.join("target/nats-server")
        .join(Expected::pinned().version)
        .join("nats-server")
}

/// A nats-server that answers, and its address. The bus looks for a free port and lets it go, so another program can take it before the
/// server has it: a server that ended is started again on a port looked for anew, as the supervisor does.
async fn started_bus(bus: &Bus, key: &Token) -> (std::process::Child, String) {
    let start = || {
        let launch = bus.prepare().expect("the bus is prepared");
        let server = std::process::Command::new(&launch.program)
            .args(&launch.args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("nats-server starts");
        (server, launch.url)
    };
    let (mut server, mut url) = start();
    tokio::time::timeout(SAFETY_NET, async {
        loop {
            if server.try_wait().expect("it can be asked for").is_some() {
                (server, url) = start();
            }
            if answers(&url, key).await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the bus answers");
    (server, url)
}

/// The real nats-server of a test, with the one shared key, ended with the test.
struct Nats {
    child: std::process::Child,
    url: String,
    key_file: PathBuf,
    key: Token,
}

impl Nats {
    async fn start(dir: &Path) -> Nats {
        let key_file = dir.join("bus").join("key");
        let keys = Arc::new(KeyFile::new(fs(), &key_file));
        let program = nats_server();
        assert!(
            program.exists(),
            "no nats-server at {}: run `just nats-server`",
            program.display()
        );
        let bus = Bus::new(
            fs(),
            &program,
            &dir.join("bus"),
            keys.clone(),
            Pings::default(),
            Expected::pinned(),
        );
        let key = keys.shared().expect("the key");
        let (child, url) = started_bus(&bus, &key).await;
        Nats {
            child,
            url,
            key_file,
            key,
        }
    }

    async fn client(&self) -> async_nats::Client {
        client_options(&self.key)
            .connect(&self.url)
            .await
            .expect("a client of the bus")
    }
}

impl Drop for Nats {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// One process of the program, its input and its lines of output.
struct Node {
    child: Child,
    input: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    /// What it said before `ready`, with the time it took.
    startup: Vec<String>,
    /// The last command it was given, for the message of a wait that ran out.
    last: String,
}

struct Start<'a> {
    role: &'a str,
    dir: &'a Path,
    extra: Vec<String>,
}

impl Node {
    async fn start(nats: &Nats, s: Start<'_>) -> Node {
        let mut args = vec![
            s.role.to_string(),
            "--dir".into(),
            s.dir.display().to_string(),
            "--nats".into(),
            nats.url.clone(),
            "--key-file".into(),
            nats.key_file.display().to_string(),
        ];
        args.extend(s.extra);
        let mut child = Command::new(env!("CARGO_BIN_EXE_pin-node"))
            .args(args)
            .env_clear()
            .env("HOME", s.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .expect("the node starts");
        let input = child.stdin.take().expect("its input");
        let lines = BufReader::new(child.stdout.take().expect("its output")).lines();
        let mut node = Node {
            child,
            input,
            lines,
            startup: Vec::new(),
            last: "its start".into(),
        };
        loop {
            let line = node.line().await;
            if line == "ready" {
                break;
            }
            node.startup.push(line);
        }
        node
    }

    async fn line(&mut self) -> String {
        let next = tokio::time::timeout(SAFETY_NET, self.lines.next_line()).await;
        next.unwrap_or_else(|_| panic!("a line in time, after {:?}", self.last))
            .expect("readable")
            .expect("the node is still there")
    }

    /// One command, its one line of answer.
    async fn ask(&mut self, command: &str) -> String {
        self.last = command.to_owned();
        self.input
            .write_all(format!("{command}\n").as_bytes())
            .await
            .expect("written");
        self.line().await
    }

    /// SIGKILL: no stop, no flush.
    async fn kill(mut self) {
        self.child.kill().await.expect("killed");
    }

    /// The end that the node itself takes: the receiver and the clock first, then the application.
    async fn quit(mut self) {
        self.input.write_all(b"quit\n").await.expect("written");
        let ended = tokio::time::timeout(SAFETY_NET, self.child.wait()).await;
        assert!(ended.expect("ends in time").expect("waited").success());
    }

    /// `alarms` until it says `want`.
    async fn until_alarms(&mut self, want: &str) {
        let wanted = format!("alarms: {want}");
        let got = tokio::time::timeout(SAFETY_NET, async {
            loop {
                let now = self.ask("alarms").await;
                if now == wanted {
                    return now;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await;
        got.unwrap_or_else(|_| panic!("never: {wanted}"));
    }

    /// `events AGGREGATE NAME` until it says `want`.
    async fn until_events(&mut self, aggregate: &str, name: &str, want: &str) {
        let wanted = format!("events {aggregate} {name}: {want}");
        let got = tokio::time::timeout(SAFETY_NET, async {
            loop {
                let now = self.ask(&format!("events {aggregate} {name}")).await;
                if now == wanted {
                    return now;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await;
        got.unwrap_or_else(|_| panic!("never: {wanted}"));
    }
}

/// What a process costs to bring up: the time from its spawn to `ready`, and what it reports of its store. Said,
/// not judged beyond a bound that only a hang would pass.
#[tokio::test(flavor = "multi_thread")]
async fn test_a_runner_and_a_daemon_report_what_their_start_costs() {
    let dir = TestDir::new("pin-proof-start");
    let nats = Nats::start(dir.path()).await;
    for role in ["runner", "daemon"] {
        let begun = std::time::Instant::now();
        let node = Node::start(
            &nats,
            Start {
                role,
                dir: dir.path(),
                extra: vec![],
            },
        )
        .await;
        let ready = begun.elapsed();
        eprintln!(
            "START {role}: spawn to ready {} ms, {:?}",
            ready.as_millis(),
            node.startup
        );
        assert!(ready < Duration::from_secs(10));
        node.quit().await;
    }
    // A store that exists already, as a restarted process opens it.
    let begun = std::time::Instant::now();
    let node = Node::start(
        &nats,
        Start {
            role: "runner",
            dir: dir.path(),
            extra: vec![],
        },
    )
    .await;
    eprintln!(
        "START runner again: spawn to ready {} ms, {:?}",
        begun.elapsed().as_millis(),
        node.startup
    );
    node.quit().await;
}

/// A runner and a daemon, in the order that makes the receiver listen first.
async fn pair(nats: &Nats, dir: &Path, daemon: Vec<String>) -> (Node, Node) {
    let runner = Node::start(
        nats,
        Start {
            role: "runner",
            dir,
            extra: vec![],
        },
    )
    .await;
    let daemon = Node::start(
        nats,
        Start {
            role: "daemon",
            dir,
            extra: daemon,
        },
    )
    .await;
    (runner, daemon)
}

fn far(clock: &SharedClock, by: Duration) -> u64 {
    clock.now().since_epoch().as_secs() + by.as_secs()
}

// (a) --------------------------------------------------------------------------------------------------

/// A command that is sent twice under one id crosses to the process that has the stream, and is recorded once:
/// one event, one hand-over by the reactor, one row for each in the projector's table.
#[tokio::test(flavor = "multi_thread")]
async fn test_send_twice_under_one_id_crosses_and_is_recorded_once() {
    let dir = TestDir::new("pin-proof-once");
    let nats = Nats::start(dir.path()).await;
    let (mut runner, mut daemon) = pair(&nats, dir.path(), vec![]).await;

    assert_eq!(daemon.ask("post run1 c1 hello").await, "answer post c1: ok");
    assert_eq!(daemon.ask("post run1 c1 hello").await, "answer post c1: ok");
    runner.ask("quiet").await;
    assert_eq!(
        runner.ask("events run run1").await,
        "events run run1: Posted,HandedOver"
    );
    assert_eq!(runner.ask("agent").await, "agent: hello");
    assert_eq!(
        runner.ask("list").await,
        "list: 0:posted:hello,1:handed_over:hello"
    );
    daemon.quit().await;
    runner.quit().await;
}

/// A policy of the runner tells the worker in the daemon what its run posted, as a FACT, over the same bus: the
/// fact is recorded once on the worker's stream, with the id of the event it came of.
#[tokio::test(flavor = "multi_thread")]
async fn test_a_policy_sends_a_fact_across_to_an_aggregate_in_the_other_process() {
    let dir = TestDir::new("pin-proof-fact");
    let nats = Nats::start(dir.path()).await;
    let (mut runner, mut daemon) = pair(&nats, dir.path(), vec![]).await;

    assert_eq!(daemon.ask("post run1 c1 hello").await, "answer post c1: ok");
    runner.ask("quiet").await;
    daemon.until_events("worker", "run1", "Heard").await;
    daemon.ask("quiet").await;
    assert_eq!(
        daemon.ask("events worker run1").await,
        "events worker run1: Heard"
    );
    daemon.quit().await;
    runner.quit().await;
}

/// A policy of the daemon sends its command to the run in the other process: the worker's event, the run's, the
/// reactor's fact and the projector's rows follow, once each.
#[tokio::test(flavor = "multi_thread")]
async fn test_a_policy_sends_across_and_the_reactor_and_projector_follow() {
    let dir = TestDir::new("pin-proof-policy");
    let nats = Nats::start(dir.path()).await;
    let (mut runner, mut daemon) = pair(&nats, dir.path(), vec![]).await;

    assert_eq!(daemon.ask("open s1 4102444800").await, "answer open s1: ok");
    daemon.ask("quiet").await;
    runner.until_events("run", "s1", "Posted,HandedOver").await;
    runner.ask("quiet").await;
    assert_eq!(runner.ask("agent").await, "agent: welcome s1");
    assert_eq!(
        runner.ask("list").await,
        "list: 0:posted:welcome s1,1:handed_over:welcome s1"
    );
    daemon.quit().await;
    runner.quit().await;
}

// (b) --------------------------------------------------------------------------------------------------

/// A command that a caller sends while the receiver is dead fails to the caller (nobody listens), and sent
/// again under the same id after the receiver is back it is recorded once. Nothing is held for the caller.
#[tokio::test(flavor = "multi_thread")]
async fn test_a_command_sent_while_the_receiver_is_dead_fails_to_its_caller_who_sends_it_again() {
    let dir = TestDir::new("pin-proof-dead-direct");
    let nats = Nats::start(dir.path()).await;
    let (runner, mut daemon) = pair(&nats, dir.path(), vec![]).await;
    runner.kill().await;

    let failed = daemon.ask("post run1 c9 hello").await;
    eprintln!("SEEN a call to a dead receiver: {failed}");
    assert!(failed.starts_with("answer post c9: ERR"), "{failed}");

    let mut runner = Node::start(
        &nats,
        Start {
            role: "runner",
            dir: dir.path(),
            extra: vec![],
        },
    )
    .await;
    assert_eq!(daemon.ask("post run1 c9 hello").await, "answer post c9: ok");
    runner.ask("quiet").await;
    assert_eq!(
        runner.ask("events run run1").await,
        "events run run1: Posted,HandedOver"
    );
    daemon.quit().await;
    runner.quit().await;
}

/// A command that a POLICY sends while the receiver is dead is no failure of its event (angzarr d6363c09): the event WAITS,
/// is sent again with growing pauses, raises its alert once the few quick tries are spent, and leaves no dead letter, in a
/// stream that is quiet too. When the receiver returns it is handled by itself: nothing is put back.
#[tokio::test(flavor = "multi_thread")]
async fn test_a_policy_command_sent_while_the_receiver_is_dead_waits_with_an_alert_and_leaves_no_dead_letter(
) {
    let dir = TestDir::new("pin-proof-dead-policy");
    let nats = Nats::start(dir.path()).await;
    let (runner, mut daemon) = pair(&nats, dir.path(), vec![]).await;
    runner.kill().await;

    assert_eq!(daemon.ask("open s2 4102444800").await, "answer open s2: ok");
    let alert = daemon.ask("alert").await;
    assert!(
        alert.starts_with("alert: ")
            && alert.contains("policy-to-run")
            && alert.contains("holds an event"),
        "{alert}"
    );
    assert_eq!(
        daemon.ask("dead-letters").await,
        "dead-letters: 0",
        "the event waits; it is no dead letter"
    );

    let mut runner = Node::start(
        &nats,
        Start {
            role: "runner",
            dir: dir.path(),
            extra: vec![],
        },
    )
    .await;
    runner.until_events("run", "s2", "Posted,HandedOver").await;
    daemon.ask("quiet").await;
    assert_eq!(daemon.ask("dead-letters").await, "dead-letters: 0");
    daemon.quit().await;
    runner.quit().await;
}

/// `put_back_after` on the sender changes nothing for a receiver that is away: there is no dead letter to put back, and the
/// event is sent again by the bus's own waiting.
#[tokio::test(flavor = "multi_thread")]
async fn test_a_sender_with_put_back_after_has_nothing_to_put_back_for_a_receiver_that_was_away() {
    let dir = TestDir::new("pin-proof-put-back-after");
    let nats = Nats::start(dir.path()).await;
    let (runner, mut daemon) = pair(
        &nats,
        dir.path(),
        vec!["--put-back-after-ms".into(), "300".into()],
    )
    .await;
    runner.kill().await;

    assert_eq!(daemon.ask("open s3 4102444800").await, "answer open s3: ok");
    daemon.ask("alert").await;
    assert_eq!(daemon.ask("dead-letters").await, "dead-letters: 0");
    let mut runner = Node::start(
        &nats,
        Start {
            role: "runner",
            dir: dir.path(),
            extra: vec![],
        },
    )
    .await;
    runner.until_events("run", "s3", "Posted,HandedOver").await;
    assert_eq!(daemon.ask("dead-letters").await, "dead-letters: 0");
    daemon.quit().await;
    runner.quit().await;
}

/// What was recorded with NO entry in the outbox for a handler (here by a process that had not the handler registered; a store from
/// before angzarr `2649d59c`, an import and a write beside the kernel are the same) is NOT given at the next start: the runner asks
/// for `catch_up` of each of its own handlers, once, with its own store.
#[tokio::test(flavor = "multi_thread")]
async fn test_what_a_killed_receiver_left_unhandled_needs_its_own_catch_up_at_its_start() {
    let dir = TestDir::new("pin-proof-catch-up");
    let nats = Nats::start(dir.path()).await;
    // A runner of the aggregates only: the event is recorded, no reactor and no projector ran.
    let mut first = Node::start(
        &nats,
        Start {
            role: "runner",
            dir: dir.path(),
            extra: vec!["--aggregates-only".into()],
        },
    )
    .await;
    let mut daemon = Node::start(
        &nats,
        Start {
            role: "daemon",
            dir: dir.path(),
            extra: vec![],
        },
    )
    .await;
    assert_eq!(daemon.ask("post run1 c1 hello").await, "answer post c1: ok");
    assert_eq!(
        first.ask("events run run1").await,
        "events run run1: Posted"
    );
    first.kill().await;

    let mut runner = Node::start(
        &nats,
        Start {
            role: "runner",
            dir: dir.path(),
            extra: vec![],
        },
    )
    .await;
    runner.ask("quiet").await;
    assert_eq!(
        runner.ask("events run run1").await,
        "events run run1: Posted",
        "an event with no entry is not given at a start"
    );
    assert_eq!(runner.ask("list").await, "list: ");

    // The projector first: what the feeder does on its catch-up is a new event of the stream, which brings the projector up
    // to date by itself, before or after it is asked.
    assert_eq!(
        runner.ask("catch-up projector-run-list").await,
        "catch-up projector-run-list: CaughtUp"
    );
    assert_eq!(
        runner.ask("catch-up feeder").await,
        "catch-up feeder: CaughtUp"
    );
    runner.ask("quiet").await;
    assert_eq!(
        runner.ask("events run run1").await,
        "events run run1: Posted,HandedOver"
    );
    assert_eq!(
        runner.ask("list").await,
        "list: 0:posted:hello,1:handed_over:hello"
    );
    assert_eq!(runner.ask("agent").await, "agent: hello");
    daemon.quit().await;
    runner.quit().await;
}

/// What a process has written so far, from the system's own count: write calls and bytes.
fn written(pid: u32) -> (u64, u64) {
    let io = std::fs::read_to_string(format!("/proc/{pid}/io")).expect("its io");
    let field = |name: &str| -> u64 {
        io.lines()
            .find_map(|l| l.strip_prefix(name))
            .and_then(|v| v.trim().parse().ok())
            .expect("a count")
    };
    (field("syscw:"), field("wchar:"))
}

/// What a message costs: 200 posts to one run, each answered when recorded, and the runner and the daemon at rest. Said, not judged:
/// write calls and bytes written by each process for each message, and the time for each message to be answered and to be handled.
#[tokio::test(flavor = "multi_thread")]
async fn test_what_a_message_costs() {
    const MESSAGES: u32 = 200;
    let dir = TestDir::new("pin-proof-cost");
    let nats = Nats::start(dir.path()).await;
    let (mut runner, mut daemon) = pair(&nats, dir.path(), vec![]).await;
    // One message first, so that what a start does is not counted.
    assert_eq!(daemon.ask("post run1 c0 hello").await, "answer post c0: ok");
    runner.ask("quiet").await;
    let (r0, d0) = (
        written(runner.child.id().expect("a pid")),
        written(daemon.child.id().expect("a pid")),
    );
    let begun = std::time::Instant::now();
    for n in 1..=MESSAGES {
        assert_eq!(
            daemon.ask(&format!("post run1 c{n} hello")).await,
            format!("answer post c{n}: ok")
        );
    }
    let answered = begun.elapsed();
    runner.ask("quiet").await;
    let handled = begun.elapsed();
    let (r1, d1) = (
        written(runner.child.id().expect("a pid")),
        written(daemon.child.id().expect("a pid")),
    );
    let per = |a: u64, b: u64| (b - a) as f64 / f64::from(MESSAGES);
    eprintln!(
        "COST per message: answered {:.2} ms, handled {:.2} ms; runner writes {:.1} calls {:.0} bytes; daemon writes {:.1} calls {:.0} bytes",
        answered.as_secs_f64() * 1000.0 / f64::from(MESSAGES),
        handled.as_secs_f64() * 1000.0 / f64::from(MESSAGES),
        per(r0.0, r1.0),
        per(r0.1, r1.1),
        per(d0.0, d1.0),
        per(d0.1, d1.1),
    );
    daemon.quit().await;
    runner.quit().await;
}

// (b2) the outbox: what a crash cut off is given at the next start, with no call --------------------------

/// A runner that is started on the directory, with these arguments, and the daemon.
async fn node(nats: &Nats, dir: &Path, role: &'static str, extra: &[&str]) -> Node {
    Node::start(
        nats,
        Start {
            role,
            dir,
            extra: extra.iter().map(|a| (*a).to_string()).collect(),
        },
    )
    .await
}

/// `list` until it says `want`.
async fn until_list(node: &mut Node, want: &str) {
    let wanted = format!("list: {want}");
    let got = tokio::time::timeout(SAFETY_NET, async {
        loop {
            let now = node.ask("list").await;
            if now == wanted {
                return now;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await;
    got.unwrap_or_else(|_| panic!("never: {wanted}"));
}

/// The runner is killed while its reactor is in the middle of its act: the event is recorded, and its entry in the outbox with it. The
/// next runner on the file is given the event at its start: no `catch_up`, no put-back, no other event. The act is done once (the
/// agent is given the text once) and what it sends is sent.
#[tokio::test(flavor = "multi_thread")]
async fn test_a_runner_killed_in_its_reactor_has_the_event_given_at_its_next_start() {
    let dir = TestDir::new("pin-proof-outbox-reactor");
    let nats = Nats::start(dir.path()).await;
    let mut first = node(&nats, dir.path(), "runner", &["--stall", "feeder"]).await;
    let mut daemon = node(&nats, dir.path(), "daemon", &[]).await;
    assert_eq!(daemon.ask("post run1 c1 hello").await, "answer post c1: ok");
    assert_eq!(
        first.ask("events run run1").await,
        "events run run1: Posted"
    );
    assert_eq!(first.ask("agent").await, "agent: ", "nothing was handled");
    first.kill().await;

    let mut runner = node(&nats, dir.path(), "runner", &[]).await;
    runner
        .until_events("run", "run1", "Posted,HandedOver")
        .await;
    assert_eq!(runner.ask("agent").await, "agent: hello");
    until_list(&mut runner, "0:posted:hello,1:handed_over:hello").await;
    daemon.quit().await;
    runner.quit().await;
}

/// The same for the projector: its rows are written at the next start, with no call.
#[tokio::test(flavor = "multi_thread")]
async fn test_a_runner_killed_in_its_projector_has_the_rows_written_at_its_next_start() {
    let dir = TestDir::new("pin-proof-outbox-projector");
    let nats = Nats::start(dir.path()).await;
    let mut first = node(&nats, dir.path(), "runner", &["--stall", "list"]).await;
    let mut daemon = node(&nats, dir.path(), "daemon", &[]).await;
    assert_eq!(daemon.ask("post run1 c1 hello").await, "answer post c1: ok");
    first.until_events("run", "run1", "Posted,HandedOver").await;
    assert_eq!(first.ask("list").await, "list: ", "the rows wait");
    first.kill().await;

    let mut runner = node(&nats, dir.path(), "runner", &[]).await;
    until_list(&mut runner, "0:posted:hello,1:handed_over:hello").await;
    daemon.quit().await;
    runner.quit().await;
}

/// The daemon is killed while its policy is at work on an event: the next daemon on the file hands the event to the policy, and the
/// command goes to the run in the other process, which is there all the while.
#[tokio::test(flavor = "multi_thread")]
async fn test_a_daemon_killed_in_its_policy_has_the_event_given_at_its_next_start() {
    let dir = TestDir::new("pin-proof-outbox-policy");
    let nats = Nats::start(dir.path()).await;
    let mut runner = node(&nats, dir.path(), "runner", &[]).await;
    let mut first = node(&nats, dir.path(), "daemon", &["--stall", "policy"]).await;
    assert_eq!(first.ask("open s6 4102444800").await, "answer open s6: ok");
    assert_eq!(
        first.ask("events worker s6").await,
        "events worker s6: Opened"
    );
    assert_eq!(runner.ask("events run s6").await, "events run s6: ");
    first.kill().await;

    let daemon = node(&nats, dir.path(), "daemon", &[]).await;
    runner.until_events("run", "s6", "Posted,HandedOver").await;
    daemon.quit().await;
    runner.quit().await;
}

/// A reactor that fails for good on an event: the event is its dead letter, and the event recorded after it waits behind. The next
/// runner on the file (the fault mended) is given the failed event first and then the one behind it, at its start, with no call: the
/// dead letter is gone, and the agent is given the texts in order.
#[tokio::test(flavor = "multi_thread")]
async fn test_a_dead_letter_is_given_first_and_then_what_waits_behind_it_at_the_next_start() {
    let dir = TestDir::new("pin-proof-outbox-dead");
    let nats = Nats::start(dir.path()).await;
    let mut first = node(&nats, dir.path(), "runner", &["--stall", "feeder-fails"]).await;
    let mut daemon = node(&nats, dir.path(), "daemon", &[]).await;
    assert_eq!(daemon.ask("post run1 c1 one").await, "answer post c1: ok");
    assert_eq!(daemon.ask("post run1 c2 two").await, "answer post c2: ok");
    first.until_events("run", "run1", "Posted,Posted").await;
    first.ask("quiet").await;
    assert_eq!(first.ask("dead-letters").await, "dead-letters: 1");
    assert_eq!(first.ask("agent").await, "agent: ");
    first.kill().await;

    let mut runner = node(&nats, dir.path(), "runner", &[]).await;
    runner
        .until_events("run", "run1", "Posted,Posted,HandedOver,HandedOver")
        .await;
    runner.ask("quiet").await;
    assert_eq!(runner.ask("agent").await, "agent: one,two");
    assert_eq!(runner.ask("dead-letters").await, "dead-letters: 0");
    daemon.quit().await;
    runner.quit().await;
}

// (c) --------------------------------------------------------------------------------------------------

/// An alarm fires on the clock that the host gives, by that clock's days and not the computer's, also when the
/// process was dead at the moment: the list is on the disk, the new process's clock looks at once.
#[tokio::test(flavor = "multi_thread")]
async fn test_an_alarm_fires_on_the_given_clock_also_when_the_process_was_dead() {
    let dir = TestDir::new("pin-proof-alarm");
    let nats = Nats::start(dir.path()).await;
    let home = dir.path().join("clock");
    let clock = SharedClock::open(&home).expect("the test clock");
    let with_clock = vec!["--clock-home".to_string(), home.display().to_string()];

    let mut first = Node::start(
        &nats,
        Start {
            role: "daemon",
            dir: dir.path(),
            extra: with_clock.clone(),
        },
    )
    .await;
    let at = far(&clock, DAY);
    assert_eq!(
        first.ask(&format!("open s4 {at}")).await,
        "answer open s4: ok"
    );
    // No runner is there: the event that goes to it waits (and is no `quiet`), the alarm's policy is a handler of its own.
    first.until_alarms("stop").await;
    assert_eq!(
        first.ask("events worker s4").await,
        "events worker s4: Opened"
    );
    first.kill().await;

    // Two days pass while nothing runs.
    clock.advance(DAY * 2).expect("moved");
    let mut again = Node::start(
        &nats,
        Start {
            role: "daemon",
            dir: dir.path(),
            extra: with_clock,
        },
    )
    .await;
    again.until_events("worker", "s4", "Opened,StopDue").await;
    again.quit().await;
}

/// A crash between an event and the policy that sets its alarm leaves no alarm, and nothing at a start looks for
/// it: the daemon asks `catch_up` of the policy, and then the alarm is set and fires.
#[tokio::test(flavor = "multi_thread")]
async fn test_an_alarm_that_no_policy_set_before_a_crash_needs_a_catch_up_of_that_policy() {
    let dir = TestDir::new("pin-proof-alarm-catch-up");
    let nats = Nats::start(dir.path()).await;
    let home = dir.path().join("clock");
    let clock = SharedClock::open(&home).expect("the test clock");
    let with_clock = vec!["--clock-home".to_string(), home.display().to_string()];
    let mut crashing = with_clock.clone();
    crashing.push("--aggregates-only".into());

    let mut first = Node::start(
        &nats,
        Start {
            role: "daemon",
            dir: dir.path(),
            extra: crashing,
        },
    )
    .await;
    let at = far(&clock, DAY);
    assert_eq!(
        first.ask(&format!("open s5 {at}")).await,
        "answer open s5: ok"
    );
    first.kill().await;

    clock.advance(DAY * 2).expect("moved");
    let mut daemon = Node::start(
        &nats,
        Start {
            role: "daemon",
            dir: dir.path(),
            extra: with_clock,
        },
    )
    .await;
    // No `quiet` here: the daemon's policy that sends to the run may be handed the event at a start, and with no runner its event
    // WAITS (angzarr d6363c09), so that nothing is ever quiet. What this test is about is the alarm's policy.
    assert_eq!(
        daemon.ask("alarms").await,
        "alarms: ",
        "no alarm was set, and a start sets none"
    );
    assert_eq!(
        daemon.ask("catch-up policy-worker-alarm").await,
        "catch-up policy-worker-alarm: CaughtUp"
    );
    daemon.until_events("worker", "s5", "Opened,StopDue").await;
    daemon.quit().await;
}

// (d) --------------------------------------------------------------------------------------------------

/// A call that waits for a receiver which never answers, a day of the test clock passing meanwhile. The App's own
/// time decides whether its limit (30 seconds) ends: on the real time it does not, on the test clock it ends at once.
async fn call_that_waits(app_on_test_clock: bool) -> Option<String> {
    let dir = TestDir::new("pin-proof-limits");
    let nats = Nats::start(dir.path()).await;
    let home = dir.path().join("clock");
    let clock = SharedClock::open(&home).expect("the test clock");
    // A receiver that listens and never answers.
    let held = nats.client().await;
    let mut listening = held
        .subscribe("angzarr-commands.>")
        .await
        .expect("subscribed");
    held.flush().await.expect("flushed");

    let mut extra = vec!["--clock-home".to_string(), home.display().to_string()];
    if app_on_test_clock {
        extra.extend([
            "--app-on-test-clock".to_string(),
            "--limit-ms".to_string(),
            "30000".to_string(),
        ]);
    }
    let mut daemon = Node::start(
        &nats,
        Start {
            role: "daemon",
            dir: dir.path(),
            extra,
        },
    )
    .await;
    daemon
        .input
        .write_all(b"post run1 c1 hello\n")
        .await
        .expect("written");
    // The call is on its way: the receiver has it.
    tokio::time::timeout(SAFETY_NET, listening.next())
        .await
        .expect("in time")
        .expect("a message");

    clock.advance(DAY * 10).expect("moved");
    let answered = tokio::time::timeout(Duration::from_secs(3), daemon.lines.next_line()).await;
    let line = answered.ok().map(|l| l.expect("readable").expect("a line"));
    daemon.kill().await;
    line
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_call_limit_does_not_end_under_a_moved_test_clock_when_the_app_has_the_real_time() {
    assert_eq!(
        call_that_waits(false).await,
        None,
        "the 30 seconds are real seconds"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_call_limit_ends_at_once_under_a_moved_test_clock_when_the_app_is_on_it() {
    let line = call_that_waits(true)
        .await
        .expect("the limit ended the call");
    eprintln!("SEEN a call past its limit on the test clock: {line}");
    assert!(line.starts_with("answer post c1: ERR"), "{line}");
}
