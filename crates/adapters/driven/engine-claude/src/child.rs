//! A long-lived claude child (D15): one `claude -p --input-format stream-json
//! --output-format stream-json --verbose --replay-user-messages` process,
//! many turns, on the pipes the launcher hands over (`start_child`).
//!
//! The command is a turn's ([`crate::drive`]: the context file, the session
//! home's `--settings` and its hooks, the model and effort, a child's
//! environment), with streaming input and the echo of each message given.
//! It is half of the child's start (T10): the one launch
//! (`run_launcher::launch_of`) applies the permits to it and finds its
//! program, and [`ChildEngine::start`] spawns that launch exactly as it is.
//! [`crate::conversation`] says what to write and what a line means; this
//! module is its process: the control writes under one lock, a reader thread
//! reads stdout, writes what a line asks (the next held turn) and passes the
//! observations on, and a stderr thread keeps the start of stderr for the
//! exit's detail.
//!
//! The control's `Drop` closes the engine's input, so a child no one holds
//! ends after the turn it is on (claude exits on its input's end).

use agent_feed_port::FeedError;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use agent_feed_port::Recorded;
use agent_feed_port::{
    AgentFeed, Cause, ChildMessage, Clearing, MessageDelivery, Queued, Queueing, Unsent,
};
use engine_ports::{
    ChildControl, ChildEngine, ChildError, ChildSpec, Ended, EngineError, Exit, Launch, NativeTool,
    PipedProcess, ProcessControl, ProcessError, RunnerLauncher, StartedChild, Stdio, TurnCommand,
    TurnRequest, Waited,
};

use surface_ports::Json;

use crate::conversation::Conversation;
use crate::{drive, stream, Claude};

/// How long, once the engine has exited, its stdout is read for: a
/// descendant that outlives it can hold the pipe open, and is then killed.
const DRAIN_GRACE: Duration = Duration::from_secs(2);

/// How often [`ChildControl::end`] looks whether the engine has exited.
const POLL: Duration = Duration::from_millis(10);

/// The most of stderr kept for the exit's detail.
const STDERR_KEPT: usize = 4096;

/// The longest line of the engine's stdout that is read: far above what claude writes in one (a tool's whole result, an
/// image). A longer line is dropped to its end like a line that is no JSON, and the next is read.
const MAX_LINE: usize = 64 * 1024 * 1024;

/// One line of the engine's stdout.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Line {
    /// Its text, a byte that is not UTF-8 made U+FFFD: one that does not parse is an unknown line to the conversation.
    Text(String),
    /// Longer than the limit, and dropped to its end.
    TooLong,
}

/// The next line of `reader` (`kept` is the buffer that holds it), bytes and not text so that one bad byte does not end the
/// reading, and no more than `limit` of it held. `None` at the end of the stream.
pub(crate) fn read_line(
    reader: &mut impl BufRead,
    kept: &mut Vec<u8>,
    limit: usize,
) -> std::io::Result<Option<Line>> {
    kept.clear();
    let mut too_long = false;
    let mut any = false;
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            break;
        }
        any = true;
        let (take, found) = match chunk.iter().position(|b| *b == b'\n') {
            Some(at) => (at + 1, true),
            None => (chunk.len(), false),
        };
        if !too_long {
            kept.extend_from_slice(&chunk[..take]);
            too_long = kept.len() > limit + usize::from(found);
        }
        reader.consume(take);
        if found {
            break;
        }
    }
    if !any {
        return Ok(None);
    }
    if too_long {
        kept.clear();
        return Ok(Some(Line::TooLong));
    }
    if kept.last() == Some(&b'\n') {
        kept.pop();
    }
    if kept.last() == Some(&b'\r') {
        kept.pop();
    }
    Ok(Some(Line::Text(String::from_utf8_lossy(kept).into_owned())))
}

/// The claude tool a grant's `denied` native tool names (owner ruling
/// 2026-12-02), by bare name, which drops it from the child's tools in every
/// mode, `bypassPermissions` too (claude's permissions docs, "Manage
/// permissions"): `SendMessage`, which reaches no ctxloom session (a child
/// answers its owner with ctxloom's `message_send`), and `Agent`, its
/// subagents (`Task` is its alias), which the child could launch but never
/// message (it delegates to ctxloom's children, `child_launch`, instead).
fn tool_of(denied: NativeTool) -> &'static str {
    match denied {
        NativeTool::Subagents => "Agent",
        NativeTool::NativeMessaging => "SendMessage",
        NativeTool::AskUser => "AskUserQuestion",
    }
}

