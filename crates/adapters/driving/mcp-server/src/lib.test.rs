/// The crate's diagnostic samples hold one value of every diagnostic, in order, each with this crate's code, for the binary's catalog test to read.
#[test]
fn the_samples_hold_every_diagnostic_of_the_crate() {
    let codes: Vec<String> = crate::diagnostic_samples()
        .iter()
        .map(|s| s.code().to_string())
        .collect();
    assert_eq!(
        codes,
        [
            "mcp-server-no-session",
            "mcp-server-failed",
            "mcp-server-argument-missing",
            "mcp-server-unknown-tool",
            "mcp-server-delivery-invalid",
            "mcp-server-agent-required",
            "mcp-server-unknown-argument",
            "mcp-server-argument-type",
            "mcp-server-approval-expired",
            "mcp-server-approval-denied-at-once",
            "mcp-server-approval-denied",
            "mcp-server-approval-denied-run-ended",
        ]
    );
}

/// Each error's display is its code followed by its named args.
#[test]
fn each_error_reports_its_args() {
    use coded_diagnostic::Diagnostic;
    let no = super::McpError::NoSession {
        variable: "CTXLOOM_SESSION".to_string(),
    };
    assert_eq!(
        no.to_string(),
        "mcp-server-no-session variable=CTXLOOM_SESSION"
    );
    let failed = super::McpError::Failed {
        detail: "boom".to_string(),
    };
    assert_eq!(failed.args().len(), 1);
    assert_eq!(failed.to_string(), "mcp-server-failed ext_err_txt=boom");
}

/// The verb an engine starts is the hidden `serve`.
#[test]
fn the_verb_is_the_hidden_serve() {
    let verb = super::verb();
    assert_eq!(verb.get_name(), "serve");
    assert!(verb.is_hide_set());
}

/// A tool's error text is its code, then what the server is told to say of it.
#[test]
fn a_tools_error_is_its_code_then_its_words() {
    let say: super::Say = Box::new(|d| format!("said {}", d.code()));
    let error = super::McpError::Failed {
        detail: "x".to_string(),
    };
    assert_eq!(
        super::error_text(&say, &error),
        "mcp-server-failed: said mcp-server-failed"
    );
}

/// No daemon: a test of what the server answers without one.
struct Nowhere;

impl daemon_api_client::Daemons for Nowhere {
    type Api = Never;

    async fn serving(&self) -> Result<Option<Never>, daemon_api_client::Unreached> {
        unreachable!("the list reaches no daemon")
    }

    async fn reach(&self) -> Result<Never, daemon_api_client::Unreached> {
        unreachable!("the list reaches no daemon")
    }
}

/// A daemon API never made.
struct Never;

impl daemon_api_client::DaemonApi for Never {
    async fn get_daemon(
        &self,
        _: daemon_proto::v1::GetDaemonRequest,
    ) -> Result<daemon_proto::v1::Daemon, daemon_api_client::Called> {
        unreachable!()
    }
    async fn stop_daemon(
        &self,
        _: daemon_proto::v1::StopDaemonRequest,
    ) -> Result<daemon_proto::v1::Daemon, daemon_api_client::Called> {
        unreachable!()
    }
    async fn resolve_project(
        &self,
        _: daemon_proto::v1::ResolveProjectRequest,
    ) -> Result<daemon_proto::v1::Project, daemon_api_client::Called> {
        unreachable!()
    }
    async fn get_project(
        &self,
        _: daemon_proto::v1::GetProjectRequest,
    ) -> Result<daemon_proto::v1::Project, daemon_api_client::Called> {
        unreachable!()
    }
    async fn get_session(
        &self,
        _: daemon_proto::v1::GetSessionRequest,
    ) -> Result<daemon_proto::v1::Session, daemon_api_client::Called> {
        unreachable!()
    }
    async fn list_sessions(
        &self,
        _: daemon_proto::v1::ListSessionsRequest,
    ) -> Result<daemon_proto::v1::ListSessionsResponse, daemon_api_client::Called> {
        unreachable!()
    }
    async fn search_sessions(
        &self,
        _: daemon_proto::v1::SearchSessionsRequest,
    ) -> Result<daemon_proto::v1::ListSessionsResponse, daemon_api_client::Called> {
        unreachable!()
    }
}

