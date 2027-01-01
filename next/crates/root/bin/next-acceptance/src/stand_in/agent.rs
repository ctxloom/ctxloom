//! The stand-in agent: what ctxloom sees of Claude Code, in both forms, driven by files of the test home.
//!
//! One loop owns all state and reads one channel, into which threads put what they hear: the lines of stdin (a person typing in a
//! terminal, or ctxloom writing stream-json), the messaging socket, the orders of the test, and the end of a command or a call.
//! Nothing sleeps: a thread blocks in a read, and an event wakes it.

use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;

use serde_json::{json, Value};

use super::dir::{AgentDir, Config};
use super::transcript::{Found, Holds, Transcript};
use super::Bell;
use super::{hooks, mcp, wire};

/// With this set to `1` a resumed program goes on with a turn that was cut, by itself; without it, it waits for a message.
const GO_ON_VARIABLE: &str = "CLAUDE_CODE_RESUME_INTERRUPTED_TURN";

/// The first argument of the program when it is the long-lived command that an agent started, not an agent.
pub const COMMAND_MODE: &str = "__command";

/// How the program was started: on pipes, as a child, or in a terminal, as a person's worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Pipes,
    Terminal,
}

/// One message as the agent took it.
#[derive(Clone, Debug)]
struct Msg {
    id: Option<String>,
    text: String,
    /// `later`, `next` or `now`, as claude places it in a turn that is running.
    priority: Option<String>,
}

enum Input {
    /// One line of stdin.
    Line(String),
    /// The end of stdin.
    Eof,
    Order(Value),
    Socket(Msg),
    /// A command the agent started has ended.
    CommandEnded {
        name: String,
    },
    /// The time named at a usage limit has come.
    LimitLifted,
    /// A minute has passed at the prompt since the prompt that this names (the number of prompts then) was blocked.
    IdleFor(u64),
}

struct Turn {
    ids: Vec<String>,
    written: String,
    /// The command a running tool waits for.
    tool: Option<String>,
    /// An urgent message came: the turn ends when the tool does.
    cut_after_tool: bool,
    /// Messages that join the turn when its tool ends.
    joined: Vec<Msg>,
    limit_waiting: bool,
}

struct Agent {
    dir: AgentDir,
    test_home: PathBuf,
    config: Config,
    form: Form,
    pid: u32,
    session: String,
    cwd: String,
    settings: Value,
    mcp_config: Value,
    prompt_tool: Option<String>,
    socket: Option<String>,
    tx: Sender<Input>,
    turn: Option<Turn>,
    queue: VecDeque<Msg>,
    refusing: Arc<AtomicBool>,
    stdin_closed: bool,
    screen_ask: Option<(String, Value)>,
    process_file: Option<PathBuf>,
    key_file: Option<PathBuf>,
    reply_seq: u64,
    started: std::time::Instant,
    transcript: Transcript,
    /// The text of the system prompt file that this process was started with: what a new conversation has (a clear, a compaction).
    prompt_file_text: Option<String>,
    /// Claude's stream says nothing, not even that it has started, until it is first written to: this agent's `init` and its
    /// `ready` are owed until the first line of its input (a terminal's, and a turn that it goes on with by itself, say them at once).
    hello_due: bool,
    /// The messages whose `init` was said with the first line that was written to it: the turn that they begin does not say it again.
    init_said: Vec<String>,
    /// Every message, by its id and text, that this process has taken, queued or joined: an id given again is a repeat (measured).
    had: Vec<(String, String)>,
    /// The prompts that this process has made a turn of, so that each has an id of its own (the hooks name it).
    prompts: u64,
    /// The id of the prompt of the turn that runs, or of the last turn.
    prompt_id: String,
}

/// Writes `text` as the whole of `path` at once: a reader sees the file as it was or as it is, never half written (the program's own
/// file for a process is read by whoever looks for what runs).
fn replace_file(path: &Path, text: &str) {
    // The temporary file is not in the directory that is looked at: whoever scans it for the program's process files (the leftover
    // scan) must not meet a `<pid>.tmp` and take it for a file it cannot tell (cause of `a_damaged_file_is_an_error_and_ends_nothing`
    // and `another_process_with_the_number_is_left_alone` failing once each in a whole run: the scan met the rewrite of the stand-in's).
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let beside = path.parent().and_then(Path::parent).map_or_else(
        || path.with_extension("tmp"),
        |up| up.join(format!("{name}.tmp")),
    );
    if std::fs::write(&beside, text).is_ok() {
        let _ = std::fs::rename(&beside, path);
    }
}

fn arg_after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn read_json(path: Option<&str>) -> Value {
    path.and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null)
}

/// The id by which the agent finds its folder: what ctxloom exports for the worker, or the test's own word; failing both, a worker
/// name of the test's `names` list that is in a path the program was given (its settings, its working folder, its home).
fn identity(
    env: &dyn Fn(&str) -> Option<String>,
    args: &[String],
    test_home: &Path,
    cwd: &str,
) -> String {
    for name in ["STAND_IN_ID", "CTXLOOM_WORKER", "CTXLOOM_SESSION"] {
        if let Some(value) = env(name).filter(|v| !v.is_empty()) {
            return value.rsplit('/').next().unwrap_or(&value).to_string();
        }
    }
    let names = std::fs::read_to_string(test_home.join("names")).unwrap_or_default();
    let known: Vec<&str> = names
        .lines()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .collect();
    let places = args.iter().map(String::as_str).chain(std::iter::once(cwd));
    for place in places {
        if let Some(found) = place.split('/').find(|part| known.contains(part)) {
            return found.to_string();
        }
    }
    "unnamed".to_string()
}

/// The environment as the record of a scenario keeps it: every name, and the value unless the name is that of a login or a key.
/// A login that a test made up, so named by `test-` at its beginning, is written down: a test compares it.
/// The record lies in a file and is printed when a scenario fails, and a real login may be in the environment of a test.
fn written_env(
    vars: impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
) -> serde_json::Map<String, Value> {
    const SECRET: [&str; 6] = ["TOKEN", "KEY", "SECRET", "PASSWORD", "CREDENTIAL", "AUTH"];
    vars.filter_map(|(name, value)| {
        let (name, value) = (name.into_string().ok()?, value.into_string().ok()?);
        let secret = SECRET.iter().any(|word| name.to_uppercase().contains(word));
        let value = if secret && !value.starts_with("test-") {
            "(set, not written down)".to_owned()
        } else {
            value
        };
        Some((name, Value::from(value)))
    })
    .collect()
}