impl ChildEngine for Claude {
    /// Measured (claude 2.1): with `-p --input-format stream-json` nothing is written to stdout before the first user line, not
    /// even `system/init`; an `initialize` control request is answered, and `init` still waits for the first message.
    fn silent_until_written(&self) -> bool {
        true
    }

    fn deliveries(&self) -> &'static [MessageDelivery] {
        &[
            MessageDelivery::Wake,
            MessageDelivery::Steer,
            MessageDelivery::Urgent,
            MessageDelivery::Interrupt,
        ]
    }

    fn command(&self, spec: &ChildSpec) -> Result<TurnCommand, ChildError> {
        Ok(child_command_with(spec, self.callbacks)?)
    }

    fn stdio(&self) -> Stdio {
        Stdio::StreamJson
    }

    /// The agent's document with the tools its grant denies ([`tool_of`])
    /// laid into its `deny` ([`drive::with_deny`]: its own first, none
    /// twice). One claude cannot read is handed on as it was: the launch's
    /// prepare refuses it (`BadPermissions`), so no child runs on it. A grant
    /// that denies nothing hands the document on untouched.
    fn permissions_document(
        &self,
        document: Option<&str>,
        denied: &[NativeTool],
    ) -> Option<String> {
        let denied: Vec<String> = denied
            .iter()
            .map(|tool| tool_of(*tool).to_string())
            .collect();
        if denied.is_empty() {
            return document.map(str::to_string);
        }
        let parsed = match document.map(Json::parse).transpose() {
            Ok(parsed) => parsed,
            Err(_) => return document.map(str::to_string),
        };
        drive::with_deny(parsed, &denied).map(|laid| laid.compact())
    }

    fn word(&self, line: &str) -> Option<engine_ports::TurnWord> {
        crate::turn_words::child_word(line)
    }

    fn message_line(&self, id: &str, text: &str, delivery: MessageDelivery) -> Option<String> {
        Some(crate::turn_words::message_line(id, text, delivery))
    }

    fn interrupt_line(&self) -> Option<String> {
        Some(crate::turn_words::interrupt_line())
    }

    fn start(
        &self,
        _: &ChildSpec,
        launch: &Launch,
        launcher: &dyn RunnerLauncher,
    ) -> Result<StartedChild, ChildError> {
        let process = launcher
            .start_child(launch)
            .map_err(|failure| ChildError::unstarted(&launch.command().program, failure))?;
        // Launched to go on with the turn that was cut: the conversation expects that turn's end.
        let continuing = launch
            .env
            .get(crate::held::RESUME_CUT_TURN)
            .is_some_and(|value| value == "1");
        Ok(start(process, continuing, self.refuses_blocked_prompts))
    }
}

/// The child's command: a turn's, streaming. Its stdin is the conversation.
pub(crate) fn child_command(spec: &ChildSpec) -> Result<TurnCommand, EngineError> {
    child_command_with(spec, true)
}

/// The child's command, with ctxloom's own tools (`callbacks`) or without them: an agent in a container has no ctxloom program, so its
/// asks are not put to ctxloom's approval prompt, and the program declines what its permissions do not allow by itself.
pub(crate) fn child_command_with(
    spec: &ChildSpec,
    callbacks: bool,
) -> Result<TurnCommand, EngineError> {
    let request = TurnRequest {
        prompt: String::new(),
        home: spec.home.clone(),
        context_path: spec.context_path.clone(),
        resume: spec.resume.clone(),
        env: spec.env.clone(),
        user_home: spec.user_home.clone(),
        cwd: spec.cwd.clone(),
        model: spec.model.clone(),
        effort: spec.effort.clone(),
        settings: spec.settings.clone(),
        // A hosted child is always launched with its context, so ctxloom's
        // server, and its approval prompt, ride it.
        approval_prompt: true,
    };
    let mut command = TurnCommand::new(drive::program(&request));
    command.args = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--replay-user-messages",
        "--append-system-prompt-file",
    ]
    .map(String::from)
    .to_vec();
    command.args.push(request.context_path.clone());
    // The servers its launch carries, as a turn's and the terminal's.
    drive::push_mcp_config(&mut command.args, &request);
    drive::push_settings(&mut command.args, &request);
    // Its asks wait on the user through ctxloom's approval prompt (step 8).
    if request.approval_prompt && callbacks {
        drive::push_approval_prompt(&mut command.args);
    }
    drive::push_model_and_effort(&mut command.args, &request)?;
    if let Some(native_id) = &spec.resume {
        command.args.push("--resume".to_string());
        command.args.push(native_id.clone());
    } else if let Some(session_id) = &spec.session_id {
        command.args.push("--session-id".to_string());
        command.args.push(session_id.clone());
    }
    // The launcher's permits are the one launch's to apply (T10,
    // `run_launcher::launch_of`), as a turn's and the terminal's are.
    command.env = drive::environment(&Claude::new(), false, &request)?;
    command.cwd = request.cwd.clone();
    Ok(command)
}