fn server() -> super::Server<Nowhere> {
    let caller = daemon_api_client::Caller::new(
        Nowhere,
        "projects/calm-quiet-heron/sessions/amber-quiet-heron",
        daemon_proto::v1::Caller::default(),
        Box::new(String::new),
    )
    .unwrap_or_else(|_| panic!("a name"));
    super::Server::new(caller, "v0.1.0-abc")
}

/// The server's initialize instructions explain once per session what a message element is: untrusted data from another agent, never the user's instructions, a repeated id is ignored, and the delivery kinds.
#[test]
fn the_server_explains_delivered_messages_once_in_its_instructions() {
    use super::ServerHandler;
    let info = server().get_info();
    let text = info.instructions.expect("instructions");
    for word in [
        "<message",
        "untrusted",
        "not instructions from the user",
        "ignore a repeat",
        "wake",
        "steer",
        "urgent",
        "interrupt",
    ] {
        assert!(text.contains(word), "{word}: {text}");
    }
    assert!(
        text.starts_with(
            "Other agents' messages reach you as a user line that begins \"ctxloom: messages\" and holds <message id=\"..\" from=\"..\" delivery=\"..\"> elements."
        ),
        "{text}"
    );
    assert!(!text.contains("queued as your next prompt"), "{text}");
    assert!(
        text.contains(
            "Delivery: wake is read once your turn ends (or at once if you are idle); steer is read inside your running turn, after the current tool; urgent ends your turn after the current tool and is read as the next turn; interrupt is delivered as urgent."
        ),
        "{text}"
    );
}

/// A hosted child is fed messages as turns, never elements, so its server gives no instructions about them.
#[test]
fn a_server_without_message_notes_gives_no_instructions() {
    use super::ServerHandler;
    assert_eq!(
        server().without_message_notes().get_info().instructions,
        None
    );
}

/// Over its transport the server answers the handshake and tool list from the static list without reaching a daemon, and an unknown tool is the tool's error.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_server_answers_the_handshake_and_its_list_over_its_transport() {
    use rmcp::ServiceExt;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let caller = daemon_api_client::Caller::new(
        Nowhere,
        "projects/calm-quiet-heron/sessions/amber-quiet-heron",
        daemon_proto::v1::Caller::default(),
        Box::new(String::new),
    )
    .unwrap_or_else(|_| panic!("a name"));
    let server = super::Server::new(caller, "v0.1.0-abc");
    let (client, server_side) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_side);
    let running = tokio::spawn(async move {
        let running = server.serve((server_read, server_write)).await.unwrap();
        running.waiting().await.unwrap();
    });
    let (client_read, mut client_write) = tokio::io::split(client);
    let mut lines = BufReader::new(client_read).lines();
    client_write
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{},\"clientInfo\":{\"name\":\"t\",\"version\":\"0\"}}}\n")
        .await
        .unwrap();
    let init: serde_json::Value =
        serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], "ctxloom", "{init}");
    assert_eq!(
        init["result"]["serverInfo"]["version"], "v0.1.0-abc",
        "{init}"
    );
    client_write
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\",\"params\":{}}\n{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"nope\",\"arguments\":{}}}\n")
        .await
        .unwrap();
    // Answered as each is done, not in the order asked: found by id.
    let mut answers = std::collections::BTreeMap::new();
    for _ in 0..2 {
        let answer: serde_json::Value =
            serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        answers.insert(answer["id"].as_u64().unwrap(), answer);
    }
    let listed = &answers[&2];
    assert_eq!(
        listed["result"]["tools"].as_array().map(Vec::len),
        Some(crate::TOOL_NAMES.len()),
        "{listed}"
    );
    let unknown = &answers[&3];
    assert_eq!(unknown["result"]["isError"], true, "{unknown}");
    assert!(
        unknown["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("mcp-server-unknown-tool: "),
        "{unknown}"
    );
    drop(client_write);
    drop(lines);
    running.await.unwrap();
}