/// The program's entry. `args` are the program's arguments, without its name.
pub fn main(args: Vec<String>, env: &dyn Fn(&str) -> Option<String>) -> i32 {
    if args.first().map(String::as_str) == Some(COMMAND_MODE) {
        return command(&args[1..]);
    }
    let Some(test_home) = env(worker_test_support::TEST_HOME_VARIABLE).map(PathBuf::from) else {
        eprintln!(
            "stand-in-agent: {} is not set",
            worker_test_support::TEST_HOME_VARIABLE
        );
        return 2;
    };
    if super::question::is_question(&args) {
        return super::question::main(&args, &test_home, env);
    }
    let cwd = env("PWD").unwrap_or_else(|| "/".into());
    let id = identity(env, &args, &test_home, &cwd);
    let dir = AgentDir::of(&test_home, &id);
    let _ = dir.create();
    let config = dir.config();
    let form = if arg_after(&args, "--input-format") == Some("stream-json") {
        Form::Pipes
    } else {
        Form::Terminal
    };
    let (tx, rx) = mpsc::channel();
    let pid = std::process::id();
    let session = arg_after(&args, "--session-id")
        .or_else(|| arg_after(&args, "--resume"))
        .map_or_else(
            || format!("00000000-0000-4000-8000-{pid:012}"),
            str::to_string,
        );
    let socket = arg_after(&args, "--messaging-socket-path").map(str::to_string);
    let real_cwd =
        std::env::current_dir().map_or_else(|_| cwd.clone(), |d| d.display().to_string());
    let transcript = Transcript::new(env("CLAUDE_CONFIG_DIR"), &real_cwd, &session);
    let mut agent = Agent {
        transcript,
        prompt_file_text: None,
        hello_due: false,
        init_said: Vec::new(),
        had: Vec::new(),
        prompts: 0,
        prompt_id: String::new(),
        dir,
        test_home,
        form,
        pid,
        session,
        cwd,
        settings: read_json(arg_after(&args, "--settings")),
        mcp_config: read_json(arg_after(&args, "--mcp-config")),
        prompt_tool: arg_after(&args, "--permission-prompt-tool").map(str::to_string),
        socket,
        tx,
        turn: None,
        queue: VecDeque::new(),
        refusing: Arc::new(AtomicBool::new(config.refuse)),
        stdin_closed: false,
        screen_ask: None,
        process_file: None,
        key_file: None,
        reply_seq: 0,
        started: std::time::Instant::now(),
        config,
    };
    agent.start(&args, env, rx)
}

impl Agent {
    /// The time of ctxloom's clock in the test home, in milliseconds: when a life of an agent began, as the scenarios measure waits.
    fn clock_millis(&self) -> Option<u128> {
        use worker_ports::Clock;
        worker_test_support::SharedClock::open(&self.test_home)
            .ok()
            .map(|c| c.now().since_epoch().as_millis())
    }

    fn event(&self, event: Value) {
        self.dir.event(self.pid, event);
    }

    /// One line on stdout: in stream-json what claude writes, in a terminal nothing (a person sees [`Agent::screen`]).
    fn emit(&self, line: &Value) {
        if self.form == Form::Pipes {
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{line}");
            let _ = out.flush();
        }
    }

    /// What a person sees on the terminal.
    fn screen(&self, text: &str) {
        if self.form == Form::Terminal {
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{text}");
            let _ = out.flush();
        }
    }

    fn start(
        &mut self,
        args: &[String],
        env: &dyn Fn(&str) -> Option<String>,
        rx: Receiver<Input>,
    ) -> i32 {
        for signal in self.config.ignore.clone() {
            ignore_signal(&signal);
        }
        let env_all = written_env(std::env::vars_os());
        self.event(
            json!({"ev":"start","form": if self.form == Form::Pipes {"pipes"} else {"terminal"},
                          "args": args, "env": env_all, "cwd": self.cwd, "session": self.session,
                          "settings": self.settings,
                          "home_settings": read_json(env("CLAUDE_CONFIG_DIR").map(|d| format!("{d}/settings.json")).as_deref()),
                          "at": self.clock_millis()}),
        );
        if let Some(code) = self.config.exits_at_start {
            self.event(json!({"ev":"exiting","code":code}));
            return code;
        }
        if let Some(file) = arg_after(args, "--append-system-prompt-file") {
            let text = std::fs::read_to_string(file).unwrap_or_default();
            self.event(json!({"ev":"guidance","text":text}));
            // A conversation that begins carries the prompt; one that is resumed keeps the one it began with.
            if arg_after(args, "--resume").is_none() {
                self.transcript.snapshot(&text);
            }
            self.prompt_file_text = Some(text);
        }
        // As Claude: a conversation that was never written to is not there to be resumed, and it says so and ends at once.
        if let (Some(id), Form::Pipes) = (arg_after(args, "--resume"), self.form) {
            if self.transcript.path().is_some_and(|p| !p.exists()) {
                eprintln!("No conversation found with session ID: {id}");
                self.event(json!({"ev":"no-conversation","session":id}));
                return 1;
            }
        }
        self.write_process_file(env, "idle");
        self.spawn_orders();
        self.spawn_inputs();
        if let Some(path) = self.transcript.path() {
            self.event(json!({"ev":"conversation-file","path":path}));
        }
        let source = if arg_after(args, "--resume").is_some() {
            "resume"
        } else {
            "startup"
        };
        let started = self.hook(
            "SessionStart",
            None,
            &json!({"source": source, "model": "claude-haiku-5-5"}),
        );
        self.given_by_hook(&started);
        let goes_on = env(GO_ON_VARIABLE).as_deref() == Some("1");
        let resumed = source == "resume" && self.form == Form::Pipes;
        // Told to go on with a last turn that is over, it says nothing (measured 6 of 6): no `init`, no `result`, until it is written to.
        // With a turn that was cut it goes on by itself, and the `init` is that turn's.
        let continues = resumed && goes_on && matches!(self.transcript.found(), Found::Cut { .. });
        self.hello_due = !self.config.silent && self.form == Form::Pipes && !continues;
        if !self.config.silent && !self.hello_due && !continues {
            self.hello(&[]);
        }
        if resumed {
            self.find_cut_turn(goes_on);
        }
        let code = self.run(&rx);
        self.finish();
        code
    }

    fn run(&mut self, rx: &Receiver<Input>) -> i32 {
        loop {
            if self.stdin_closed
                && self.turn.is_none()
                && self.queue.is_empty()
                && !self.config.lingers
            {
                self.event(json!({"ev":"exiting","code":0,"why":"input ended"}));
                let _ = self.hook("SessionEnd", None, &json!({"reason":"prompt_input_exit"}));
                return 0;
            }
            let Ok(input) = rx.recv() else { return 0 };
            if let Some(code) = self.handle(input) {
                return code;
            }
        }
    }

    fn handle(&mut self, input: Input) -> Option<i32> {
        match input {
            Input::Line(line) => self.line(&line),
            Input::Eof => {
                self.stdin_closed = true;
                None
            }
            Input::Order(order) => self.order(&order),
            Input::Socket(msg) => {
                self.message(msg);
                None
            }
            Input::CommandEnded { name } => {
                self.command_ended(&name);
                None
            }
            // Only if no prompt has come since and no turn runs: it is the program's word about the prompt that it has waited at.
            Input::IdleFor(prompts) => {
                if prompts == self.prompts && self.turn.is_none() {
                    self.idle_prompt();
                }
                None
            }
            Input::LimitLifted => {
                self.event(json!({"ev":"limit-lifted"}));
                if self.turn.as_ref().is_some_and(|t| t.limit_waiting) {
                    self.end_turn(Ending::Done);
                }
                None
            }
        }
    }

