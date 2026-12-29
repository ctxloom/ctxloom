use std::sync::Arc;
use std::time::Duration;

use coded_diagnostic::catalog::check;
use coded_diagnostic::Diagnostic;
use door_proto::agent::v1 as wire;
use file_system::{Fs, Rooted};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use super::*;
use crate::fake::{Fake, Seen};
use crate::mcp::{options, rule_update};

/// No waiting between tries, so that a test never sleeps; the bound on tries stays.
fn quick(attempts: u32) -> Patience {
    Patience {
        attempts,
        pause: Duration::ZERO,
        connect: Duration::from_secs(2),
        call: Duration::from_secs(5),
    }
}

fn said() -> Arc<Say> {
    Arc::new(|d: &dyn Diagnostic| d.to_string())
}

/// Every error has a message that uses exactly its args, and every message has an error.
#[test]
fn the_catalog_has_a_message_for_every_error_and_no_other() {
    assert_eq!(check(EN_US.0, EN_US.1, &diagnostic_samples()), vec![]);
}

// ---- the client ----

#[tokio::test(flavor = "multi_thread")]
async fn a_report_passes_the_programs_words_and_the_answer_as_they_are() {
    let fake = Fake::start(1).await;
    // Not tidy JSON, and not all text: nothing here reads it.
    let words = b"{ \"hook_event_name\" :  \"Stop\" ,\n \"x\": \xff\xfe }".to_vec();
    *fake.state.report_output.lock().unwrap() = b"  {\"decision\": \"block\"}\n\x00".to_vec();
    let client = DoorClient::new(fake.link(), quick(1));
    let printed = client.report("Stop", words.clone()).await.unwrap();
    assert_eq!(printed, b"  {\"decision\": \"block\"}\n\x00");
    let seen = fake.state.seen();
    assert!(
        matches!(&seen[..], [Seen::Report { event, input, .. }] if event == "Stop" && *input == words)
    );
}

/// RUN-LIFE-001: the answer was lost; the hook repeats its call, and the runner sees one id.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_whose_answer_is_lost_is_repeated_under_the_same_call_id() {
    let fake = Fake::start(1).await;
    fake.state
        .lose
        .store(2, std::sync::atomic::Ordering::SeqCst);
    *fake.state.report_output.lock().unwrap() = b"ok".to_vec();
    let client = DoorClient::new(fake.link(), quick(3));
    assert_eq!(client.report("Stop", b"{}".to_vec()).await.unwrap(), b"ok");
    let calls: Vec<String> = fake
        .state
        .seen()
        .into_iter()
        .map(|s| match s {
            Seen::Report { call, .. } => call,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(calls.len(), 3);
    assert!(
        calls.iter().all(|c| c == &calls[0] && !c.is_empty()),
        "{calls:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn each_new_call_has_a_call_id_of_its_own() {
    let fake = Fake::start(1).await;
    let client = DoorClient::new(fake.link(), quick(1));
    client.report("Stop", vec![]).await.unwrap();
    client.report("Stop", vec![]).await.unwrap();
    let calls: Vec<String> = fake
        .state
        .seen()
        .into_iter()
        .filter_map(|s| match s {
            Seen::Report { call, .. } => Some(call),
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 2);
    assert_ne!(calls[0], calls[1]);
}

#[tokio::test(flavor = "multi_thread")]
async fn when_the_runner_is_gone_the_error_says_so_after_the_tries_given() {
    let mut fake = Fake::start(1).await;
    let client = DoorClient::new(fake.link(), quick(3));
    fake.stop().await;
    let error = client.report("Stop", vec![]).await.unwrap_err();
    assert!(
        matches!(&error, ToolsError::RunnerGone { attempts: 3, .. }),
        "{error:?}"
    );
    assert!(!error.to_string().contains(&fake.key));
}

/// A runner that takes the call and never answers is waited on for a bound, and then it is gone.
#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_never_answers_is_given_up_on_within_the_bound() {
    let fake = Fake::start(1).await;
    fake.state
        .hang
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let patience = Patience {
        call: Duration::from_millis(100),
        ..quick(2)
    };
    let client = DoorClient::new(fake.link(), patience);
    let error = client.report("Stop", vec![]).await.unwrap_err();
    assert!(
        matches!(&error, ToolsError::RunnerGone { attempts: 2, .. }),
        "{error:?}"
    );
    // Both tries reached it, under the one id.
    let calls: Vec<Seen> = fake.state.seen();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0], calls[1]);
}