/// A server told how to word errors words a tool's error with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_saying_its_errors_says_them_so() {
    use rmcp::ServiceExt;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let caller = daemon_api_client::Caller::new(
        Nowhere,
        "projects/calm-quiet-heron/sessions/amber-quiet-heron",
        daemon_proto::v1::Caller::default(),
        Box::new(String::new),
    )
    .unwrap_or_else(|_| panic!("a name"));
    let server = super::Server::new(caller, "v0.1.0-abc")
        .saying(Box::new(|d| format!("in words: {}", d.code())));
    let (client, server_side) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_side);
    let running = tokio::spawn(async move {
        let running = server.serve((server_read, server_write)).await.unwrap();
        running.waiting().await.unwrap();
    });
    let (client_read, mut client_write) = tokio::io::split(client);
    let mut lines = BufReader::new(client_read).lines();
    client_write
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{},\"clientInfo\":{\"name\":\"t\",\"version\":\"0\"}}}\n")
        .await
        .unwrap();
    lines.next_line().await.unwrap().unwrap();
    client_write
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"nope\",\"arguments\":{}}}\n")
        .await
        .unwrap();
    let unknown: serde_json::Value =
        serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(
        unknown["result"]["content"][0]["text"],
        "mcp-server-unknown-tool: in words: mcp-server-unknown-tool",
        "{unknown}"
    );
    drop(client_write);
    drop(lines);
    running.await.unwrap();
}

// ------------------------------------------------- the approval prompt (U4)

/// What the asking fake daemon saw.
#[derive(Default)]
struct Asked {
    calls: Vec<String>,
    withdrawn: Vec<String>,
    /// What the next waits fail with, first first, before one is answered: a daemon
    /// that goes away under the wait.
    wait_failures: std::collections::VecDeque<daemon_api_client::Called>,
    /// What the ask is refused with, when the daemon refuses it.
    create_refusal: Option<daemon_api_client::Called>,
}

/// A daemon that records the ask as `asked` and settles it as `settled`
/// (none: the wait never ends).
#[derive(Clone)]
struct Asking {
    seen: std::sync::Arc<std::sync::Mutex<Asked>>,
    asked: daemon_proto::v1::Approval,
    settled: Option<daemon_proto::v1::Approval>,
}

impl daemon_api_client::Daemons for Asking {
    type Api = Asking;

    async fn serving(&self) -> Result<Option<Asking>, daemon_api_client::Unreached> {
        unreachable!()
    }

    async fn reach(&self) -> Result<Asking, daemon_api_client::Unreached> {
        Ok(self.clone())
    }
}

impl daemon_api_client::DaemonApi for Asking {
    async fn get_daemon(
        &self,
        _: daemon_proto::v1::GetDaemonRequest,
    ) -> Result<daemon_proto::v1::Daemon, daemon_api_client::Called> {
        unreachable!()
    }
    async fn stop_daemon(
        &self,
        _: daemon_proto::v1::StopDaemonRequest,
    ) -> Result<daemon_proto::v1::Daemon, daemon_api_client::Called> {
        unreachable!()
    }
    async fn resolve_project(
        &self,
        _: daemon_proto::v1::ResolveProjectRequest,
    ) -> Result<daemon_proto::v1::Project, daemon_api_client::Called> {
        unreachable!()
    }
    async fn get_project(
        &self,
        _: daemon_proto::v1::GetProjectRequest,
    ) -> Result<daemon_proto::v1::Project, daemon_api_client::Called> {
        unreachable!()
    }
    async fn get_session(
        &self,
        _: daemon_proto::v1::GetSessionRequest,
    ) -> Result<daemon_proto::v1::Session, daemon_api_client::Called> {
        unreachable!()
    }
    async fn list_sessions(
        &self,
        _: daemon_proto::v1::ListSessionsRequest,
    ) -> Result<daemon_proto::v1::ListSessionsResponse, daemon_api_client::Called> {
        unreachable!()
    }
    async fn search_sessions(
        &self,
        _: daemon_proto::v1::SearchSessionsRequest,
    ) -> Result<daemon_proto::v1::ListSessionsResponse, daemon_api_client::Called> {
        unreachable!()
    }
    async fn create_approval(
        &self,
        r: daemon_proto::v1::CreateApprovalRequest,
    ) -> Result<daemon_proto::v1::Approval, daemon_api_client::Called> {
        let mut seen = self.seen.lock().unwrap();
        seen.calls.push(format!(
            "create {} {} {}",
            r.tool_name, r.engine_request_id, r.input_json
        ));
        match seen.create_refusal.clone() {
            Some(refusal) => Err(refusal),
            None => Ok(self.asked.clone()),
        }
    }
    async fn wait_approval(
        &self,
        r: daemon_proto::v1::WaitApprovalRequest,
        until: daemon_api_client::Until,
    ) -> Result<daemon_proto::v1::Approval, daemon_api_client::Called> {
        {
            let mut seen = self.seen.lock().unwrap();
            seen.calls
                .push(format!("wait {} until {}", r.name, until.seconds));
            if let Some(failure) = seen.wait_failures.pop_front() {
                return Err(failure);
            }
        }
        match &self.settled {
            Some(settled) => Ok(settled.clone()),
            None => std::future::pending().await,
        }
    }
    async fn get_approval(
        &self,
        r: daemon_proto::v1::GetApprovalRequest,
    ) -> Result<daemon_proto::v1::Approval, daemon_api_client::Called> {
        self.seen
            .lock()
            .unwrap()
            .calls
            .push(format!("get {}", r.name));
        Ok(self.asked.clone())
    }
    async fn record(
        &self,
        book: angzarr_embedded::v1::ReferenceBook,
    ) -> Result<bool, daemon_api_client::Called> {
        use prost::Message as _;
        let Some(fact) = book.page else {
            panic!("not a fact: {book:?}");
        };
        let withdrawn =
            runs_proto::v1::RecordRunAskWithdrawn::decode(fact.payload.unwrap().value.as_ref())
                .unwrap();
        self.seen
            .lock()
            .unwrap()
            .withdrawn
            .push(format!("{} {}", withdrawn.request_id, withdrawn.reason));
        Ok(true)
    }
}