    // --- what comes in -------------------------------------------------------------------------------------------

    /// Says that the agent has started, once, if it has not; `takes` are the messages of the turn that this begins.
    fn hello(&mut self, takes: &[String]) {
        self.hello_due = false;
        self.emit(&wire::init(&self.session, &self.cwd, takes));
        self.init_said = takes.to_vec();
        self.screen("stand-in agent ready");
        self.event(json!({"ev":"ready"}));
    }

    fn line(&mut self, line: &str) -> Option<i32> {
        if self.form == Form::Terminal {
            return self.typed(line.trim());
        }
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return None;
        };

        match value.get("type").and_then(Value::as_str) {
            Some("control_request") => {
                let id = value
                    .get("request_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.interrupt(&id);
            }
            Some("user") => {
                let content = &value["message"]["content"];
                let text = content
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| content.to_string());
                if text == "/clear" {
                    if self.hello_due {
                        self.hello(&[]);
                    }
                    self.clear();
                } else {
                    self.message(Msg {
                        id: value
                            .get("uuid")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        text,
                        priority: value
                            .get("priority")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                    });
                }
            }
            _ => {}
        }
        None
    }

    /// A line typed in the terminal.
    fn typed(&mut self, line: &str) -> Option<i32> {
        if let Some((tool, input)) = self.screen_ask.take() {
            let allowed = matches!(line, "y" | "Y" | "yes");
            self.event(json!({"ev":"screen-ask-answered","tool":tool,"allowed":allowed}));
            if allowed {
                self.event(json!({"ev":"tool-ran","tool":tool,"input":input}));
            }
            return None;
        }
        match line {
            "" => {}
            "/clear" => self.clear(),
            "/exit" => {
                self.event(json!({"ev":"exiting","code":0,"why":"typed /exit"}));
                let _ = self.hook("SessionEnd", None, &json!({"reason":"prompt_input_exit"}));
                return Some(0);
            }
            text => self.message(Msg {
                id: None,
                text: text.to_string(),
                priority: None,
            }),
        }
        None
    }

    /// A message arrives, by stdin, the socket or the keyboard.
    fn message(&mut self, msg: Msg) {
        self.event(json!({"ev":"received","text":msg.text,"id":msg.id,"priority":msg.priority}));
        if self.refusing.load(Ordering::SeqCst) {
            self.event(json!({"ev":"refused","text":msg.text,"id":msg.id}));
            if let Some(id) = &msg.id {
                self.emit(&wire::refused(id));
            }
            return;
        }
        if self.repeated(&msg) {
            return;
        }
        // The first line that wakes the program is answered with its `init`, naming the message; a repeat wakes nothing.
        if self.hello_due {
            self.hello(&msg.id.iter().cloned().collect::<Vec<_>>());
        }
        if let Some(id) = &msg.id {
            self.had.push((id.clone(), msg.text.clone()));
        }
        let Some(turn) = &mut self.turn else {
            self.begin_turn(vec![msg]);
            return;
        };
        match msg.priority.as_deref() {
            Some("next") => {
                if turn.tool.is_some() {
                    turn.joined.push(msg);
                } else {
                    self.join(msg);
                }
            }
            Some("now") => {
                if turn.tool.is_some() {
                    turn.cut_after_tool = true;
                    self.queue.push_front(msg);
                } else {
                    // Between tools there is no point to wait for: the turn ends here, and the message is the next.
                    self.queue.push_front(msg);
                    self.end_turn(Ending::Done);
                }
            }
            _ => self.queue.push_back(msg),
        }
    }

    /// An id that the agent has, given again (measured, 2.1.358). It makes no turn. The same text comes back as a bare echo, with no `init`
    /// (17 of 17), also while the first is queued or running and after a restart; another text under the id is dropped without a
    /// word. An id that the conversation holds, unanswered, and that the program did not go on with, is swallowed without a word: not
    /// even an echo (2 of 2).
    fn repeated(&mut self, msg: &Msg) -> bool {
        let Some(id) = &msg.id else { return false };
        if let Some((_, text)) = self.had.iter().find(|(had, _)| had == id) {
            if *text == msg.text {
                self.emit(&wire::echo(&self.session, Some(id), &msg.text));
                self.event(json!({"ev":"echoed-again","id":id}));
            } else {
                self.event(json!({"ev":"dropped","id":id}));
            }
            return true;
        }
        match self.transcript.holds(id) {
            Holds::No => false,
            Holds::Answered => {
                self.emit(&wire::echo(&self.session, Some(id), &msg.text));
                self.event(json!({"ev":"echoed-again","id":id}));
                true
            }
            Holds::Unanswered => {
                self.event(json!({"ev":"swallowed","id":id}));
                true
            }
        }
    }

    fn join(&mut self, msg: Msg) {
        self.transcript.joined(msg.id.as_deref(), &msg.text);
        self.emit(&wire::echo(&self.session, msg.id.as_deref(), &msg.text));
        self.event(json!({"ev":"joined","text":msg.text,"id":msg.id}));
        if let Some(turn) = &mut self.turn {
            turn.ids.extend(msg.id);
        }
    }

    // --- a turn --------------------------------------------------------------------------------------------------

    fn begin_turn(&mut self, msgs: Vec<Msg>) {
        // A hook that blocks the prompt (exit status 2) ends it before it is submitted (measured, Claude Code, Haiku): no echo, nothing in
        // the conversation, no model turn; only a `result` that is no error and names none of the messages, with what the hook said.
        self.prompts += 1;
        self.prompt_id = format!("{:08x}-0000-4000-8000-{:012}", self.pid, self.prompts);
        let answers: Vec<hooks::HookAnswer> = msgs
            .iter()
            .map(|msg| self.hook("UserPromptSubmit", None, &json!({"prompt": msg.text})))
            .collect();
        if self.config.blocks_prompts || answers.iter().any(|a| a.status == Some(2)) {
            self.event(json!({"ev":"prompt-blocked","texts":msgs.iter().map(|m| m.text.as_str()).collect::<Vec<_>>()}));
            self.emit(&wire::result_success(
                &self.session,
                "UserPromptSubmit operation blocked by hook:\nblocked by a hook",
                &[],
            ));
            self.idle_after_a_minute();
            return;
        }
        let ids: Vec<String> = msgs.iter().filter_map(|m| m.id.clone()).collect();
        let texts: Vec<&str> = msgs.iter().map(|m| m.text.as_str()).collect();
        // Every turn begins with an `init` that names what it takes; the first said it with the line that woke the program.
        if self.form == Form::Pipes && std::mem::take(&mut self.init_said) != ids {
            self.emit(&wire::init(&self.session, &self.cwd, &ids));
        }
        self.turn = Some(Turn {
            ids,
            written: String::new(),
            tool: None,
            cut_after_tool: false,
            joined: Vec::new(),
            limit_waiting: false,
        });
        // The conversation has the turn's messages before the turn is told: whoever waits for the telling and then kills the agent
        // leaves a cut turn, never an empty one.
        for msg in &msgs {
            self.transcript.took(msg.id.as_deref(), &msg.text);
        }
        self.event(json!({"ev":"turn-begun","texts":texts,"session":self.session}));
        self.update_process_file("busy");
        for (msg, answer) in msgs.iter().zip(&answers) {
            self.emit(&wire::echo(&self.session, msg.id.as_deref(), &msg.text));
            self.given_by_hook(answer);
        }
        self.go_on_with_turn(msgs.last().map(|m| m.text.as_str()));
    }

    /// What a turn does once it has begun: reach a limit, crash, be held, or answer.
    fn go_on_with_turn(&mut self, last: Option<&str>) {
        if self.config.limited {
            self.limit(self.config.limit_resets_at);
            return;
        }
        if self.config.crashes_in_turn {
            self.event(json!({"ev":"exiting","code":1,"why":"crash in turn"}));
            self.finish();
            std::process::exit(1);
        }
        if !self.config.held {
            let said = last.map_or_else(String::new, |text| self.config.answer_to(text));
            self.write_text(&said);
            self.end_turn(Ending::Done);
        }
    }

    /// A resumed agent that finds the turn it was in cut: it goes on with it, without a prompt and without an echo, when its launch
    /// says so (`go_on`), and ends it with a result that names no message. Otherwise it says that it waits.
    fn find_cut_turn(&mut self, go_on: bool) {
        let Found::Cut { texts, ids } = self.transcript.found() else {
            return;
        };
        if !go_on {
            self.event(json!({"ev":"cut-turn-left","texts":texts}));
            return;
        }
        // As the real program does (measured): the `init` and the result of the turn it took up name the messages that were cut with it.
        if !self.config.silent {
            self.hello(&ids);
        }
        self.prompts += 1;
        self.prompt_id = format!("{:08x}-0000-4000-8000-{:012}", self.pid, self.prompts);
        for (id, text) in ids.iter().zip(&texts) {
            self.had.push((id.clone(), text.clone()));
        }
        self.turn = Some(Turn {
            ids,
            written: String::new(),
            tool: None,
            cut_after_tool: false,
            joined: Vec::new(),
            limit_waiting: false,
        });
        self.event(json!({"ev":"turn-continued","texts":texts}));
        self.update_process_file("busy");
        self.go_on_with_turn(texts.last().map(String::as_str));
    }

    fn write_text(&mut self, text: &str) {
        self.emit(&wire::text_delta(&self.session, text));
        self.screen(text);
        self.event(json!({"ev":"wrote","text":text}));
        if let Some(turn) = &mut self.turn {
            turn.written.push_str(text);
        }
    }

    fn end_turn(&mut self, how: Ending) {
        let Some(turn) = self.turn.take() else { return };
        match how {
            Ending::Done => {
                self.transcript.ended_turn(&turn.written);
                self.emit(&wire::result_success(
                    &self.session,
                    &turn.written,
                    &turn.ids,
                ));
                self.event(json!({"ev":"turn-ended","text":turn.written,"how":"done"}));
                let _ = self.hook(
                    "Stop",
                    None,
                    &json!({"stop_hook_active":false,"last_assistant_message":turn.written}),
                );
            }
            Ending::Failed(status) => {
                let text = match status {
                    429 => format!("API Error: {status} usage limit reached"),
                    _ => format!("API Error: {status} the provider failed"),
                };
                self.emit(&wire::result_failure(&self.session, status, &text));
                self.event(
                    json!({"ev":"turn-ended","text":turn.written,"how":"failed","status":status}),
                );
                // A terminal is told by the hook, with the kind of the error (a usage limit is `rate_limit`).
                let kind = if status == 429 {
                    "rate_limit"
                } else {
                    "server_error"
                };
                let _ = self.hook(
                    "StopFailure",
                    None,
                    &json!({"error":kind,"error_details":text}),
                );
            }
            Ending::Interrupted { in_tool } => {
                self.transcript.interrupted();
                for line in wire::interrupted(&self.session, in_tool) {
                    self.emit(&line);
                }
                self.event(json!({"ev":"turn-ended","text":turn.written,"how":"interrupted"}));
            }
            Ending::Quiet => {
                self.transcript.ended_turn(&turn.written);
                self.event(json!({"ev":"turn-ended","text":turn.written,"how":"done"}));
            }
            Ending::Escaped => {
                self.transcript.interrupted();
                self.event(json!({"ev":"turn-ended","text":turn.written,"how":"interrupted"}));
                let _ = self.hook("Interrupt", None, &json!({}));
            }
        }
        self.update_process_file("idle");
        if !self.queue.is_empty() {
            let next = self.queue.pop_front().into_iter().collect();
            self.begin_turn(next);
        }
    }

    fn interrupt(&mut self, request_id: &str) {
        self.event(json!({"ev":"interrupt-asked"}));
        if self.config.deaf {
            self.event(json!({"ev":"interrupt-ignored"}));
            return;
        }
        self.emit(&wire::interrupt_answered(request_id));
        let in_tool = self.turn.as_ref().and_then(|t| t.tool.clone());
        if let Some(name) = &in_tool {
            self.kill_command(name);
        }
        if self.turn.is_some() {
            self.end_turn(Ending::Interrupted {
                in_tool: in_tool.is_some(),
            });
        }
    }

    /// `/clear`, as recorded: the old conversation is over, and a new one begins empty.
    fn clear(&mut self) {
        // What waits in the program's queue survives a clear, and begins a turn in the new conversation (measured 3 of 3).
        let queued = std::mem::take(&mut self.queue);
        if self.turn.is_some() {
            self.end_turn(Ending::Interrupted { in_tool: false });
        }
        let old = self.session.clone();
        self.reply_seq += 1;
        self.session = format!(
            "00000000-0000-4000-8000-{:012}",
            u64::from(self.pid) + 1000 * self.reply_seq
        );
        self.transcript.begin_session(&self.session);
        if let Some(text) = &self.prompt_file_text {
            self.transcript.snapshot(text);
        }
        for line in wire::cleared(&old, &self.session, &self.cwd) {
            self.emit(&line);
        }
        self.screen("conversation cleared");
        self.event(json!({"ev":"cleared","session":self.session}));
        let _ = self.hook("SessionEnd", None, &json!({"reason":"clear"}));
        let started = self.hook("SessionStart", None, &json!({"source":"clear"}));
        self.given_by_hook(&started);
        self.queue = queued;
        if self.turn.is_none() {
            if let Some(next) = self.queue.pop_front() {
                self.begin_turn(vec![next]);
            }
        }
    }

    // --- hooks, tools, commands ----------------------------------------------------------------------------------

    fn hook(&self, event: &str, tool: Option<&str>, own: &Value) -> hooks::HookAnswer {
        if !self.config.hooks {
            return hooks::HookAnswer::default();
        }
        let payload = hooks::payload(&self.session, &self.prompt_id, event, own);
        let answer = hooks::call(&self.settings, event, tool, &payload);
        if answer.ran {
            self.event(
                json!({"ev":"hook","event":event,"stdout":answer.stdout,"status":answer.status,
                       "prompt_id":payload.get("prompt_id")}),
            );
        }
        answer
    }

    /// The program compacts its conversation.
    fn compact(&mut self) {
        let _ = self.hook("PreCompact", None, &json!({"trigger":"manual"}));
        // What hooks gave is gone, and the system prompt stays with the text it had: a new snapshot stands after the boundary.
        self.transcript.compacted();
        if let Some(text) = &self.prompt_file_text {
            self.transcript.snapshot(text);
        }
        self.event(json!({"ev":"compacted"}));
        let started = self.hook("SessionStart", None, &json!({"source":"compact"}));
        self.given_by_hook(&started);
        let _ = self.hook("PostCompact", None, &json!({"trigger":"manual"}));
    }

    /// A hook that a test orders, as Claude calls it. It is done, and what it gave is in the conversation, when `hooked` is said.
    fn ordered_hook(&self, order: &Value) {
        let event = order.get("event").and_then(Value::as_str).unwrap_or("Stop");
        let answer = self.hook(event, None, order.get("payload").unwrap_or(&Value::Null));
        self.given_by_hook(&answer);
        self.event(json!({"ev":"hooked","event":event}));
    }

    fn given_by_hook(&self, answer: &hooks::HookAnswer) {
        if let Some(text) = hooks::added_context(answer) {
            self.transcript.hook_gave(&text);
            self.event(json!({"ev":"given","by":"hook","text":text}));
        }
    }

    fn command_env(&self) -> Vec<(String, String)> {
        self.socket
            .iter()
            .map(|s| ("CLAUDE_CODE_MESSAGING_SOCKET".to_string(), s.clone()))
            .collect()
    }

    /// Starts a command that lives on until the test lets it finish, in the agent's own process group. A command whose turn waits
    /// for it is a tool.
    fn start_command(&mut self, name: &str, tool: bool) {
        let release = self.dir.release_path(name);
        let _ = std::fs::remove_file(&release);
        if make_fifo(&release).is_err() {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let mut ignore_term = false;
        ignore_term |= self.config.ignore.iter().any(|s| s == "TERM");
        let child = Command::new(exe)
            .arg(COMMAND_MODE)
            .arg(&release)
            .arg(if ignore_term { "ignore-term" } else { "" })
            .envs(self.command_env())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = child else { return };
        // The command says that it listens on its pipe, so a release written after this event is never lost.
        if let Some(mut out) = child.stdout.take() {
            let mut ready = [0u8; 1];
            let _ = std::io::Read::read_exact(&mut out, &mut ready);
        }
        let pid = child.id();
        let _ = std::fs::write(self.dir.pid_path(name), pid.to_string());
        self.event(json!({"ev":"command-started","name":name,"command_pid":pid,"tool":tool}));
        if tool {
            self.transcript.called_a_tool();
            if let Some(turn) = &mut self.turn {
                turn.tool = Some(name.to_string());
            }
            let _ = self.hook(
                "PreToolUse",
                Some("Bash"),
                &json!({"tool_name":"Bash","tool_input":{"command":name}}),
            );
        }
        self.reap(name, child);
    }

    fn reap(&self, name: &str, mut child: Child) {
        let tx = self.tx.clone();
        let name = name.to_string();
        thread::spawn(move || {
            let _ = child.wait();
            let _ = tx.send(Input::CommandEnded { name });
        });
    }

    /// Writes `byte` to the pipe of every command the agent started.
    fn tell_commands(&self, byte: u8) {
        let Ok(entries) = std::fs::read_dir(self.dir.root().join("commands")) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "release") {
                if let Ok(mut file) = std::fs::OpenOptions::new()
                    .write(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(&path)
                {
                    let _ = file.write_all(&[byte]);
                }
            }
        }
    }

    fn command_pid(&self, name: &str) -> Option<i32> {
        std::fs::read_to_string(self.dir.pid_path(name))
            .ok()?
            .trim()
            .parse()
            .ok()
    }

    fn kill_command(&self, name: &str) {
        if let Some(pid) = self.command_pid(name) {
            // SAFETY: a plain signal to a process this agent started.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
    }

    fn command_ended(&mut self, name: &str) {
        self.event(json!({"ev":"command-ended","name":name}));
        let Some(turn) = &mut self.turn else { return };
        if turn.tool.as_deref() != Some(name) {
            return;
        }
        turn.tool = None;
        let joined = std::mem::take(&mut turn.joined);
        let cut = turn.cut_after_tool;
        let answer = self.hook(
            "PostToolUse",
            Some("Bash"),
            &json!({"tool_name":"Bash","tool_response":"done"}),
        );
        self.given_by_hook(&answer);
        for msg in joined {
            self.join(msg);
        }
        if cut {
            self.end_turn(Ending::Done);
        }
    }

    // --- what the test tells it ----------------------------------------------------------------------------------

    /// A thread that hands the loop each order as it is written: it listens on a bell first, then reads, so an order written in
    /// between is not missed.
    fn spawn_orders(&self) {
        let (dir, tx) = (self.dir.clone(), self.tx.clone());
        let Ok(bell) = Bell::create(&dir.agent_bells()) else {
            return;
        };
        thread::spawn(move || loop {
            let (orders, cursor) = dir.orders_after_cursor();
            let _ = dir.taken(cursor);
            for order in orders {
                if tx.send(Input::Order(order)).is_err() {
                    return;
                }
            }
            if bell.wait().is_err() {
                return;
            }
        });
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one arm to an order of the test, each a call"
    )]
    fn order(&mut self, order: &Value) -> Option<i32> {
        let op = order.get("op").and_then(Value::as_str).unwrap_or("");
        let text = order.get("text").and_then(Value::as_str).unwrap_or("");
        let name = order
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("command");
        match op {
            "write" => self.write_text(text),
            "end" => self.end_turn(Ending::Done),
            "command" => self.start_command(
                name,
                order.get("tool").and_then(Value::as_bool).unwrap_or(false),
            ),
            "tool" => self.tool(order),
            "hook" => self.ordered_hook(order),
            "mcp" => self.mcp_call(order),
            "file" => self.write_file(name, text),
            "connect" => self.connect(order),
            "commit" => self.commit(text),
            "shell" => self.shell(text),
            "alloc" => Self::alloc(order),
            "ask" => self.ask(order),
            "ask_on_screen" => {
                let tool = order
                    .get("tool")
                    .and_then(Value::as_str)
                    .unwrap_or("Bash")
                    .to_string();
                let input = order.get("input").cloned().unwrap_or(Value::Null);
                self.screen(&format!("Do you want to allow {tool}: {input}? [y/n]"));
                self.event(json!({"ev":"screen-ask","tool":tool,"input":input}));
                self.screen_ask = Some((tool, input));
            }
            "refuse" => {
                let on = order.get("on").and_then(Value::as_bool).unwrap_or(true);
                self.refusing.store(on, Ordering::SeqCst);
                self.event(json!({"ev":"refusing","on":on}));
            }
            "block" => {
                self.config.blocks_prompts =
                    order.get("on").and_then(Value::as_bool).unwrap_or(true);
            }
            "hold" => {
                self.config.held = order.get("on").and_then(Value::as_bool).unwrap_or(true);
                // Orders are taken by a thread of their own: whoever orders this and then acts waits for this word.
                self.event(json!({"ev":"holding","on":self.config.held}));
            }
            "deaf" => self.config.deaf = order.get("on").and_then(Value::as_bool).unwrap_or(true),
            "ignore" => {
                for signal in order
                    .get("signals")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    ignore_signal(signal);
                    if order
                        .get("commands")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                    {
                        self.tell_commands(if signal == "HUP" { b'h' } else { b't' });
                    }
                }
            }
            "linger" => {
                self.config.lingers = order.get("on").and_then(Value::as_bool).unwrap_or(true)
            }
            // The provider fails the turn (an error that is no usage limit).
            "fail" => self.fail(order),
            "limit" => self.limit(order.get("resets_at").and_then(Value::as_u64)),
            "limited" => {
                self.config.limited = order.get("on").and_then(Value::as_bool).unwrap_or(true);
                self.config.limit_resets_at = order.get("resets_at").and_then(Value::as_u64);
            }
            "compact" => self.compact(),
            "esc" => self.esc(),
            "end-quietly" => self.end_turn(Ending::Quiet),
            "end-and-die" => self.end_and_die(),
            "idle" => self.idle_prompt(),
            "exit" => {
                let code = order
                    .get("code")
                    .and_then(Value::as_i64)
                    .and_then(|c| i32::try_from(c).ok())
                    .unwrap_or(0);
                self.event(json!({"ev":"exiting","code":code,"why":"ordered"}));
                let _ = self.hook("SessionEnd", None, &json!({"reason":"other"}));
                self.finish();
                std::process::exit(code);
            }
            "signal" => {
                self.event(json!({"ev":"signalling-itself","signal":text}));
                signal_self(
                    order
                        .get("signal")
                        .and_then(Value::as_str)
                        .unwrap_or("KILL"),
                );
            }
            other => self.event(json!({"ev":"order-not-understood","op":other})),
        }
        None
    }

    /// The turn ends and the program dies before it takes up what waits in its queue, which dies with it (measured).
    fn end_and_die(&mut self) {
        self.queue.clear();
        self.end_turn(Ending::Done);
        self.event(json!({"ev":"exiting","code":1,"why":"ordered after a turn"}));
        self.finish();
        std::process::exit(1);
    }

    /// Esc at a terminal: the turn that runs is ended, its tool's command killed.
    fn esc(&mut self) {
        let Some(turn) = &self.turn else { return };
        if let Some(name) = turn.tool.clone() {
            self.kill_command(&name);
        }
        self.end_turn(Ending::Escaped);
    }

    /// Left at its prompt by a blocked one, the program says after about a minute that it has waited for input (measured). The minute is the
    /// shared clock's, in the test home: the test moves it, and none is waited for. Nowhere but in a test home, nothing is said.
    fn idle_after_a_minute(&self) {
        use worker_ports::Clock as _;
        let Ok(clock) = worker_test_support::SharedClock::open(&self.test_home) else {
            return;
        };
        let (tx, prompts) = (self.tx.clone(), self.prompts);
        let to = clock.now().checked_add(std::time::Duration::from_secs(60));
        thread::spawn(move || {
            if let Some(to) = to {
                futures::executor::block_on(clock.sleep_until(to));
                let _ = tx.send(Input::IdleFor(prompts));
            }
        });
    }

    /// The program's own word, after about a minute at its prompt, that it has waited for input (the test orders it: no minute is
    /// waited for).
    fn idle_prompt(&self) {
        let _ = self.hook(
            "Notification",
            None,
            &json!({"notification_type":"idle_prompt","message":"Claude is waiting for your input"}),
        );
    }

    fn tool(&mut self, order: &Value) {
        let tool = order.get("tool").and_then(Value::as_str).unwrap_or("Bash");
        let input = order.get("input").cloned().unwrap_or(Value::Null);
        let before = self.hook(
            "PreToolUse",
            Some(tool),
            &json!({"tool_name":tool,"tool_input":input}),
        );
        if before.status == Some(2) {
            self.event(json!({"ev":"tool-blocked","tool":tool,"input":input}));
            return;
        }
        self.event(json!({"ev":"tool-ran","tool":tool,"input":input}));
        let answer = self.hook(
            "PostToolUse",
            Some(tool),
            &json!({"tool_name":tool,"tool_input":input,"tool_response":"ok"}),
        );
        self.given_by_hook(&answer);
    }

    fn mcp_server(&self, name: &str) -> Option<mcp::Entry> {
        mcp::entry(&self.mcp_config, name)
    }

    /// A call to a tool of the MCP server the program was given. The answer is an event.
    /// The agent writes a file in the folder it works in.
    /// Adds everything in its directory and commits it with `message`, as an agent that is told to commit does, with the git and the
    /// environment that it has.
    fn commit(&self, message: &str) {
        let git = |args: &[&str]| {
            Command::new("git")
                .args(args)
                .current_dir(&self.cwd)
                .stdin(Stdio::null())
                .output()
                .map_or_else(
                    |e| (false, e.to_string()),
                    |out| {
                        (
                            out.status.success(),
                            String::from_utf8_lossy(&out.stderr).trim().to_string(),
                        )
                    },
                )
        };
        let (ok, said) = match git(&["add", "-A"]) {
            (true, _) => git(&["commit", "-q", "-m", message]),
            failed => failed,
        };
        self.event(json!({"ev":"committed","ok":ok,"said":said}));
    }

    /// Runs `script` with `sh -c` where the agent is and says whether it succeeded, and what it said: a test plants what an agent could
    /// plant in its box with it (harmless commands, in directories of the test).
    fn shell(&self, script: &str) {
        let out = Command::new("sh")
            .args(["-c", script])
            .current_dir(&self.cwd)
            .stdin(Stdio::null())
            .output();
        let (ok, said) = out.map_or_else(
            |e| (false, e.to_string()),
            |out| {
                (
                    out.status.success(),
                    String::from_utf8_lossy(&out.stderr).trim().to_string(),
                )
            },
        );
        self.event(json!({"ev":"shelled","ok":ok,"said":said}));
    }

    /// Takes `mb` megabytes of memory and touches every page, and keeps them: a test that a container's limit on memory ends the agent
    /// itself has the agent be the program that wants more.
    fn alloc(order: &Value) {
        let mb = order.get("mb").and_then(Value::as_u64).unwrap_or(0);
        let mut taken: Vec<u8> = Vec::new();
        for _ in 0..mb {
            taken.extend(std::iter::repeat_n(1u8, 1 << 20));
        }
        std::hint::black_box(&taken);
        std::mem::forget(taken);
    }

    /// Tries a connection from where the agent is: `addr` is `host:port`, or `proxy` for the proxy that the environment names. It says
    /// whether it was made, and reads and sends nothing.
    fn connect(&self, order: &Value) {
        use std::net::ToSocketAddrs as _;
        let addr = order.get("addr").and_then(Value::as_str).unwrap_or("");
        let named = match addr {
            "proxy" => std::env::var("HTTPS_PROXY")
                .ok()
                .map(|url| {
                    url.trim_start_matches("http://")
                        .trim_end_matches('/')
                        .to_owned()
                })
                .unwrap_or_default(),
            other => other.to_owned(),
        };
        let reached = named
            .to_socket_addrs()
            .ok()
            .and_then(|mut all| all.next())
            .is_some_and(|to| {
                std::net::TcpStream::connect_timeout(&to, std::time::Duration::from_secs(3)).is_ok()
            });
        self.event(json!({"ev":"connected","addr":named,"label":order.get("label").cloned().unwrap_or(Value::Null),"ok":reached}));
    }

    fn write_file(&self, name: &str, text: &str) {
        let result = std::fs::write(Path::new(&self.cwd).join(name), text);
        self.event(json!({"ev":"file-written","name":name,"cwd":self.cwd,"ok":result.is_ok()}));
    }

    fn mcp_call(&self, order: &Value) {
        let server = order
            .get("server")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let tool = order
            .get("tool")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let args = order.get("args").cloned().unwrap_or_else(|| json!({}));
        let label = order.get("label").cloned().unwrap_or(Value::Null);
        let Some((command, argv, env)) = self.mcp_server(&server) else {
            self.event(json!({"ev":"mcp-answered","label":label,"tool":tool,"error":"no such server was given"}));
            return;
        };
        let (dir, pid) = (self.dir.clone(), self.pid);
        thread::spawn(move || {
            let answered =
                mcp::McpClient::start(&command, &argv, &env).and_then(|mut c| c.call(&tool, &args));
            let event = match answered {
                Ok(t) => {
                    json!({"ev":"mcp-answered","label":label,"tool":tool,"text":t.text,"is_error":t.is_error})
                }
                Err(e) => json!({"ev":"mcp-answered","label":label,"tool":tool,"error":e}),
            };
            dir.event(pid, event);
        });
    }

    /// A request for a permission, through the program's permission prompt tool, as claude makes it. The call waits for a person.
    fn ask(&self, order: &Value) {
        let tool = order
            .get("tool")
            .and_then(Value::as_str)
            .unwrap_or("Bash")
            .to_string();
        let input = order.get("input").cloned().unwrap_or(Value::Null);
        let Some(prompt) = self.prompt_tool.clone() else {
            self.event(json!({"ev":"ask-answered","error":"no permission prompt tool was given"}));
            return;
        };
        // `mcp__<server>__<tool>`.
        let rest = prompt.strip_prefix("mcp__").unwrap_or(&prompt);
        let (server, prompt_tool) = rest.split_once("__").unwrap_or(("", rest));
        let Some((command, argv, env)) = self.mcp_server(server) else {
            self.event(json!({"ev":"ask-answered","error":"no such server was given"}));
            return;
        };
        let (server, prompt_tool) = (server.to_string(), prompt_tool.to_string());
        let (dir, pid) = (self.dir.clone(), self.pid);
        // Claude makes an id for each call of a tool: an ask made again is another call, with another id.
        static CALLS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let arguments =
            json!({"tool_name":tool,"input":input,"tool_use_id":format!("toolu_{pid}_{call}")});
        self.event(json!({"ev":"asking","tool":tool,"input":input,"server":server}));
        thread::spawn(move || {
            let answered = mcp::McpClient::start(&command, &argv, &env)
                .and_then(|mut c| c.call(&prompt_tool, &arguments));
            match answered {
                Ok(t) => {
                    let parsed: Value = serde_json::from_str(&t.text).unwrap_or(Value::Null);
                    let behavior = parsed
                        .get("behavior")
                        .and_then(Value::as_str)
                        .unwrap_or("deny");
                    dir.event(pid, json!({"ev":"ask-answered","behavior":behavior,"answer":parsed,"text":t.text}));
                    if behavior == "allow" {
                        dir.event(pid, json!({"ev":"tool-ran","tool":tool,"input":input}));
                    } else {
                        dir.event(
                            pid,
                            json!({"ev":"tool-denied","tool":tool,"input":input,
                            "told":parsed.get("message").cloned().unwrap_or(Value::Null)}),
                        );
                    }
                }
                Err(e) => dir.event(pid, json!({"ev":"ask-answered","error":e})),
            }
        });
    }

    /// The provider fails the turn with the status the order names (500 where it names none): an error that is no usage limit.
    fn fail(&mut self, order: &Value) {
        let status = order
            .get("status")
            .and_then(Value::as_u64)
            .and_then(|s| u32::try_from(s).ok())
            .unwrap_or(500);
        self.end_turn(Ending::Failed(status));
    }

    /// A usage limit in the turn. A program that waits it out does so by itself, until the time named; one that does not ends
    /// the turn with the provider's refusal.
    fn limit(&mut self, resets_at: Option<u64>) {
        self.emit(&wire::rate_limit(&self.session, resets_at));
        self.event(
            json!({"ev":"limit-reached","resets_at":resets_at,"waits":self.config.waits_out_limit}),
        );
        if self.config.waits_out_limit {
            if let Some(turn) = &mut self.turn {
                turn.limit_waiting = true;
            }
            let (tx, home) = (self.tx.clone(), self.test_home.clone());
            match (resets_at, worker_test_support::SharedClock::open(&home)) {
                (Some(at), Ok(clock)) => {
                    thread::spawn(move || {
                        use worker_ports::Clock;
                        let to = worker_ports::At::from_unix(std::time::Duration::from_secs(at));
                        futures::executor::block_on(clock.sleep_until(to));
                        let _ = tx.send(Input::LimitLifted);
                    });
                }
                _ => {
                    let _ = tx.send(Input::LimitLifted);
                }
            }
        } else {
            self.end_turn(Ending::Failed(429));
        }
    }

    // --- its place in the world ----------------------------------------------------------------------------------

    fn spawn_inputs(&self) {
        if self.form == Form::Pipes || self.form == Form::Terminal {
            let tx = self.tx.clone();
            thread::spawn(move || {
                let stdin = std::io::stdin();
                for line in stdin.lock().lines() {
                    let Ok(line) = line else { break };
                    if tx.send(Input::Line(line)).is_err() {
                        return;
                    }
                }
                let _ = tx.send(Input::Eof);
            });
        }
        if let Some(path) = &self.socket {
            let _ = std::fs::remove_file(path);
            if let Ok(listener) = UnixListener::bind(path) {
                let tx = self.tx.clone();
                let refusing = Arc::clone(&self.refusing);
                thread::spawn(move || {
                    for stream in listener.incoming().flatten() {
                        let (tx, refusing) = (tx.clone(), Arc::clone(&refusing));
                        thread::spawn(move || serve_connection(&stream, &tx, &refusing));
                    }
                });
            }
        }
    }

    fn proc_file_path(&self, env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
        let base = env("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| env("HOME").map(|h| Path::new(&h).join(".claude")))?;
        Some(base.join("sessions").join(format!("{}.json", self.pid)))
    }

    /// The program's own file for a process that runs, as claude writes it (`<config dir>/sessions/<pid>.json`; the keys are those
    /// of a real file read on 2026-12-26, claude 2.1.358, without its tokens). `procStart` is field 22 of `/proc/<pid>/stat`.
    fn write_process_file(&mut self, env: &dyn Fn(&str) -> Option<String>, status: &str) {
        let Some(path) = self.proc_file_path(env) else {
            return;
        };
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let doc = json!({"pid":self.pid,"sessionId":self.session,"cwd":self.cwd,"startedAt":now_ms,
            "procStart":proc_start(self.pid),"version":"2.1.358","peerProtocol":1,
            "kind": if self.form == Form::Terminal {"interactive"} else {"sdk-cli"},
            "entrypoint": if self.form == Form::Terminal {"cli"} else {"sdk-cli"},
            "messagingSocketPath": self.socket,"status":status,"updatedAt":now_ms,"statusUpdatedAt":now_ms});
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        replace_file(&path, &doc.to_string());
        // Claude 2.1.358 writes a second file beside it, `<pid>.<64 hex digits>.key`, which holds a secret; a killed claude leaves both.
        // What it holds here is made up.
        let key = path.with_file_name(format!("{}.{:0>64x}.key", self.pid, self.pid));
        replace_file(&key, &format!("test-key-{}", self.pid));
        self.key_file = Some(key);
        self.process_file = Some(path);
    }

    fn update_process_file(&self, status: &str) {
        let Some(path) = &self.process_file else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let Ok(mut doc) = serde_json::from_str::<Value>(&text) else {
            return;
        };
        doc["status"] = Value::from(status);
        doc["sessionId"] = Value::from(self.session.clone());
        replace_file(path, &doc.to_string());
    }

    /// What a program that ends by itself leaves: its file gone, its socket gone.
    fn finish(&self) {
        if let Some(path) = &self.process_file {
            let _ = std::fs::remove_file(path);
        }
        if let Some(path) = &self.key_file {
            let _ = std::fs::remove_file(path);
        }
        if let Some(socket) = &self.socket {
            let _ = std::fs::remove_file(socket);
        }
        let _ = self.started.elapsed();
    }
}