/// The key of another run is refused, and a refusal is not repeated: the same words would come back.
#[tokio::test(flavor = "multi_thread")]
async fn another_runs_key_is_refused_and_not_repeated() {
    let fake = Fake::start(1).await;
    let other = Fake::start(2).await;
    // The first run's door, the second run's key.
    let link = Link::from_bytes(&swapped(&fake, &other), "test").unwrap();
    let client = DoorClient::new(link, quick(3));
    let error = client.report("Stop", vec![]).await.unwrap_err();
    assert_eq!(error, ToolsError::KeyRefused);
    assert_eq!(fake.state.seen(), vec![]);
    assert!(!format!("{error:?} {error}").contains(&other.key));
}

/// The record of `door` with the key of `other`.
fn swapped(door: &Fake, other: &Fake) -> Vec<u8> {
    let mut record: local_record::Record = local_record::Record::decode(&door.record).unwrap();
    let theirs: local_record::Record = local_record::Record::decode(&other.record).unwrap();
    record.bearer = theirs.bearer;
    record.encode()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_key_is_in_no_debug_and_no_error_of_the_client() {
    let fake = Fake::start(1).await;
    let link = fake.link();
    let client = DoorClient::new(link.clone(), quick(1));
    for text in [
        format!("{link:?}"),
        format!("{client:?}"),
        format!("{:?}", quick(1)),
    ] {
        assert!(!text.contains(&fake.key), "{text}");
    }
}

// ---- the link ----

fn env_of(path: &str) -> process_env::EnvSnapshot {
    process_env::EnvSnapshot::of([(DOOR_VARIABLE, path)])
}

#[test]
fn a_program_started_with_no_door_says_which_variable_it_lacked() {
    let fs = Rooted::temp().unwrap();
    let error = Link::from_environment(
        &process_env::EnvSnapshot::of(Vec::<(&str, &str)>::new()),
        &fs,
    )
    .unwrap_err();
    assert_eq!(
        error,
        ToolsError::NoDoor {
            variable: DOOR_VARIABLE.into()
        }
    );
}

#[test]
fn a_door_file_that_is_missing_or_not_a_record_is_told_without_its_content() {
    let fs = Rooted::temp().unwrap();
    let path = std::path::Path::new("/door.json");
    let missing = Link::from_environment(&env_of("/door.json"), &fs).unwrap_err();
    assert!(
        matches!(missing, ToolsError::DoorUnreadable { .. }),
        "{missing:?}"
    );
    fs.write_atomic(
        path,
        b"secret-looking-content",
        file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .unwrap();
    let malformed = Link::from_environment(&env_of("/door.json"), &fs).unwrap_err();
    assert_eq!(
        malformed,
        ToolsError::DoorMalformed {
            path: "/door.json".into()
        }
    );
    assert!(!format!("{malformed:?}").contains("secret-looking"));
}

// ---- the hook ----

fn hook_run(env: &process_env::EnvSnapshot, fs: &dyn Fs, stdin: &[u8]) -> (i32, Vec<u8>, String) {
    let mut input = stdin;
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let say = |d: &dyn Diagnostic| d.to_string();
    let exit = run_hook(
        env,
        fs,
        "Stop",
        &say,
        Streams {
            stdin: &mut input,
            stdout: &mut out,
            stderr: &mut err,
        },
    );
    (exit, out, String::from_utf8(err).unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hook_prints_what_the_runner_answers_and_exits_well() {
    let fake = Fake::start(1).await;
    *fake.state.report_output.lock().unwrap() = b"{\"continue\":true}".to_vec();
    let fs = Rooted::temp().unwrap();
    fs.write_atomic(
        std::path::Path::new("/door.json"),
        &fake.record,
        file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .unwrap();
    let env = env_of("/door.json");
    // `run_hook` makes its own runtime, so it runs off this one.
    let (exit, out, err) =
        tokio::task::spawn_blocking(move || hook_run(&env, &fs, b"claude's own json"))
            .await
            .unwrap();
    assert_eq!(
        (exit, out.as_slice(), err.as_str()),
        (0, &b"{\"continue\":true}"[..], "")
    );
    assert!(
        matches!(&fake.state.seen()[..], [Seen::Report { input, .. }] if input == b"claude's own json")
    );
}

/// A hook never breaks its agent: nothing on stdout, the warning on stderr, exit 0.
#[test]
fn a_hook_with_no_door_prints_nothing_warns_and_exits_well() {
    let fs = Rooted::temp().unwrap();
    let env = process_env::EnvSnapshot::of(Vec::<(&str, &str)>::new());
    let (exit, out, err) = hook_run(&env, &fs, b"{}");
    assert_eq!((exit, out.len()), (0, 0));
    assert_eq!(err, "agent-tools-no-door variable=CTXLOOM_DOOR\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hook_whose_runner_is_gone_or_silent_comes_to_nothing_and_a_warning() {
    let mut gone = Fake::start(1).await;
    let client = DoorClient::new(gone.link(), quick(2));
    gone.stop().await;
    let outcome = hook(&client, "Stop", b"{}".to_vec()).await;
    assert_eq!(outcome.stdout, Vec::<u8>::new());
    assert!(matches!(
        outcome.warning,
        Some(ToolsError::RunnerGone { attempts: 2, .. })
    ));

    let silent = Fake::start(2).await;
    silent
        .state
        .hang
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let client = DoorClient::new(
        silent.link(),
        Patience {
            call: Duration::from_millis(100),
            ..quick(1)
        },
    );
    let outcome = hook(&client, "Stop", b"{}".to_vec()).await;
    assert_eq!(outcome.stdout, Vec::<u8>::new());
    assert!(matches!(
        outcome.warning,
        Some(ToolsError::RunnerGone { .. })
    ));
}

// ---- mcp serve ----

struct Wire {
    to: tokio::io::DuplexStream,
    from: tokio::io::Lines<BufReader<tokio::io::DuplexStream>>,
    next: u64,
}

impl Wire {
    async fn start(fake: &Fake, patience: Patience) -> Wire {
        let (to, server_in) = tokio::io::duplex(1 << 16);
        let (server_out, from) = tokio::io::duplex(1 << 16);
        let server = Server::with_patience(fake.link(), "9.9.9", said(), (patience, patience));
        tokio::spawn(serve_over(server, server_in, server_out));
        let mut wire = Wire {
            to,
            from: BufReader::new(from).lines(),
            next: 1,
        };
        let init = wire
            .call("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}))
            .await;
        assert_eq!(init["result"]["serverInfo"]["name"], "ctxloom");
        wire.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
        wire
    }

    async fn send(&mut self, message: &Value) {
        self.to
            .write_all(format!("{message}\n").as_bytes())
            .await
            .unwrap();
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        loop {
            let line = self
                .from
                .next_line()
                .await
                .unwrap()
                .expect("the server answers");
            let answer: Value = serde_json::from_str(&line).unwrap();
            if answer["id"] == json!(id) {
                return answer;
            }
        }
    }

    async fn tool(&mut self, name: &str, arguments: Value) -> Value {
        self.call("tools/call", json!({"name": name, "arguments": arguments}))
            .await["result"]
            .clone()
    }
}

fn text_of(result: &Value) -> String {
    result["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// The scenario's other half: each tool offered is a call of the descriptor, and each call of the
/// descriptor but the ask is a tool offered.
#[tokio::test(flavor = "multi_thread")]
async fn the_tools_offered_are_the_descriptors_tools_and_the_permission_tool() {
    let fake = Fake::start(1).await;
    let mut wire = Wire::start(&fake, quick(1)).await;
    let listed = wire.call("tools/list", json!({})).await;
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, TOOL_NAMES);
    let offered = door_proto::calls_offered();
    let mut of_calls: Vec<String> = calls_of_tools()
        .into_iter()
        .filter_map(|(_, call)| call)
        .map(str::to_owned)
        .collect();
    of_calls.sort();
    let mut described = offered.tools.clone();
    described.sort();
    assert_eq!(of_calls, described);
    // The one that is no tool of the descriptor is the ask.
    let asks: Vec<&str> = catalog::DEFS
        .iter()
        .filter(|d| d.call.is_none())
        .map(|d| d.name)
        .collect();
    assert_eq!(asks, vec![APPROVAL_PROMPT]);
    assert!(offered.rpcs.iter().any(|r| r.method == "AskPermission"));
}

/// RUN-PLACE-001's reason: no tool has an argument in which a caller says who it is.
#[test]
fn no_tool_has_an_argument_that_names_the_caller() {
    for tool in tools() {
        let properties = tool
            .input_schema
            .get("properties")
            .and_then(Value::as_object)
            .unwrap();
        for name in properties.keys() {
            assert!(
                !["from", "sender", "caller", "run", "as", "who", "identity"]
                    .contains(&name.as_str()),
                "{} has {name}",
                tool.name
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn server_discover_is_answered_before_initialize_and_not_passed_on() {
    let fake = Fake::start(1).await;
    let (mut to, server_in) = tokio::io::duplex(1 << 16);
    let (server_out, from) = tokio::io::duplex(1 << 16);
    let server = Server::new(fake.link(), "1", said());
    tokio::spawn(serve_over(server, server_in, server_out));
    to.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":\"d1\",\"method\":\"server/discover\"}\n")
        .await
        .unwrap();
    let line = BufReader::new(from)
        .lines()
        .next_line()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&line).unwrap(),
        json!({"jsonrpc": "2.0", "id": "d1", "result": {}})
    );
}

/// Review of 28 December (second round), finding 8: the agent that closed a child is told which worktrees were kept or not removed.
#[tokio::test(flavor = "multi_thread")]
async fn a_close_that_kept_a_worktree_tells_the_agent_where_and_why() {
    let fake = Fake::start(1).await;
    let mut wire = Wire::start(&fake, quick(1)).await;
    *fake.state.tool_answer.lock().unwrap() = Some(wire::tool_answer::Answer::Closed(
        wire::tool_answer::Closed {
            worker: "brave-otter".into(),
            children: vec!["quiet-silver-fern".into()],
            kept: vec![
                wire::tool_answer::KeptTree {
                    worker: "quiet-silver-fern".into(),
                    folder: "/trees/quiet-silver-fern".into(),
                    ignored: vec!["deploy.key".into()],
                    not_removed_why: String::new(),
                },
                wire::tool_answer::KeptTree {
                    worker: "brave-otter".into(),
                    folder: "/trees/brave-otter".into(),
                    ignored: Vec::new(),
                    not_removed_why: "a lock holds it".into(),
                },
            ],
        },
    ));
    let closed = wire
        .tool(
            "child_close",
            json!({"child": "brave-otter", "with_children": true}),
        )
        .await;
    assert_eq!(
        serde_json::from_str::<Value>(&text_of(&closed)).unwrap(),
        json!({
            "closed": "brave-otter",
            "children_closed": ["quiet-silver-fern"],
            "worktrees_kept": [
                {"worker": "quiet-silver-fern", "folder": "/trees/quiet-silver-fern", "small_ignored_files": ["deploy.key"]},
                {"worker": "brave-otter", "folder": "/trees/brave-otter", "not_removed_because": "a lock holds it"},
            ]
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn each_tool_is_the_one_call_of_the_door_it_names() {
    let fake = Fake::start(1).await;
    let mut wire = Wire::start(&fake, quick(1)).await;
    *fake.state.tool_answer.lock().unwrap() = Some(wire::tool_answer::Answer::Launched(
        wire::tool_answer::Launched {
            worker: "brave-otter".into(),
            notes: vec!["brave-otter works in your folder".into()],
        },
    ));
    let launched = wire
        .tool(
            "child_launch",
            json!({"role": "developer", "task": "fix it"}),
        )
        .await;
    assert_eq!(launched["isError"], json!(false));
    assert_eq!(
        serde_json::from_str::<Value>(&text_of(&launched)).unwrap(),
        json!({"launched": "brave-otter", "notes": ["brave-otter works in your folder"]})
    );
    wire.tool("child_stop", json!({"child": "brave-otter"}))
        .await;
    wire.tool("child_close", json!({"child": "brave-otter"}))
        .await;
    wire.tool(
        "child_close",
        json!({"child": "brave-otter", "with_children": true}),
    )
    .await;
    wire.tool(
        "message_send",
        json!({"to": "brave-otter", "text": "hi", "way": "urgent"}),
    )
    .await;
    wire.tool("message_send", json!({"to": "brave-otter", "text": "hi"}))
        .await;
    wire.tool("worker_list", json!({})).await;
    use wire::tool_request::Tool;
    let tools: Vec<Tool> = fake
        .state
        .seen()
        .into_iter()
        .map(|s| match s {
            Seen::Tool { tool, .. } => tool,
            o => panic!("{o:?}"),
        })
        .collect();
    assert_eq!(
        tools,
        vec![
            Tool::LaunchChild(wire::LaunchChild {
                role: "developer".into(),
                task: "fix it".into(),
                directory: String::new()
            }),
            Tool::StopChild(wire::StopChild {
                worker: "brave-otter".into()
            }),
            Tool::CloseChild(wire::CloseChild {
                worker: "brave-otter".into(),
                with_children: false,
            }),
            Tool::CloseChild(wire::CloseChild {
                worker: "brave-otter".into(),
                with_children: true,
            }),
            Tool::SendMessage(wire::SendMessage {
                to: "brave-otter".into(),
                text: "hi".into(),
                way: wire::Way::Urgent as i32
            }),
            Tool::SendMessage(wire::SendMessage {
                to: "brave-otter".into(),
                text: "hi".into(),
                way: wire::Way::Wake as i32
            }),
            Tool::ListWorkers(wire::ListWorkers {}),
        ]
    );
}

/// A child that is not the caller's own is refused by the daemon; the agent reads why and what to do.
#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_is_the_tools_error_with_why_and_what_to_do() {
    let fake = Fake::start(1).await;
    *fake.state.tool_answer.lock().unwrap() = Some(wire::tool_answer::Answer::Refused(
        wire::tool_answer::Refused {
            why: "quiet-silver-fern is not your child.".into(),
            what_to_do: "Stop only children you launched.".into(),
        },
    ));
    let mut wire = Wire::start(&fake, quick(1)).await;
    let result = wire
        .tool("child_stop", json!({"child": "quiet-silver-fern"}))
        .await;
    assert_eq!(result["isError"], json!(true));
    let text = text_of(&result);
    assert!(
        text.contains("quiet-silver-fern is not your child.")
            && text.contains("Stop only children you launched."),
        "{text}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn arguments_that_do_not_fit_are_the_tools_error_and_reach_no_runner() {
    let fake = Fake::start(1).await;
    let mut wire = Wire::start(&fake, quick(1)).await;
    for (tool, arguments, code) in [
        ("child_launch", json!({}), "agent-tools-argument-missing"),
        (
            "child_launch",
            json!({"role": "r", "from": "someone"}),
            "agent-tools-unknown-argument",
        ),
        (
            "child_launch",
            json!({"role": 7}),
            "agent-tools-argument-type",
        ),
        (
            "message_send",
            json!({"to": "a", "text": "b", "way": "shout"}),
            "agent-tools-way-invalid",
        ),
        ("child_wipe", json!({}), "agent-tools-unknown-tool"),
    ] {
        let result = wire.tool(tool, arguments).await;
        assert_eq!(result["isError"], json!(true), "{tool}");
        assert!(
            text_of(&result).starts_with(code),
            "{tool}: {}",
            text_of(&result)
        );
    }
    assert_eq!(fake.state.seen(), vec![]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_permission_tool_answers_in_claudes_shape() {
    let fake = Fake::start(1).await;
    let mut wire = Wire::start(&fake, quick(1)).await;
    let asked = json!({"tool_name": "Bash", "input": {"command": "rm -rf build/"}, "tool_use_id": "toolu_1"});
    *fake.state.ask_answer.lock().unwrap() = Some(wire::ask_answer::Answer::Allowed(
        wire::ask_answer::Allowed {
            input: br#"{"command":"rm -rf build/"}"#.to_vec(),
            option: "allow-once".into(),
        },
    ));
    let allowed: Value =
        serde_json::from_str(&text_of(&wire.tool(APPROVAL_PROMPT, asked.clone()).await)).unwrap();
    assert_eq!(
        allowed,
        json!({"behavior": "allow", "updatedInput": {"command": "rm -rf build/"}})
    );
    *fake.state.ask_answer.lock().unwrap() =
        Some(wire::ask_answer::Answer::Denied(wire::ask_answer::Denied {
            why: "nobody answered".into(),
        }));
    let denied: Value =
        serde_json::from_str(&text_of(&wire.tool(APPROVAL_PROMPT, asked).await)).unwrap();
    assert_eq!(
        denied,
        json!({"behavior": "deny", "message": "nobody answered"})
    );
    // Claude's own id of the call is the ask's call id: the same call asked again is the same ask.
    let calls: Vec<String> = fake
        .state
        .seen()
        .into_iter()
        .map(|s| match s {
            Seen::Ask { call, .. } => call,
            o => panic!("{o:?}"),
        })
        .collect();
    assert_eq!(calls, vec!["ask-toolu_1", "ask-toolu_1"]);
}

/// An ask that cannot be put is a denial, never an allowance.
#[tokio::test(flavor = "multi_thread")]
async fn a_permission_ask_the_runner_cannot_take_is_denied() {
    let mut fake = Fake::start(1).await;
    let mut wire = Wire::start(&fake, quick(2)).await;
    fake.stop().await;
    let result = wire
        .tool(
            APPROVAL_PROMPT,
            json!({"tool_name": "Bash", "input": {}, "tool_use_id": "t"}),
        )
        .await;
    let answer: Value = serde_json::from_str(&text_of(&result)).unwrap();
    assert_eq!(answer["behavior"], "deny");
    assert!(answer["message"]
        .as_str()
        .unwrap()
        .starts_with("agent-tools-runner-gone"));
}

/// A call Claude cancels while its ask waits is dropped, and with it the ask's wait at the runner.
#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_permission_call_drops_the_wait() {
    let fake = Fake::start(1).await;
    fake.state
        .hang
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let (tx, dropped) = oneshot_pair();
    *fake.state.dropped.lock().unwrap() = Some(tx);
    let mut wire = Wire::start(&fake, quick(1)).await;
    let id = wire.next;
    wire.send(&json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": APPROVAL_PROMPT, "arguments": {"tool_name": "Bash", "input": {}, "tool_use_id": "t"}}})).await;
    fake.state.started.notified().await;
    wire.send(&json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": id, "reason": "steered"}})).await;
    dropped.await.unwrap();
}

fn oneshot_pair() -> (
    tokio::sync::oneshot::Sender<()>,
    tokio::sync::oneshot::Receiver<()>,
) {
    tokio::sync::oneshot::channel()
}

/// RUN-ASK-006: "for this session" and "always" go back to Claude as Claude's own permission updates, for the call that was asked;
/// the options offered are those that Claude can keep a rule for, and nothing about them is kept here.
#[tokio::test(flavor = "multi_thread")]
async fn a_permission_update_goes_back_as_claude_reads_it_and_the_options_say_what_can_be_kept() {
    let fake = Fake::start(1).await;
    let mut wire = Wire::start(&fake, quick(1)).await;
    let asked = json!({"tool_name": "Bash", "input": {"command": "touch hi.txt"}, "tool_use_id": "toolu_2"});
    let mut shown = Vec::new();
    for (option, destination) in [("for this session", "session"), ("always", "localSettings")] {
        *fake.state.ask_answer.lock().unwrap() = Some(wire::ask_answer::Answer::Allowed(
            wire::ask_answer::Allowed {
                input: br#"{"command":"touch hi.txt"}"#.to_vec(),
                option: option.into(),
            },
        ));
        let told: Value =
            serde_json::from_str(&text_of(&wire.tool(APPROVAL_PROMPT, asked.clone()).await))
                .unwrap();
        assert_eq!(
            told,
            json!({"behavior": "allow", "updatedInput": {"command": "touch hi.txt"},
                   "updatedPermissions": [{"type": "addRules", "behavior": "allow", "destination": destination,
                       "rules": [{"toolName": "Bash", "ruleContent": "touch hi.txt"}]}]})
        );
        shown.push(told);
    }
    assert_eq!(shown.len(), 2);
    // A tool that has no rule to keep offers a yes for this call and a no, and no more.
    let other =
        json!({"tool_name": "WebSearch", "input": {"query": "x"}, "tool_use_id": "toolu_3"});
    let _ = wire.tool(APPROVAL_PROMPT, other).await;
    let offered: Vec<Vec<String>> = fake
        .state
        .seen()
        .into_iter()
        .filter_map(|s| match s {
            Seen::Ask { options, .. } => Some(options),
            _ => None,
        })
        .collect();
    assert_eq!(
        offered[0],
        ["allow-once", "for this session", "always", "deny"]
    );
    assert_eq!(offered[2], ["allow-once", "deny"]);
}

/// RUN-PLACE-004: what an agent is given to report with has no tool that answers an ask, its own or another's, nor one that reads
/// the person's inbox: the permission tool is the only one that has to do with an ask, and it only puts one.
#[test]
fn no_tool_of_the_agent_answers_an_ask_or_reads_the_inbox() {
    let names: Vec<String> = catalog::tools()
        .iter()
        .map(|t| t.name.to_string())
        .collect();
    assert!(!names.is_empty());
    for name in &names {
        assert!(
            !name.contains("answer") && !name.contains("inbox") && !name.contains("dismiss"),
            "{name} answers or reads what is the person's"
        );
    }
    assert!(names.iter().any(|n| n == APPROVAL_PROMPT));
}

/// A rule that Claude keeps is written only where it matches exactly this call: a command with a `*`, a separator, a substitution or
/// a newline, and a path that is not absolute and plain, are allowed once or denied, and nothing wider is offered. What the agent
/// writes is the agent's choice, so it is judged character by character.
#[test]
fn a_rule_is_offered_only_where_it_matches_this_call_and_no_other() {
    let wide = [
        "rm build/*",
        "rm build/ *",
        "ls:*",
        "ls; rm -rf x",
        "ls && rm x",
        "ls || rm x",
        "ls | sh",
        "ls & rm x",
        "ls\nrm x",
        "echo $(rm x)",
        "echo `rm x`",
        "cat < /etc/passwd",
        "echo a > b",
        "echo \\*",
        " ls",
        "ls ",
        "",
        "echo $HOME",
    ];
    for command in wide {
        assert_eq!(
            options("Bash", &json!({ "command": command })),
            ["allow-once", "deny"],
            "{command:?}"
        );
    }
    for command in ["touch hi.txt", "git commit -m \"a b\"", "ls -la src/"] {
        assert_eq!(
            options("Bash", &json!({ "command": command })).len(),
            4,
            "{command}"
        );
    }
    for path in [
        "relative.txt",
        "/work/../etc/x",
        "/work/./x",
        "/work//x",
        "/work/*.rs",
        "/work/a[1].txt",
        "/work/dir/",
        "/work/!x",
        "/",
    ] {
        assert_eq!(
            options("Write", &json!({ "file_path": path })),
            ["allow-once", "deny"],
            "{path}"
        );
    }
    assert_eq!(
        options("Write", &json!({ "file_path": "/work/a.txt" })).len(),
        4
    );
    // The rule for a file is the `Edit` rule, with the absolute path written `//path`.
    assert_eq!(
        rule_update("Write", &json!({ "file_path": "/work/a.txt" }), "session"),
        Some(
            json!({"type": "addRules", "behavior": "allow", "destination": "session",
                    "rules": [{"toolName": "Edit", "ruleContent": "//work/a.txt"}]})
        )
    );
    // A tool that has no rule that is shown to match is allowed once or denied.
    for tool in ["Read", "NotebookEdit", "WebFetch"] {
        assert_eq!(
            options(tool, &json!({ "file_path": "/work/a.txt" })),
            ["allow-once", "deny"],
            "{tool}"
        );
    }
}