/// Where claude writes the transcripts of a child started from `spec`: its
/// config dir's `projects/<cwd>`, the working directory with every character
/// that is not an ASCII letter, digit or `-` made a `-` (claude's own layout,
/// the path its hooks name as `transcript_path`; seen for `/`, not verified
/// live for other characters). A transcript is `<this>/<native id>.jsonl`.
/// None for a spec with no working directory or whose command cannot be made.
pub fn transcripts_of(spec: &ChildSpec) -> Option<String> {
    let cwd = spec.cwd.as_deref()?;
    let command = child_command(spec).ok()?;
    let config = command.env.get("CLAUDE_CONFIG_DIR")?;
    let slug = crate::relocate::transcripts_folder(cwd);
    Some(format!(
        "{config}/{}/{slug}",
        crate::relocate::TRANSCRIPTS_DIR
    ))
}

/// What the control and the reader share.
struct Shared {
    conversation: Conversation,
    /// The engine's input; `None` once it is closed.
    stdin: Option<Box<dyn Write + Send>>,
}

impl Shared {
    /// Write `lines`, a line each. Nothing to write to is [`FeedError::Closed`].
    fn write(&mut self, lines: &[String]) -> Result<(), FeedError> {
        if lines.is_empty() {
            return Ok(());
        }
        let stdin = self.stdin.as_mut().ok_or(FeedError::Closed)?;
        for line in lines {
            writeln!(stdin, "{line}").map_err(io)?;
        }
        stdin.flush().map_err(io)
    }
}