enum Ending {
    Done,
    Failed(u32),
    Interrupted {
        in_tool: bool,
    },
    /// Esc at a terminal: the turn ends with the hook `Interrupt` of its prompt, and no `Stop` (measured 5 of 5).
    Escaped,
    /// The turn is over and the word of it is lost: no `Stop` is said.
    Quiet,
}

/// One connection to the messaging socket: an optional `auth` line, then `user` lines, each a message. The reply to a message
/// that is refused is not recorded from claude: an `error` line and the end of the connection are assumed.
fn serve_connection(
    stream: &std::os::unix::net::UnixStream,
    tx: &Sender<Input>,
    refusing: &AtomicBool,
) {
    let reader = std::io::BufReader::new(stream);
    for line in reader.lines().map_while(Result::ok) {
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if value.get("type").and_then(Value::as_str) != Some("user") {
            continue;
        }
        if refusing.load(Ordering::SeqCst) {
            let _ = writeln!(&*stream, "{}", json!({"type":"error","error":"busy"}));
        }
        let content = &value["message"]["content"];
        let _ = tx.send(Input::Socket(Msg {
            id: value
                .get("uuid")
                .and_then(Value::as_str)
                .map(str::to_string),
            text: content
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| content.to_string()),
            priority: value
                .get("priority")
                .and_then(Value::as_str)
                .map(str::to_string),
        }));
    }
}