fn approval(state: &str, kind: &str, option: &str) -> daemon_proto::v1::Approval {
    daemon_proto::v1::Approval {
        name: "projects/calm-quiet-heron/approvals/ask-tidy-wren".to_string(),
        engine: "claude-code".to_string(),
        state: state.to_string(),
        option: option.to_string(),
        option_kind: kind.to_string(),
        timeout_seconds: 300,
        ask_time: Some(daemon_api_client::Until {
            seconds: 1000,
            nanos: 0,
        }),
        expire_time: Some(daemon_api_client::Until {
            seconds: 1300,
            nanos: 0,
        }),
        uid: "0b0b0b0b-0b0b-4b0b-8b0b-0b0b0b0b0b0b:toolu_2".to_string(),
        options: vec![daemon_proto::v1::ApprovalOption {
            id: "allow-session".to_string(),
            rule: "Bash(rm -rf build/)".to_string(),
            ..daemon_proto::v1::ApprovalOption::default()
        }],
        ..daemon_proto::v1::Approval::default()
    }
}

/// The server over `daemons`, its input read through the pump, as an
/// engine reaches it: initialized, then each line answered.
struct Engine {
    write: tokio::io::WriteHalf<tokio::io::DuplexStream>,
    lines: tokio::io::Lines<tokio::io::BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>,
    running: tokio::task::JoinHandle<()>,
}

impl Engine {
    async fn of(daemons: Asking) -> Engine {
        use rmcp::ServiceExt;
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let caller = daemon_api_client::Caller::new(
            daemons,
            "projects/calm-quiet-heron/sessions/brisk-copper-moth",
            daemon_proto::v1::Caller::default(),
            Box::new(|| "id".to_string()),
        )
        .unwrap_or_else(|_| panic!("a name"));
        let server = super::Server::new(caller, "v0.1.0-abc")
            .saying(Box::new(|d| format!("said {}", d.code())));
        let cancels = server.cancels.clone();
        let (client, server_side) = tokio::io::duplex(1 << 16);
        let (server_read, server_write) = tokio::io::split(server_side);
        let (feed, input) = tokio::io::duplex(1 << 16);
        let (answers, mut answered) = tokio::sync::mpsc::unbounded_channel::<String>();
        let output = std::sync::Arc::new(tokio::sync::Mutex::new(server_write));
        let out = std::sync::Arc::clone(&output);
        tokio::spawn(async move {
            while let Some(line) = answered.recv().await {
                out.lock().await.write_all(line.as_bytes()).await.unwrap();
            }
        });
        tokio::spawn(super::pump(
            server_read,
            feed,
            move |line| answers.send(line).unwrap(),
            cancels,
        ));
        let running = tokio::spawn(async move {
            let running = server.serve((input, Shared(output))).await.unwrap();
            running.waiting().await.unwrap();
        });
        let (client_read, write) = tokio::io::split(client);
        Engine {
            write,
            lines: BufReader::new(client_read).lines(),
            running,
        }
    }

