//! The first time the real client meets the real server, as real processes: a door of `door-grpc` with a scripted
//! `DoorKeeper`, a home made by `WorkerHomes` with the real Claude adapter, and then the hook command and the MCP server run exactly
//! as that home's own files say (`ctxloom-hooks.json`, `ctxloom-mcp.json`), with the door's record named by `CTXLOOM_DOOR` as
//! the runner names it. Nothing here is the program's own idea of its words: it is what the adapter wrote.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use door_grpc::{open, DoorSetup, RunningDoor};
use engine_claude::Claude;
use file_system::Fs;
use futures::future::BoxFuture;
use serde_json::{json, Value};
use test_dir::TestDir;
use worker_host::{Places, WorkerHomes};
use worker_ports::{
    AskAnswer, CallId, DoorAddress, DoorError, DoorKeeper, Place, Role, RunId, StartOrder, Tool,
    ToolAnswer, WorkerAt, WorkerInfo, WorkerName,
};

const PROGRAM: &str = env!("CARGO_BIN_EXE_ctxloom-next");
/// What the scripted runner prints for a hook.
const HOOK_ANSWER: &str = r#"{"continue":true}"#;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

/// What the scripted runner was asked.
#[derive(Debug, Default)]
struct Asked {
    reports: Vec<(String, Vec<u8>)>,
    asks: Vec<(String, Vec<u8>)>,
    tools: Vec<Tool>,
}

#[derive(Default)]
struct Scripted {
    asked: Mutex<Asked>,
}

impl DoorKeeper for Scripted {
    fn report(
        &self,
        _call: CallId,
        event: String,
        input: Vec<u8>,
    ) -> BoxFuture<'_, Result<Vec<u8>, DoorError>> {
        self.asked.lock().unwrap().reports.push((event, input));
        Box::pin(async { Ok(HOOK_ANSWER.as_bytes().to_vec()) })
    }

    fn ask(
        &self,
        _call: CallId,
        tool: String,
        input: Vec<u8>,
        _options: Vec<String>,
    ) -> BoxFuture<'_, Result<AskAnswer, DoorError>> {
        self.asked.lock().unwrap().asks.push((tool, input.clone()));
        Box::pin(async move {
            Ok(AskAnswer::Allowed {
                input,
                option: "allow".into(),
            })
        })
    }

    fn tool(&self, _call: CallId, tool: Tool) -> BoxFuture<'_, Result<ToolAnswer, DoorError>> {
        self.asked.lock().unwrap().tools.push(tool.clone());
        Box::pin(async move {
            Ok(match tool {
                Tool::ListWorkers => ToolAnswer::Workers(vec![WorkerInfo {
                    name: WorkerName::from("quiet-silver-fern"),
                    role: "reviewer".into(),
                    orchestrator: "brave-otter".into(),
                    state: "working".into(),
                }]),
                Tool::StopChild { worker } => ToolAnswer::Refused {
                    why: format!("{worker} is not your child"),
                    what_to_do: "stop only your own children".into(),
                },
                other => panic!("no script for {other:?}"),
            })
        })
    }
}

/// A runner's door, a home made for a worker by the real adapter, and the file that names the door.
struct World {
    _dir: TestDir,
    keeper: Arc<Scripted>,
    door: Option<RunningDoor>,
    door_file: PathBuf,
    home: PathBuf,
}

async fn world(name: &str) -> World {
    world_at(name, WorkerAt::Terminal).await
}

async fn world_at(name: &str, at: WorkerAt) -> World {
    let dir = TestDir::new(name);
    let keeper = Arc::new(Scripted::default());
    let door = open(keeper.clone(), DoorSetup::new([7u8; 32], SystemTime::now()))
        .await
        .unwrap();
    let door_file = dir.path().join("door");
    door.write_record(fs().as_ref(), &door_file).unwrap();
    let places = Places::at(dir.path().join("data")).unwrap();
    let order = StartOrder {
        run: RunId::from("run-1"),
        worker: WorkerName::from("brave-otter"),
        role: Role {
            name: "dev".into(),
            program: "claude".into(),
            model: String::new(),
            effort: String::new(),
            settings: None,
            same_folder: false,
            place: Place::Host,
        },
        guidance: "be good".into(),
        resume: None,
        directory: dir.path().to_path_buf(),
        at,
        door: DoorAddress::new("https://127.0.0.1:1".to_string(), "unused"),
        goes_on: false,
        ask_wait: std::time::Duration::ZERO,
        trusted: true,
        started_empty: false,
        waits_out_limit: true,
        read: None,
    };
    let made = WorkerHomes::new(places, fs())
        .make(&Claude::calling(PROGRAM), &order, dir.path())
        .unwrap();
    World {
        _dir: dir,
        keeper,
        door: Some(door),
        door_file,
        home: made.home,
    }
}