/// The long-lived command an agent starts: waits on a pipe until it is let finish, then exits 0.
fn command(args: &[String]) -> i32 {
    let Some(release) = args.first() else {
        return 2;
    };
    if args.get(1).map(String::as_str) == Some("ignore-term") {
        ignore_signal("TERM");
    }
    use std::io::Read;
    let Ok(mut pipe) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(release)
    else {
        return 3;
    };
    let _ = std::io::stdout().write_all(b"r");
    let _ = std::io::stdout().flush();
    let mut byte = [0u8; 1];
    // `r` lets it finish; `h` and `t` make it ignore the hangup or the terminate signal, and it waits on.
    while pipe.read_exact(&mut byte).is_ok() {
        match byte[0] {
            b'h' => ignore_signal("HUP"),
            b't' => ignore_signal("TERM"),
            _ => return 0,
        }
    }
    0
}

fn make_fifo(path: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    // SAFETY: a valid NUL-terminated path that outlives the call.
    match unsafe { libc::mkfifo(c.as_ptr(), 0o600) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

fn signal_number(name: &str) -> libc::c_int {
    match name.trim_start_matches("SIG") {
        "TERM" => libc::SIGTERM,
        "HUP" => libc::SIGHUP,
        "INT" => libc::SIGINT,
        "QUIT" => libc::SIGQUIT,
        "USR1" => libc::SIGUSR1,
        _ => libc::SIGKILL,
    }
}

fn ignore_signal(name: &str) {
    // SAFETY: setting a signal's disposition to ignore; no handler runs.
    unsafe { libc::signal(signal_number(name), libc::SIG_IGN) };
}

fn signal_self(name: &str) {
    // SAFETY: a signal to this very process.
    unsafe { libc::kill(libc::getpid(), signal_number(name)) };
}

/// Field 22 of `/proc/<pid>/stat`: the process's start, in clock ticks since boot, which with the number names it.
pub fn proc_start(pid: u32) -> String {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    // The command name is in parentheses and may hold spaces: fields count from the last `)`.
    let after = stat.rsplit_once(')').map_or("", |(_, rest)| rest);
    after.split_whitespace().nth(19).unwrap_or("0").to_string()
}

#[cfg(test)]
#[path = "agent.test.rs"]
mod tests;