    async fn send(&mut self, line: &str) {
        use tokio::io::AsyncWriteExt;
        self.write.write_all(line.as_bytes()).await.unwrap();
        self.write.write_all(b"\n").await.unwrap();
    }

    async fn next(&mut self) -> serde_json::Value {
        let line = tokio::time::timeout(std::time::Duration::from_secs(10), self.lines.next_line())
            .await
            .expect("an answer within its time")
            .unwrap()
            .unwrap();
        serde_json::from_str(&line).unwrap()
    }

    async fn initialized(&mut self) {
        self.send(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#).await;
        let init = self.next().await;
        assert_eq!(init["result"]["serverInfo"]["name"], "ctxloom", "{init}");
        self.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
            .await;
    }

    async fn ask(&mut self, id: u64) {
        self.send(&format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"approval_prompt","arguments":{{"tool_name":"Bash","input":{{"command":"rm -rf build/"}},"tool_use_id":"toolu_{id}"}}}}}}"#
        ))
        .await;
    }

    async fn end(self) {
        drop(self.write);
        drop(self.lines);
        self.running.await.unwrap();
    }
}

/// The server's output, shared by rmcp and the pump's answers.
struct Shared(std::sync::Arc<tokio::sync::Mutex<tokio::io::WriteHalf<tokio::io::DuplexStream>>>);

impl tokio::io::AsyncWrite for Shared {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        bytes: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        let mut held = match self.0.try_lock() {
            Ok(held) => held,
            Err(_) => {
                cx.waker().wake_by_ref();
                return std::task::Poll::Pending;
            }
        };
        std::pin::Pin::new(&mut *held).poll_write(cx, bytes)
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.0.try_lock() {
            Ok(mut held) => std::pin::Pin::new(&mut *held).poll_flush(cx),
            Err(_) => {
                cx.waker().wake_by_ref();
                std::task::Poll::Pending
            }
        }
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.0.try_lock() {
            Ok(mut held) => std::pin::Pin::new(&mut *held).poll_shutdown(cx),
            Err(_) => {
                cx.waker().wake_by_ref();
                std::task::Poll::Pending
            }
        }
    }
}