impl World {
    fn json(&self, file: &str) -> Value {
        serde_json::from_str(&fs().read_to_string(&self.home.join(file)).unwrap()).unwrap()
    }

    /// The command that the home's hooks name for `event`, as its file says it: the program and its arguments.
    fn hook_command(&self, event: &str) -> Command {
        let hooks = self.json("ctxloom-hooks.json");
        let entry = &hooks["hooks"][event][0]["hooks"][0];
        assert_eq!(entry["type"], "command", "{entry}");
        self.command(entry)
    }

    /// The command that the home's MCP file names for ctxloom's tools.
    fn mcp_command(&self) -> Command {
        let mcp = self.json("ctxloom-mcp.json");
        self.command(&mcp["mcpServers"]["ctxloom"])
    }

    /// A command as a settings entry spells it, with the door named as the runner names it.
    fn command(&self, entry: &Value) -> Command {
        let mut command = Command::new(entry["command"].as_str().unwrap());
        for arg in entry["args"].as_array().unwrap() {
            command.arg(arg.as_str().unwrap());
        }
        command
            .env_clear()
            .env("CTXLOOM_DOOR", &self.door_file)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }
}

/// A child that is ended when this drops, also when the test fails.
struct Guard(Child);

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Runs a hook command with Claude's JSON on its input, to its end: its exit code, what it printed, what it warned.
fn run_hook(mut command: Command, input: &[u8]) -> (i32, String, String) {
    let mut child = command.spawn().unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

/// The home's hook commands, run as its file says with Claude's own JSON, pass the JSON to the runner as it came and print what
/// the runner answered, for the events the home registers.
#[tokio::test(flavor = "multi_thread")]
async fn a_hook_of_the_home_reaches_the_runner_and_prints_its_answer() {
    let world = world("agent-hook").await;
    for event in ["PreToolUse", "SessionStart", "Stop"] {
        let input = format!(r#"{{"hook_event_name":"{event}","session_id":"s-1"}}"#);
        let (code, out, err) = run_hook(world.hook_command(event), input.as_bytes());
        assert_eq!(
            (code, out.as_str(), err.as_str()),
            (0, HOOK_ANSWER, ""),
            "{event}"
        );
        let reports = world.keeper.asked.lock().unwrap().reports.clone();
        assert_eq!(
            reports.last().unwrap(),
            &(event.to_string(), input.into_bytes())
        );
    }
}

/// A runner that is gone does not break the agent: the hook prints nothing, says in words that it could not reach the runner,
/// and exits 0.
#[tokio::test(flavor = "multi_thread")]
async fn a_hook_with_the_runner_gone_prints_nothing_warns_in_words_and_exits_well() {
    let mut world = world("agent-hook-gone").await;
    world
        .door
        .take()
        .unwrap()
        .stop_within(std::time::Duration::ZERO)
        .await
        .unwrap();
    let (code, out, err) = run_hook(world.hook_command("PreToolUse"), b"{}");
    assert_eq!((code, out.as_str()), (0, ""));
    assert!(
        err.starts_with("the runner could not be reached after 2 tries"),
        "{err}"
    );
}

/// A hook that is not told of a door says so in words and exits well.
#[tokio::test(flavor = "multi_thread")]
async fn a_hook_started_with_no_door_says_so_in_words() {
    let world = world("agent-hook-nodoor").await;
    let mut command = world.hook_command("PreToolUse");
    command.env_remove("CTXLOOM_DOOR");
    let (code, out, err) = run_hook(command, b"{}");
    assert_eq!((code, out.as_str()), (0, ""));
    assert!(err.contains("CTXLOOM_DOOR is not set"), "{err}");
}

/// One line of the MCP protocol each way.
struct Mcp {
    child: Guard,
    stdin: Option<std::process::ChildStdin>,
    out: BufReader<std::process::ChildStdout>,
    next: u64,
}

impl Mcp {
    fn start(mut command: Command) -> Mcp {
        let mut child = command.spawn().unwrap();
        let stdin = child.stdin.take();
        let out = BufReader::new(child.stdout.take().unwrap());
        Mcp {
            child: Guard(child),
            stdin,
            out,
            next: 1,
        }
    }

    fn send(&mut self, message: &Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            assert!(
                self.out.read_line(&mut line).unwrap() > 0,
                "the server ended"
            );
            let message: Value = serde_json::from_str(&line).unwrap();
            if message["id"] == json!(id) {
                return message;
            }
        }
    }

    fn open(&mut self) -> Value {
        let reply = self.call(
            "initialize",
            json!({"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}),
        );
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        reply
    }

    fn tool(&mut self, name: &str, arguments: Value) -> Value {
        self.call("tools/call", json!({"name": name, "arguments": arguments}))
    }

    /// Closes its input, as Claude does when it ends, and waits for the server to end: its exit code.
    fn end(mut self) -> i32 {
        drop(self.stdin.take());
        self.child.0.wait().unwrap().code().unwrap()
    }
}

fn text_of(reply: &Value) -> String {
    reply["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("no text in {reply}"))
        .to_string()
}

/// The MCP server of the home, run as its file says, speaks the protocol over its streams, offers ctxloom's tools, and a call
/// goes through to the runner and back; the program ends with its input.
#[tokio::test(flavor = "multi_thread")]
async fn the_mcp_server_of_the_home_offers_the_tools_and_calls_the_runner() {
    let world = world("agent-mcp").await;
    let mut mcp = Mcp::start(world.mcp_command());
    let hello = mcp.open();
    assert_eq!(hello["result"]["serverInfo"]["name"], "ctxloom", "{hello}");

    let listed = mcp.call("tools/list", json!({}));
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, agent_tools::TOOL_NAMES);

    let workers = text_of(&mcp.tool("worker_list", json!({})));
    assert!(workers.contains("quiet-silver-fern"), "{workers}");
    assert_eq!(
        world.keeper.asked.lock().unwrap().tools,
        vec![Tool::ListWorkers]
    );

    // A refusal of the runner reaches the agent in the runner's words, with what to do.
    let refused = mcp.tool("child_stop", json!({"child": "quiet-silver-fern"}));
    let said = serde_json::to_string(&refused).unwrap();
    assert!(
        said.contains("quiet-silver-fern is not your child"),
        "{said}"
    );
    assert!(said.contains("stop only your own children"), "{said}");

    // The permission tool, which Claude is told to call for every permission it would ask.
    let allowed = mcp.tool(
        "approval_prompt",
        json!({"tool_use_id": "tu-1", "tool_name": "Bash", "input": {"command": "ls"}}),
    );
    assert!(
        serde_json::to_string(&allowed).unwrap().contains("allow"),
        "{allowed}"
    );
    assert_eq!(world.keeper.asked.lock().unwrap().asks.len(), 1);

    assert_eq!(mcp.end(), 0);
}

/// The home of a child that the daemon hosts names its MCP server with the flag of a hosted session; the server starts, answers
/// and ends with its input all the same.
#[tokio::test(flavor = "multi_thread")]
async fn the_mcp_server_of_a_hosted_childs_home_starts() {
    let world = world_at("agent-mcp-hosted", WorkerAt::Pipes).await;
    let mut mcp = Mcp::start(world.mcp_command());
    let hello = mcp.open();
    assert_eq!(hello["result"]["serverInfo"]["name"], "ctxloom", "{hello}");
    assert_eq!(mcp.end(), 0);
}

/// Every event the adapter registers is a command the program accepts, as the home's file spells it: the runner is told each
/// event by its own name.
#[tokio::test(flavor = "multi_thread")]
async fn every_hook_the_adapter_registers_is_a_command_the_program_runs() {
    let world = world("agent-hook-all").await;
    let hooks = world.json("ctxloom-hooks.json");
    let events: Vec<String> = hooks["hooks"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert!(events.len() > 10, "{events:?}");
    for event in &events {
        let (code, out, err) = run_hook(world.hook_command(event), b"{}");
        assert_eq!(
            (code, out.as_str(), err.as_str()),
            (0, HOOK_ANSWER, ""),
            "{event}"
        );
    }
    let told: Vec<String> = world
        .keeper
        .asked
        .lock()
        .unwrap()
        .reports
        .iter()
        .map(|(event, _)| event.clone())
        .collect();
    assert_eq!(told, events);
}