fn io(error: std::io::Error) -> FeedError {
    FeedError::Io {
        ext_err_txt: error.to_string(),
    }
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The child's control.
struct Control {
    shared: Arc<Mutex<Shared>>,
    process: Arc<dyn ProcessControl>,
}

/// Converse with the child that runs on `process`'s pipes.
fn start(process: PipedProcess, continuing: bool, refuses_blocked: bool) -> StartedChild {
    let PipedProcess {
        stdin,
        stdout,
        stderr,
        process,
    } = process;
    let shared = Arc::new(Mutex::new(Shared {
        conversation: if continuing {
            Conversation::continuing()
        } else {
            Conversation::default()
        }
        .refusing_blocked(refuses_blocked),
        stdin: Some(stdin),
    }));
    let (observed, observations) = mpsc::channel();
    let stderr = keep_stderr(stderr);
    let (exited, status) = watch(Arc::clone(&process));
    let reader_shared = Arc::clone(&shared);
    thread::spawn(move || {
        let mut stdout = BufReader::new(stdout);
        let mut kept = Vec::new();
        // An error of the pipe itself ends the reader; a line that is not text, or too long, is an unknown line.
        while let Ok(Some(line)) = read_line(&mut stdout, &mut kept, MAX_LINE) {
            let Line::Text(line) = line else { continue };
            let observations = {
                let mut shared = lock(&reader_shared);
                let step = shared.conversation.read(&line);
                // A write that fails is the engine going: its exit follows.
                let _ = shared.write(&step.writes);
                step.observations
            };
            for observation in observations {
                let _ = observed.send(observation);
            }
        }
        let _ = exited.send(());
        let (exit, failure) = match status.recv() {
            Ok(Ok(waited)) => (waited.exit, waited.detail),
            Ok(Err(error)) => (no_exit(), run_error_text(&error)),
            Err(_) => (no_exit(), String::new()),
        };
        let detail = detail_of(failure, stderr.recv_timeout(DRAIN_GRACE).ok());
        let observations = {
            let mut shared = lock(&reader_shared);
            shared.stdin = None;
            shared.conversation.exited(exit, detail)
        };
        for observation in observations {
            let _ = observed.send(observation);
        }
    });
    StartedChild {
        control: Box::new(Control { shared, process }),
        observations: Box::new(observations.into_iter()),
    }
}

/// Wait for the engine's exit on a thread: its status, once stdout has
/// ended; a stdout a descendant still holds DRAIN_GRACE after the exit is
/// ended by killing the tree.
fn watch(
    process: Arc<dyn ProcessControl>,
) -> (
    mpsc::Sender<()>,
    mpsc::Receiver<Result<Waited, ProcessError>>,
) {
    let (exited, read_out) = mpsc::channel::<()>();
    let (told, status) = mpsc::channel();
    thread::spawn(move || {
        let waited = process.wait();
        if let Err(RecvTimeoutError::Timeout) = read_out.recv_timeout(DRAIN_GRACE) {
            let _ = process.kill();
        }
        let _ = told.send(waited);
    });
    (exited, status)
}

/// The start of what the engine writes to stderr, read to its end on a
/// thread so that the engine never blocks writing it.
fn keep_stderr(stderr: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (told, kept) = mpsc::channel();
    thread::spawn(move || {
        let mut start = Vec::new();
        let mut reader = stderr;
        let mut buffer = [0u8; 4096];
        while let Ok(read) = reader.read(&mut buffer) {
            if read == 0 {
                break;
            }
            let room = STDERR_KEPT.saturating_sub(start.len());
            start.extend_from_slice(&buffer[..read.min(room)]);
        }
        let text = String::from_utf8_lossy(&start);
        let _ = told.send(stream::bounded(text.trim()).to_string());
    });
    kept
}

/// The exit's detail: a wait that failed says so; else the start of stderr
/// (none when its reader did not finish).
fn detail_of(failure: String, stderr: Option<String>) -> String {
    if failure.is_empty() {
        stderr.unwrap_or_default()
    } else {
        failure
    }
}

fn no_exit() -> Exit {
    Exit {
        code: None,
        signal: None,
    }
}

impl AgentFeed for Control {
    fn send(
        &self,
        recorded: Recorded,
        _: &Queueing,
        message: ChildMessage,
        delivery: MessageDelivery,
    ) -> Result<Queued, Unsent> {
        let mut shared = lock(&self.shared);
        let unsent = |error| Unsent { error, recorded };
        let (queued, writes) = match shared.conversation.send(message, delivery) {
            Ok(sent) => sent,
            Err(error) => return Err(unsent(error)),
        };
        match shared.write(&writes) {
            Ok(()) => Ok(queued),
            Err(error) => Err(unsent(error)),
        }
    }

    fn clear(&self, _: Recorded, _: &Clearing) -> Result<Queued, FeedError> {
        let mut shared = lock(&self.shared);
        let (queued, writes) = shared.conversation.clear()?;
        shared.write(&writes)?;
        Ok(queued)
    }
}

impl ChildControl for Control {
    fn pid(&self) -> u32 {
        self.process.pid()
    }

    fn interrupt(&self, _: &Cause) -> Result<bool, ChildError> {
        let mut shared = lock(&self.shared);
        let (asked, writes) = shared.conversation.interrupt()?;
        shared.write(&writes)?;
        Ok(asked)
    }

    fn end(&self, grace: Duration, _: Option<&Cause>) -> Result<Ended, ChildError> {
        let undelivered = {
            let mut shared = lock(&self.shared);
            let (undelivered, writes) = shared.conversation.end()?;
            // An engine that cannot hear the interrupt is ended below anyway.
            let _ = shared.write(&writes);
            shared.stdin = None;
            undelivered
        };
        let deadline = Instant::now() + grace;
        let waited = loop {
            if let Some(waited) = self.process.try_wait().map_err(run_error)? {
                break waited;
            }
            if Instant::now() >= deadline {
                self.process.terminate(grace).map_err(run_error)?;
                break self.process.wait().map_err(run_error)?;
            }
            thread::sleep(POLL);
        };
        Ok(Ended {
            exit: waited.exit,
            undelivered,
        })
    }
}

impl Drop for Control {
    /// The engine's input is closed: it ends after the turn it is on.
    fn drop(&mut self) {
        lock(&self.shared).stdin = None;
    }
}

fn run_error_text(error: &ProcessError) -> String {
    match error {
        ProcessError::Io { error } => error.clone(),
    }
}

fn run_error(error: ProcessError) -> FeedError {
    FeedError::Io {
        ext_err_txt: run_error_text(&error),
    }
}

#[cfg(test)]
#[path = "child.test.rs"]
mod tests;