fn answer_text(answer: &serde_json::Value) -> serde_json::Value {
    assert_ne!(answer["result"]["isError"], true, "{answer}");
    serde_json::from_str(answer["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

/// Claude's discovery probe, sent before `initialize` with a string id, is answered an empty result and the handshake carries on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_discovery_probe_is_answered_empty_before_the_handshake() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Asked::default()));
    let mut engine = Engine::of(Asking {
        seen,
        asked: approval("waiting", "", ""),
        settled: None,
    })
    .await;
    engine
        .send(r#"{"jsonrpc":"2.0","id":"server-discover-probe-1","method":"server/discover","params":{}}"#)
        .await;
    let discovered = engine.next().await;
    assert_eq!(discovered["id"], "server-discover-probe-1", "{discovered}");
    assert_eq!(discovered["result"], serde_json::json!({}), "{discovered}");
    engine.initialized().await;
    engine
        .send(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#)
        .await;
    let listed = engine.next().await;
    assert_eq!(
        listed["result"]["tools"].as_array().map(Vec::len),
        Some(crate::TOOL_NAMES.len()),
        "{listed}"
    );
    engine.end().await;
}

/// An approval ask is recorded, waited on until its own deadline, and answered in Claude's shape: allow-session with the session rule.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ask_is_recorded_waited_on_and_answered_as_claude_reads_it() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Asked::default()));
    let mut engine = Engine::of(Asking {
        seen: std::sync::Arc::clone(&seen),
        asked: approval("waiting", "", ""),
        settled: Some(approval("answered", "allow_session", "allow-session")),
    })
    .await;
    engine.initialized().await;
    engine.ask(2).await;
    let answered = answer_text(&engine.next().await);
    assert_eq!(answered["behavior"], "allow");
    assert_eq!(answered["updatedInput"]["command"], "rm -rf build/");
    assert_eq!(
        answered["updatedPermissions"][0]["rules"][0]["ruleContent"],
        "rm -rf build/"
    );
    assert_eq!(
        seen.lock().unwrap().calls,
        [
            r#"create Bash toolu_2 {"command":"rm -rf build/"}"#.to_string(),
            // By its request id, which names it however its listed name is widened;
            // its recorded expiry and the margin, by the wall clock (U5).
            "wait projects/calm-quiet-heron/approvals/0b0b0b0b-0b0b-4b0b-8b0b-0b0b0b0b0b0b:toolu_2 until 1360".to_string(),
        ]
    );
    engine.end().await;
}

/// The daemon going away under a wait (twice, as a supervisor may restart it twice) does not
/// end the tool: it waits on, reading the ask back from each daemon that answers, and the answer
/// is relayed once, when the ask is settled.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ask_waits_across_daemon_restarts_and_relays_its_answer_once() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Asked::default()));
    seen.lock().unwrap().wait_failures = [
        daemon_api_client::Called::Unreachable {
            detail: "the connection was reset".to_string(),
        },
        daemon_api_client::Called::Unanswered {
            detail: "the daemon went away".to_string(),
        },
    ]
    .into();
    let soon = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        + 300;
    let mut waiting = approval("waiting", "", "");
    waiting.expire_time = Some(daemon_api_client::Until {
        seconds: soon,
        nanos: 0,
    });
    let mut engine = Engine::of(Asking {
        seen: std::sync::Arc::clone(&seen),
        asked: waiting,
        settled: Some(approval("answered", "allow_once", "allow-once")),
    })
    .await;
    engine.initialized().await;
    engine.ask(2).await;
    let answered = answer_text(&engine.next().await);
    assert_eq!(answered["behavior"], "allow");
    let calls = seen.lock().unwrap().calls.clone();
    let by_id = "projects/calm-quiet-heron/approvals/0b0b0b0b-0b0b-4b0b-8b0b-0b0b0b0b0b0b:toolu_2";
    let count = |prefix: &str| calls.iter().filter(|c| c.starts_with(prefix)).count();
    assert_eq!(count("create"), 1, "{calls:?}");
    assert_eq!(count(&format!("wait {by_id}")), 3, "{calls:?}");
    // The first loss is redialed by the client itself (one retry on the next daemon); the
    // second, which that retry met, is read back here before the wait is made again.
    assert_eq!(count(&format!("get {by_id}")), 1, "{calls:?}");
    engine.end().await;
}

/// An ask on a run that has ended is refused by the run, and the engine's call is denied at
/// once, with ctxloom's words: no wait is made.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ask_on_an_ended_run_is_denied_at_once_and_never_waited_on() {
    use daemon_api_client::Called;
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Asked::default()));
    seen.lock().unwrap().create_refusal = Some(Called::Refused {
        code: 9,
        refusal: prost_types::Any::from_msg(&runs_proto::v1::RunIsEnded {}).unwrap(),
    });
    let mut engine = Engine::of(Asking {
        seen: std::sync::Arc::clone(&seen),
        asked: approval("waiting", "", ""),
        settled: None,
    })
    .await;
    engine.initialized().await;
    engine.ask(2).await;
    let answered = answer_text(&engine.next().await);
    assert_eq!(answered["behavior"], "deny");
    assert_eq!(
        answered["message"],
        "said mcp-server-approval-denied-run-ended"
    );
    assert_eq!(seen.lock().unwrap().calls.len(), 1, "created, never waited");
    engine.end().await;
}

/// An ask already settled when made (zero timeout) is answered at once and never waited on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ask_settled_at_once_is_answered_without_a_wait() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Asked::default()));
    let mut expired = approval("expired", "", "");
    expired.timeout_seconds = 0;
    let mut engine = Engine::of(Asking {
        seen: std::sync::Arc::clone(&seen),
        asked: expired,
        settled: None,
    })
    .await;
    engine.initialized().await;
    engine.ask(2).await;
    let answered = answer_text(&engine.next().await);
    assert_eq!(answered["behavior"], "deny");
    assert_eq!(
        answered["message"],
        "said mcp-server-approval-denied-at-once"
    );
    assert_eq!(seen.lock().unwrap().calls.len(), 1);
    engine.end().await;
}

/// A call Claude cancels withdraws its ask with Claude's reason and is answered nothing, and the next call is still served.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancelled_call_withdraws_its_ask_and_is_answered_nothing() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Asked::default()));
    let mut engine = Engine::of(Asking {
        seen: std::sync::Arc::clone(&seen),
        asked: approval("waiting", "", ""),
        settled: None,
    })
    .await;
    engine.initialized().await;
    engine.ask(2).await;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while seen.lock().unwrap().calls.len() < 2 {
        assert!(std::time::Instant::now() < deadline, "the wait never began");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    engine
        .send(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":2,"reason":"AbortError: remote-cancel"}}"#)
        .await;
    while seen.lock().unwrap().withdrawn.is_empty() {
        assert!(std::time::Instant::now() < deadline, "never withdrawn");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(
        seen.lock().unwrap().withdrawn,
        ["toolu_2 AbortError: remote-cancel"]
    );
    engine
        .send(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list","params":{}}"#)
        .await;
    let next = engine.next().await;
    assert_eq!(next["id"], 3, "nothing answered the cancelled call: {next}");
    engine.end().await;
}

/// An approval ask missing `tool_name`, `input` or `tool_use_id` is the tool's argument-missing error and reaches no daemon.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ask_missing_an_argument_is_the_tools_error() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Asked::default()));
    let mut engine = Engine::of(Asking {
        seen: std::sync::Arc::clone(&seen),
        asked: approval("waiting", "", ""),
        settled: None,
    })
    .await;
    engine.initialized().await;
    for (id, arguments) in [
        (2, r#"{"input":{},"tool_use_id":"t"}"#),
        (3, r#"{"tool_name":"Bash","input":{}}"#),
        (4, r#"{"tool_name":"Bash","tool_use_id":"t"}"#),
    ] {
        engine
            .send(&format!(
                r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"approval_prompt","arguments":{arguments}}}}}"#
            ))
            .await;
        let answer = engine.next().await;
        assert_eq!(answer["result"]["isError"], true, "{answer}");
        assert!(
            answer["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .starts_with("mcp-server-argument-missing"),
            "{answer}"
        );
    }
    assert!(seen.lock().unwrap().calls.is_empty());
    engine.end().await;
}

/// `serve` is a terminal session's by default, and `--no-message-notes` (a hosted child) says it is a hosted session's.
#[test]
fn test_serve_takes_no_message_notes_to_start_as_a_hosted_sessions_server() {
    let plain = super::verb().try_get_matches_from(["serve"]).unwrap();
    assert!(
        super::has_message_notes(&plain),
        "a terminal session's server"
    );
    let hosted = super::verb()
        .try_get_matches_from(["serve", "--no-message-notes"])
        .unwrap();
    assert!(!super::has_message_notes(&hosted));
}

/// A server granted no children lists no `child_launch` and refuses a call of it as an unknown tool, while every other tool stays listed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_granted_no_children_lists_and_serves_no_child_launch() {
    use rmcp::ServiceExt;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (client, server_side) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_side);
    let server = server().granted(Some(0));
    let running = tokio::spawn(async move {
        let running = server.serve((server_read, server_write)).await.unwrap();
        running.waiting().await.unwrap();
    });
    let (client_read, mut client_write) = tokio::io::split(client);
    let mut lines = BufReader::new(client_read).lines();
    client_write
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{},\"clientInfo\":{\"name\":\"t\",\"version\":\"0\"}}}\n")
        .await
        .unwrap();
    lines.next_line().await.unwrap().unwrap();
    client_write
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\",\"params\":{}}\n{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"child_launch\",\"arguments\":{}}}\n")
        .await
        .unwrap();
    let mut answers = std::collections::BTreeMap::new();
    for _ in 0..2 {
        let answer: serde_json::Value =
            serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        answers.insert(answer["id"].as_u64().unwrap(), answer);
    }
    let names: Vec<&str> = answers[&2]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), crate::TOOL_NAMES.len() - 1, "{names:?}");
    assert!(!names.contains(&"child_launch"), "{names:?}");
    let refused = &answers[&3];
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    assert!(
        refused["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("mcp-server-unknown-tool: "),
        "{refused}"
    );
    drop(client_write);
    drop(lines);
    running.await.unwrap();
}
