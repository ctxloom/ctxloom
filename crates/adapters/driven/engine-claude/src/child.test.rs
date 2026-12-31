//! A child runs a fake claude (`fixture_program::install_program`) that
//! speaks the probe's stream-json: a system init, the echo of each message
//! given, a result. A message holding `LONG` starts a turn that streams a
//! delta and then waits for the next line on its input, so a test sends its
//! interrupt or its mid-turn message exactly while that turn is in flight,
//! told so by the turn's own `TurnStarted`, never by a sleep.

use agent_feed_port::{FeedError, Unsent};
use std::collections::BTreeMap;
use std::time::Duration;

use agent_feed_port::{ChildMessage, MessageDelivery, Queued};
use agent_feed_port::{Gate, Recorded};
use engine_ports::{scripted_process, Handing, SCRIPTED_PID};
use engine_ports::{
    ChildEngine, ChildError, ChildObservation, ChildPermissions, ChildSpec, EngineSettings, Exit,
    Launch, LaunchKind, NativeTool, StartedChild, Stdio, TurnOutcome,
};
use engine_test_support::Spawning;
use file_system::{Fs, Rooted};

use crate::child::{child_command, child_command_with, detail_of, read_line, Line};
use crate::Claude;

/// Whether this host runs the tests' fake programs: unix, the one flavor
/// `fixture_program::install_program` does not refuse as `Unsupported`, with
/// the `sh` (and links) they need. Elsewhere the asking test is skipped and
/// says so on stderr, `SKIP <test>: <why>`, never silently; the same test
/// runs unchanged on unix.
fn runs_scripts() -> bool {
    if os::host().flavor() == os::Flavor::Unix {
        return true;
    }
    let test = std::thread::current();
    eprintln!(
        "SKIP {}: its fake programs are sh scripts (unix only)",
        test.name().unwrap_or("a test")
    );
    false
}

/// The fake claude. Its session id is `S1`, `S2` after a `/clear`; it
/// writes every line it is given to `input.log` beside it.
const STUB: &str = r#"#!/bin/sh
here=$(dirname "$0")
sid=S1
printf '%s' "$$" > "$here/pid"
printf '{"type":"system","subtype":"init","cwd":"/work","session_id":"%s","tools":[]}\n' "$sid"
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$here/input.log"
  case "$line" in
    *'"control_request"'*)
      printf '{"type":"control_response","response":{"subtype":"success","request_id":"ctxloom-interrupt-1","response":{"still_queued":[]}}}\n'
      printf '{"type":"user","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user]"}]},"session_id":"%s"}\n' "$sid"
      printf '{"type":"result","subtype":"error_during_execution","is_error":true,"terminal_reason":"aborted_streaming","session_id":"%s"}\n' "$sid"
      ;;
    *'"content":"/clear"'*)
      sid=S2
      printf '{"type":"conversation_reset","new_conversation_id":"c2","trigger":"clear","session_id":"S1"}\n'
      printf '{"type":"system","subtype":"init","cwd":"/work","session_id":"%s","tools":[]}\n' "$sid"
      printf '{"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":"","session_id":"%s"}\n' "$sid"
      ;;
    *EXIT*)
      text=$(printf '%s' "$line" | sed 's/.*"content":"\([^"]*\)".*/\1/')
      printf '{"type":"user","message":{"role":"user","content":"%s"},"session_id":"%s","isReplay":true}\n' "$text" "$sid"
      echo "the engine fell over" >&2
      exit 7
      ;;
    *)
      text=$(printf '%s' "$line" | sed 's/.*"content":"\([^"]*\)".*/\1/')
      printf '{"type":"system","subtype":"init","cwd":"/work","session_id":"%s","tools":[]}\n' "$sid"
      printf '{"type":"user","message":{"role":"user","content":"%s"},"session_id":"%s","isReplay":true}\n' "$text" "$sid"
      case "$text" in
        *LONG*)
          printf '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"one\\ntwo\\n"}},"session_id":"%s"}\n' "$sid"
          ;;
        *)
          printf '{"type":"result","subtype":"success","is_error":false,"result":"re: %s","session_id":"%s"}\n' "$text" "$sid"
          ;;
      esac
      ;;
  esac
done
"#;

/// A fake claude that never ends on its input's end.
const DEAF: &str = "#!/bin/sh\nprintf '{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"D\"}\\n'\nwhile :; do read -r line || sleep 1000; done\n";

struct Running {
    // The fake claude's directory: its input log is there.
    dir: Rooted,
    child: StartedChild,
}

fn spec(program: &str) -> ChildSpec {
    ChildSpec {
        home: "/nowhere/home".to_string(),
        context_path: "/nowhere/home/ctxloom-context.md".to_string(),
        env: BTreeMap::from([("PATH".to_string(), "/usr/bin:/bin".to_string())]),
        user_home: None,
        cwd: None,
        model: String::new(),
        effort: String::new(),
        settings: EngineSettings {
            command: program.to_string(),
            ..EngineSettings::default()
        },
        resume: None,
        session_id: None,
        permissions: ChildPermissions::default(),
    }
}

/// Start the child `spec` plans as its launch would: its command as it is.
fn launched(spec: &ChildSpec) -> Result<StartedChild, ChildError> {
    let command = Claude::new().command(spec)?;
    let launch = Launch::new(LaunchKind::Child, "claude-code", Stdio::StreamJson, command);
    Claude::new().start(spec, &launch, &Spawning)
}

fn run(body: &str) -> Running {
    let dir = Rooted::temp().unwrap();
    let path = fixture_program::install_program(&dir, &os::fixture("/claude"), body).unwrap();
    let child = launched(&spec(path.to_str().unwrap())).expect("the fake claude starts");
    Running { dir, child }
}

/// The right to feed, as a test that is the turn's queueing has it.
fn token() -> Recorded {
    Recorded::applied(Gate::TurnQueued, true).expect("a recorded turn")
}

fn message(id: &str, text: &str) -> ChildMessage {
    ChildMessage::new(id, text)
}

impl Running {
    /// The next observation, but for the pieces of text (`Said`), which `the_text_...` tests of the conversation hold.
    fn next(&mut self) -> ChildObservation {
        loop {
            let observation = self
                .child
                .observations
                .next()
                .expect("the child says more before it exits");
            if !matches!(observation, ChildObservation::Said { .. }) {
                return observation;
            }
        }
    }

    /// The observations up to and including the first `until` accepts.
    fn until(&mut self, until: impl Fn(&ChildObservation) -> bool) -> Vec<ChildObservation> {
        let mut seen = Vec::new();
        loop {
            let observation = self.next();
            let done = until(&observation);
            seen.push(observation);
            if done {
                return seen;
            }
        }
    }

    /// What the fake claude was given, a line each.
    fn input(&self) -> Vec<String> {
        self.dir
            .read_to_string(&os::fixture("/input.log"))
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }
}

fn ended<'a>(ids: &'a [&'a str]) -> impl Fn(&ChildObservation) -> bool + 'a {
    move |o| {
        matches!(o, ChildObservation::TurnEnded { message_ids, .. }
            if message_ids.iter().map(String::as_str).eq(ids.iter().copied()))
    }
}

fn answered(id: &str, answer: &str, native: &str) -> ChildObservation {
    ChildObservation::TurnEnded {
        message_ids: vec![id.to_string()],
        outcome: TurnOutcome::Answered {
            answer: answer.to_string(),
            native_id: Some(native.to_string()),
        },
    }
}

fn started(id: &str) -> ChildObservation {
    ChildObservation::TurnStarted {
        message_ids: vec![id.to_string()],
    }
}

/// A hosted child runs `claude -p` streaming JSON both ways with replayed user messages, the context file, and the launch's MCP config, hook settings and approval prompt tool, with its config dir set to the session home.
#[test]
fn the_child_command_streams_both_ways_and_echoes_what_it_is_given() {
    let command = child_command(&spec("")).unwrap();
    assert_eq!(command.program, "claude");
    assert_eq!(
        command.args,
        vec![
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--replay-user-messages",
            "--append-system-prompt-file",
            "/nowhere/home/ctxloom-context.md",
            "--mcp-config",
            "/nowhere/home/ctxloom-mcp.json",
            "--settings",
            "/nowhere/home/ctxloom-hooks.json",
            "--permission-prompt-tool",
            "mcp__ctxloom__approval_prompt",
        ]
    );
    assert!(command.stdin.is_empty());
    assert_eq!(
        command.env.get("CLAUDE_CONFIG_DIR").map(String::as_str),
        Some("/nowhere/home")
    );
}

/// A child either starts a given session id or resumes a native one, and a resume replaces the session id flag rather than adding to it.
#[test]
fn the_child_command_resumes_or_starts_a_given_session_and_never_both() {
    let mut fresh = spec("");
    fresh.session_id = Some("fresh-1".to_string());
    let args = child_command(&fresh).unwrap().args;
    let at = args.iter().position(|a| a == "--session-id").unwrap();
    assert_eq!(args[at + 1], "fresh-1");
    fresh.resume = Some("native-1".to_string());
    let args = child_command(&fresh).unwrap().args;
    let at = args.iter().position(|a| a == "--resume").unwrap();
    assert_eq!(args[at + 1], "native-1");
    assert!(!args.contains(&"--session-id".to_string()), "{args:?}");
}

/// A child's environment keeps the child's own token but not the primary's token or unrelated secrets, the model is passed as `--model`, and an unknown effort level is refused.
#[test]
fn the_child_command_takes_a_childs_environment_and_its_model() {
    let mut asked = spec("");
    asked.env.insert(
        "ANTHROPIC_AUTH_TOKEN".to_string(),
        "primary-only".to_string(),
    );
    asked
        .env
        .insert("CLAUDE_CODE_OAUTH_TOKEN".to_string(), "child".to_string());
    asked.env.insert("SECRET_ELSE".to_string(), "x".to_string());
    asked.model = "haiku".to_string();
    asked.effort = "low".to_string();
    let command = child_command(&asked).unwrap();
    assert!(!command.env.contains_key("ANTHROPIC_AUTH_TOKEN"));
    assert!(!command.env.contains_key("SECRET_ELSE"));
    assert!(command.env.contains_key("CLAUDE_CODE_OAUTH_TOKEN"));
    let model = command.args.iter().position(|a| a == "--model").unwrap();
    assert_eq!(command.args[model + 1], "haiku");
    asked.effort = "extreme".to_string();
    assert!(matches!(
        Claude::new().command(&asked),
        Err(ChildError::Engine(_))
    ));
}

/// The child's own command applies no environment entries and passes none of the retired `CTXLOOM_PERMIT_` variables, leaving that to the one launch path; HOME is the caller's and the config dir is the session home.
#[test]
fn a_childs_command_applies_no_entry_of_its_own() {
    let mut asked = spec("");
    for (name, value) in [
        ("CTXLOOM_PERMIT_ACME_TOKEN", "acme"),
        ("CTXLOOM_PERMIT_PATH", "/evil"),
        ("CTXLOOM_PERMIT_HOME", "/evil"),
    ] {
        asked.env.insert(name.to_string(), value.to_string());
    }
    let command = Claude::new().command(&asked).unwrap();
    assert!(
        !command.env.contains_key("ACME_TOKEN"),
        "the launch's to apply"
    );
    assert_eq!(
        command.env.get("PATH").map(String::as_str),
        Some("/usr/bin:/bin")
    );
    // HOME is the caller's (ruling 2026-12-08), and this spec's caller has
    // none; the session home is claude's config dir.
    assert_eq!(command.env.get("HOME"), None);
    assert_eq!(
        command.env.get("CLAUDE_CONFIG_DIR").map(String::as_str),
        Some("/nowhere/home")
    );
    assert!(
        command
            .env
            .keys()
            .all(|name| !name.starts_with("CTXLOOM_PERMIT_")),
        "{:?}",
        command.env.keys().collect::<Vec<_>>()
    );
}

/// A child is started with exactly the launch it was handed, never a rebuilt command, and the stream-JSON protocol is claude's.
#[test]
fn a_child_starts_its_launch_as_it_is() {
    if !runs_scripts() {
        return;
    }
    let dir = Rooted::temp().unwrap();
    let path = fixture_program::install_program(&dir, &os::fixture("/claude"), STUB).unwrap();
    let asked = spec("claude-as-configured");
    let mut command = Claude::new().command(&asked).unwrap();
    command.program = path.to_str().unwrap().to_string();
    let launch = Launch::new(
        LaunchKind::Child,
        "claude-code",
        Claude::new().stdio(),
        command,
    );
    let child = Claude::new()
        .start(&asked, &launch, &Spawning)
        .expect("the found program starts");
    let ended = child.control.end(Duration::from_secs(5), None).unwrap();
    assert_eq!(ended.exit.code, Some(0));
    assert_eq!(Claude::new().stdio(), Stdio::StreamJson);
}

/// The environment a launcher sends for a child holds only the allowlist, the variables the engine's env entries and credential source read, and the credential carriers, never the primary's token, HOME or the caller's hook variables.
#[test]
fn the_environment_a_launcher_sends_is_what_a_child_may_be_given() {
    let settings = EngineSettings {
        env: vec![
            engine_ports::EnvEntry::pass_through("EXTRA"),
            engine_ports::EnvEntry {
                variable: "RENAMED".to_string(),
                template: engine_ports::EnvTemplate::parse("${env:MY_SOURCE}").unwrap(),
            },
        ],
        auth: engine_ports::AuthSetting::Source {
            env: vec!["ACME_KEY".to_string()],
            file: None,
        },
        ..EngineSettings::default()
    };
    let caller: BTreeMap<String, String> = [
        ("PATH", "/bin"),
        ("LANG", "C"),
        ("EXTRA", "e"),
        ("ACME_KEY", "a"),
        ("CLAUDE_CODE_OAUTH_TOKEN", "t"),
        ("MY_SOURCE", "m"),
        ("CTXLOOM_CHILD_FOO", "f"),
        ("CTXLOOM_PERMIT_RETIRED", "r"),
        ("ANTHROPIC_AUTH_TOKEN", "primary"),
        ("SECRET_ELSE", "x"),
        ("HOME", "/home/u"),
        ("CTXLOOM_DATA_DIR", "/home/u"),
        ("CTXLOOM_ENDPOINT", "https://127.0.0.1:1"),
        ("CTXLOOM_BEARER", "b"),
        ("CTXLOOM_RUN", "r"),
        ("CTXLOOM_INCARNATION", "1"),
        ("CTXLOOM_TLS_CERT", "c"),
        ("CTXLOOM_SESSION", "s"),
        ("CTXLOOM_SESSION_HARP", "h"),
        ("CTXLOOM_DELEGATION_LIMIT", "0"),
    ]
    .iter()
    .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
    .collect();
    let sent = engine_ports::launcher_environment(&Claude::new(), &settings, &caller);
    assert_eq!(
        sent.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "ACME_KEY",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "CTXLOOM_CHILD_FOO",
            "EXTRA",
            "LANG",
            "MY_SOURCE",
            "PATH"
        ]
    );
    assert_eq!(sent["ACME_KEY"], "a");
}

/// A child's transcripts folder is under its config dir named by its working directory, and under a host home it is under the resolved user home and never the environment's HOME.
#[test]
fn a_childs_transcripts_are_under_its_config_dir_by_its_working_directory() {
    let mut asked = spec("");
    assert_eq!(crate::transcripts_of(&asked), None, "no working directory");
    asked.cwd = Some("/work/my_proj.v2".to_string());
    assert_eq!(
        crate::transcripts_of(&asked).as_deref(),
        Some("/nowhere/home/projects/-work-my-proj-v2")
    );
    // Under `host` the config dir is under her home as the root resolved it,
    // never the environment's `HOME`: with none resolved there is none.
    asked
        .env
        .insert("HOME".to_string(), "/elsewhere".to_string());
    asked.settings.session_home = engine_ports::SessionHome::Host;
    assert_eq!(crate::transcripts_of(&asked), None, "no user home");
    asked.user_home = Some("/home/u".to_string());
    assert_eq!(
        crate::transcripts_of(&asked).as_deref(),
        Some("/home/u/.claude/projects/-work-my-proj-v2")
    );
}

/// One claude process carries many turns, answers each, ends cleanly on request with nothing undelivered, and then refuses further messages.
#[test]
fn a_child_carries_many_turns_in_one_process() {
    if !runs_scripts() {
        return;
    }
    let mut running = run(STUB);
    assert_eq!(
        running.next(),
        ChildObservation::Started {
            native_id: "S1".to_string()
        }
    );
    let control = &running.child.control;
    assert_eq!(
        control
            .send(
                token(),
                &agent_feed_port::Queueing::default(),
                message("m-1", "first"),
                MessageDelivery::Wake
            )
            .unwrap(),
        Queued::Written
    );
    let seen = running.until(ended(&["m-1"]));
    assert_eq!(
        seen,
        vec![started("m-1"), answered("m-1", "re: first", "S1")]
    );
    running
        .child
        .control
        .send(
            token(),
            &agent_feed_port::Queueing::default(),
            message("m-2", "second"),
            MessageDelivery::Wake,
        )
        .unwrap();
    let seen = running.until(ended(&["m-2"]));
    assert_eq!(
        seen,
        vec![started("m-2"), answered("m-2", "re: second", "S1")]
    );
    let pid = running.child.control.pid();
    assert!(pid > 0);
    let ended = running
        .child
        .control
        .end(Duration::from_secs(10), None)
        .unwrap();
    assert_eq!(
        ended.exit,
        Exit {
            code: Some(0),
            signal: None
        }
    );
    assert!(ended.undelivered.is_empty());
    assert!(matches!(
        running
            .until(|o| matches!(o, ChildObservation::Exited { .. }))
            .as_slice(),
        [ChildObservation::Exited {
            exit: Exit { code: Some(0), .. },
            ..
        }]
    ));
    assert!(running.child.observations.next().is_none());
    assert_eq!(
        running.child.control.send(
            token(),
            &agent_feed_port::Queueing::default(),
            message("m-3", "third"),
            MessageDelivery::Wake
        ),
        Err(Unsent {
            error: FeedError::Closed,
            recorded: token()
        })
    );
}

/// An interrupt-delivery sent while a turn streams cuts that turn, runs ahead of a held wake, and the held wake is never written to claude mid-turn.
#[test]
fn a_steer_during_a_delta_interrupts_and_overtakes_a_held_wake() {
    if !runs_scripts() {
        return;
    }
    let mut running = run(STUB);
    running.next();
    running
        .child
        .control
        .send(
            token(),
            &agent_feed_port::Queueing::default(),
            message("m-1", "LONG count"),
            MessageDelivery::Wake,
        )
        .unwrap();
    // The turn is in flight: its echo is heard, and the fake claude is
    // waiting on its input after streaming a delta.
    assert_eq!(running.next(), started("m-1"));
    assert_eq!(
        running
            .child
            .control
            .send(
                token(),
                &agent_feed_port::Queueing::default(),
                message("m-2", "held"),
                MessageDelivery::Wake
            )
            .unwrap(),
        Queued::Held
    );
    assert_eq!(
        running
            .child
            .control
            .send(
                token(),
                &agent_feed_port::Queueing::default(),
                message("m-3", "steered"),
                MessageDelivery::Interrupt
            )
            .unwrap(),
        Queued::Interrupting
    );
    let seen = running.until(ended(&["m-2"]));
    assert_eq!(
        seen,
        vec![
            ChildObservation::InterruptAnswered { accepted: true },
            ChildObservation::TurnEnded {
                message_ids: vec!["m-1".to_string()],
                outcome: TurnOutcome::Cut {
                    native_id: Some("S1".to_string()),
                    output: String::new(),
                    exited: false,
                },
            },
            started("m-3"),
            answered("m-3", "re: steered", "S1"),
            started("m-2"),
            answered("m-2", "re: held", "S1"),
        ]
    );
    // The fake claude was never given the held wake mid-turn.
    let input = running.input();
    assert_eq!(input.len(), 4, "{input:?}");
    assert!(input[0].contains("LONG count"));
    assert!(input[1].contains("control_request"));
    assert!(input[2].contains("steered"));
    assert!(input[3].contains("held"));
}

/// A clear rotates the child's native session id, and the next turn runs under the new id.
#[test]
fn a_clear_rotates_the_native_id() {
    if !runs_scripts() {
        return;
    }
    let mut running = run(STUB);
    running.next();
    running
        .child
        .control
        .send(
            token(),
            &agent_feed_port::Queueing::default(),
            message("m-1", "remember"),
            MessageDelivery::Wake,
        )
        .unwrap();
    running.until(ended(&["m-1"]));
    assert_eq!(
        running
            .child
            .control
            .clear(token(), &agent_feed_port::Clearing::default())
            .unwrap(),
        Queued::Written
    );
    assert_eq!(
        running.next(),
        ChildObservation::Cleared {
            native_id: Some("S2".to_string())
        }
    );
    running
        .child
        .control
        .send(
            token(),
            &agent_feed_port::Queueing::default(),
            message("m-2", "recall"),
            MessageDelivery::Wake,
        )
        .unwrap();
    assert_eq!(
        running.until(ended(&["m-2"])),
        vec![started("m-2"), answered("m-2", "re: recall", "S2")]
    );
}

/// Ending mid-turn interrupts the running turn (reported cut), hands back the messages never written, exits cleanly and refuses a second end.
#[test]
fn an_end_mid_turn_interrupts_it_and_answers_what_was_held() {
    if !runs_scripts() {
        return;
    }
    let mut running = run(STUB);
    running.next();
    running
        .child
        .control
        .send(
            token(),
            &agent_feed_port::Queueing::default(),
            message("m-1", "LONG work"),
            MessageDelivery::Wake,
        )
        .unwrap();
    assert_eq!(running.next(), started("m-1"));
    running
        .child
        .control
        .send(
            token(),
            &agent_feed_port::Queueing::default(),
            message("m-2", "later"),
            MessageDelivery::Wake,
        )
        .unwrap();
    let ended = running
        .child
        .control
        .end(Duration::from_secs(10), None)
        .unwrap();
    assert_eq!(ended.undelivered, vec!["m-2".to_string()]);
    assert_eq!(ended.exit.code, Some(0));
    let rest: Vec<ChildObservation> = running.child.observations.by_ref().collect();
    assert!(
        rest.iter().any(|o| matches!(
            o,
            ChildObservation::TurnEnded {
                outcome: TurnOutcome::Cut { .. },
                ..
            }
        )),
        "{rest:?}"
    );
    assert!(matches!(rest.last(), Some(ChildObservation::Exited { .. })));
    assert_eq!(
        running.child.control.end(Duration::from_secs(1), None),
        Err(ChildError::Feed(FeedError::Closed))
    );
}

/// When the engine exits mid-turn the turn is cut with its stderr text, the exit is reported, and later sends are refused.
#[test]
fn an_engine_that_exits_mid_turn_fails_the_turn_with_what_it_said() {
    if !runs_scripts() {
        return;
    }
    let mut running = run(STUB);
    running.next();
    running
        .child
        .control
        .send(
            token(),
            &agent_feed_port::Queueing::default(),
            message("m-1", "EXIT now"),
            MessageDelivery::Wake,
        )
        .unwrap();
    assert_eq!(running.next(), started("m-1"));
    let seen = running.until(|o| matches!(o, ChildObservation::Exited { .. }));
    assert_eq!(
        seen,
        vec![
            ChildObservation::TurnEnded {
                message_ids: vec!["m-1".to_string()],
                outcome: TurnOutcome::Cut {
                    native_id: Some("S1".to_string()),
                    output: "the engine exited mid-turn: the engine fell over".to_string(),
                    exited: true
                },
            },
            ChildObservation::Exited {
                exit: Exit {
                    code: Some(7),
                    signal: None
                },
                detail: "the engine fell over".to_string(),
            },
        ]
    );
    assert!(running.child.observations.next().is_none());
    assert_eq!(
        running.child.control.send(
            token(),
            &agent_feed_port::Queueing::default(),
            message("m-2", "again"),
            MessageDelivery::Wake
        ),
        Err(Unsent {
            error: FeedError::Closed,
            recorded: token()
        })
    );
}

/// An engine that ignores the end of its input is terminated by signal once the grace period passes.
#[test]
fn an_engine_deaf_to_its_input_end_is_stopped_after_the_grace() {
    if !runs_scripts() {
        return;
    }
    let mut running = run(DEAF);
    assert_eq!(
        running.next(),
        ChildObservation::Started {
            native_id: "D".to_string()
        }
    );
    let ended = running
        .child
        .control
        .end(Duration::from_millis(200), None)
        .unwrap();
    assert_eq!(ended.exit.code, None, "{ended:?}");
    assert!(ended.exit.signal.is_some(), "{ended:?}");
}

/// A program that is not on disk fails to start as a deterministic not-started error naming it.
#[test]
fn a_missing_program_starts_nothing() {
    if !runs_scripts() {
        return;
    }
    let dir = Rooted::temp().unwrap();
    let missing = fixture_program::install_program(&dir, &os::fixture("/claude"), "")
        .unwrap()
        .with_file_name("no-claude");
    let error = launched(&spec(missing.to_str().unwrap())).unwrap_err();
    assert!(
        matches!(&error, ChildError::NotStarted { deterministic: true, program, .. }
            if program.ends_with("no-claude")),
        "{error:?}"
    );
}

/// Dropping the control closes the engine's input, so the engine exits and the observations end with its exit.
#[test]
fn a_dropped_control_closes_the_engines_input_and_it_exits() {
    if !runs_scripts() {
        return;
    }
    let mut running = run(STUB);
    running.next();
    let StartedChild {
        control,
        observations,
    } = running.child;
    drop(control);
    let rest: Vec<ChildObservation> = observations.collect();
    assert!(
        matches!(
            rest.as_slice(),
            [ChildObservation::Exited {
                exit: Exit { code: Some(0), .. },
                ..
            }]
        ),
        "{rest:?}"
    );
}

/// The exit detail is the failed-wait message when there is one, else the stderr text, else empty.
#[test]
fn the_exit_detail_is_a_failed_wait_else_stderr() {
    assert_eq!(detail_of(String::new(), Some("said".to_string())), "said");
    assert_eq!(detail_of(String::new(), None), "");
    assert_eq!(
        detail_of("wait broke".to_string(), Some("said".to_string())),
        "wait broke"
    );
}

/// The control's pid is the engine's own pid, not a wrapper's.
#[test]
fn the_pid_is_the_engines_own() {
    if !runs_scripts() {
        return;
    }
    let mut running = run(STUB);
    // The init is written after the pid file.
    assert!(matches!(running.next(), ChildObservation::Started { .. }));
    // The fake claude is exec'd by its shim, so its `$$` is the spawn's pid.
    let written = running.dir.read_to_string(&os::fixture("/pid")).unwrap();
    let pid = running.child.control.pid();
    assert_eq!(written, pid.to_string());
    let shown = format!("{:?}", running.child);
    assert!(shown.contains(&format!("pid: {pid}")), "{shown}");
}

/// An interrupt is asked only while a turn is in flight (once), and an idle child answers false.
#[test]
fn an_interrupt_asks_a_turn_in_flight_and_nothing_when_idle() {
    if !runs_scripts() {
        return;
    }
    let mut running = run(STUB);
    running.next();
    assert!(!running
        .child
        .control
        .interrupt(&agent_feed_port::Cause::default())
        .unwrap());
    running
        .child
        .control
        .send(
            token(),
            &agent_feed_port::Queueing::default(),
            message("m-1", "LONG count"),
            MessageDelivery::Wake,
        )
        .unwrap();
    assert_eq!(running.next(), started("m-1"));
    assert!(running
        .child
        .control
        .interrupt(&agent_feed_port::Cause::default())
        .unwrap());
    assert!(!running
        .child
        .control
        .interrupt(&agent_feed_port::Cause::default())
        .unwrap());
    let seen = running.until(ended(&["m-1"]));
    assert_eq!(
        seen[0],
        ChildObservation::InterruptAnswered { accepted: true }
    );
    assert!(matches!(
        &seen[1],
        ChildObservation::TurnEnded {
            outcome: TurnOutcome::Cut { .. },
            ..
        }
    ));
}

/// Over pipes the launcher hands in, the engine writes the message to the handed stdin, reads the turn from the handed stdout, and ends the process through the handed handle once the input has closed.
#[test]
fn a_claude_child_converses_over_handed_pipes() {
    let (process, mut peer) = scripted_process();
    let asked = spec("claude");
    let command = Claude::new().command(&asked).unwrap();
    let launch = Launch::new(LaunchKind::Child, "claude-code", Stdio::StreamJson, command);
    let mut child = Claude::new()
        .start(&asked, &launch, &Handing::the(process))
        .expect("the handed process starts the child");
    assert_eq!(child.control.pid(), SCRIPTED_PID);

    peer.say(r#"{"type":"system","subtype":"init","cwd":"/work","session_id":"S1","tools":[]}"#);
    assert_eq!(
        child.observations.next(),
        Some(ChildObservation::Started {
            native_id: "S1".to_string()
        })
    );
    child
        .control
        .send(
            token(),
            &agent_feed_port::Queueing::default(),
            message("m-1", "hello"),
            MessageDelivery::Wake,
        )
        .unwrap();
    let written = peer.heard().expect("the message was written to stdin");
    assert!(written.contains("hello"), "{written}");
    peer.say(r#"{"type":"user","message":{"role":"user","content":"hello"},"session_id":"S1","isReplay":true}"#);
    peer.say(r#"{"type":"result","subtype":"success","is_error":false,"result":"re: hello","session_id":"S1"}"#);
    assert_eq!(child.observations.next(), Some(started("m-1")));
    assert_eq!(
        child.observations.next(),
        Some(answered("m-1", "re: hello", "S1"))
    );

    // Its end: the engine exits on its input's end, so the peer exits only
    // once it has heard the input close; an exit before `end` runs would let
    // the reader mark the child closed first, and `end` is then `Closed`.
    peer.say_stderr("bye");
    let gone = Exit {
        code: Some(0),
        signal: None,
    };
    let control = &child.control;
    let ended = std::thread::scope(|scope| {
        let ending = scope.spawn(|| control.end(Duration::from_secs(10), None));
        assert_eq!(peer.heard(), None, "end closes the engine's input");
        peer.exit(gone);
        ending.join().expect("end does not panic")
    })
    .unwrap();
    assert_eq!(ended.exit, gone);
    assert!(matches!(
        child.observations.next(),
        Some(ChildObservation::Exited { exit, .. }) if exit == gone
    ));
}

/// An end asked after the engine's exit was seen fails as closed, however the exit came.
#[test]
fn an_end_after_the_engines_exit_was_seen_is_closed() {
    let (process, peer) = scripted_process();
    let asked = spec("claude");
    let command = Claude::new().command(&asked).unwrap();
    let launch = Launch::new(LaunchKind::Child, "claude-code", Stdio::StreamJson, command);
    let mut child = Claude::new()
        .start(&asked, &launch, &Handing::the(process))
        .expect("the handed process starts the child");
    let gone = Exit {
        code: Some(0),
        signal: None,
    };
    peer.exit(gone);
    assert!(matches!(
        child.observations.next(),
        Some(ChildObservation::Exited { exit, .. }) if exit == gone
    ));
    assert_eq!(
        child.control.end(Duration::from_secs(10), None).err(),
        Some(ChildError::Feed(FeedError::Closed))
    );
}

/// When the launcher cannot start the child, the engine's start fails with the launcher's own deterministic reason.
#[test]
fn a_child_the_launcher_cannot_start_is_not_started() {
    let asked = spec("claude");
    let command = Claude::new().command(&asked).unwrap();
    let launch = Launch::new(
        LaunchKind::OneShot,
        "claude-code",
        Stdio::StreamJson,
        command,
    );
    let Err(ChildError::NotStarted { deterministic, .. }) =
        Claude::new().start(&asked, &launch, &Handing::the(scripted_process().0))
    else {
        panic!("a one-shot launch was started as a child");
    };
    assert!(deterministic);
}

/// A hosted child's permission document denies claude's own `SendMessage` and `Agent` tools so it reaches its owner and delegates only through ctxloom, whatever the document's mode, keeping its own denies first and naming no tool twice.
#[test]
fn a_hosted_childs_document_denies_claudes_own_messaging_and_subagents() {
    let claude = Claude::new();
    assert_eq!(
        claude
            .permissions_document(Some(r#"{"defaultMode":"bypassPermissions"}"#), &BOTH)
            .as_deref(),
        Some(r#"{"defaultMode":"bypassPermissions","deny":["SendMessage","Agent"]}"#)
    );
    assert_eq!(
        claude.permissions_document(None, &BOTH).as_deref(),
        Some(r#"{"deny":["SendMessage","Agent"]}"#)
    );
    assert_eq!(
        claude
            .permissions_document(Some(r#"{"deny":["Bash","Agent"]}"#), &BOTH)
            .as_deref(),
        Some(r#"{"deny":["Bash","Agent","SendMessage"]}"#)
    );
}

const BOTH: [NativeTool; 2] = [NativeTool::NativeMessaging, NativeTool::Subagents];

/// Only the tools the grant denies are denied: subagents alone lays `Agent`, messaging alone `SendMessage`, none hands the agent's document on untouched.
#[test]
fn a_childs_document_denies_what_its_grant_denies() {
    let claude = Claude::new();
    assert_eq!(
        claude
            .permissions_document(None, &[NativeTool::Subagents])
            .as_deref(),
        Some(r#"{"deny":["Agent"]}"#)
    );
    assert_eq!(
        claude
            .permissions_document(None, &[NativeTool::NativeMessaging])
            .as_deref(),
        Some(r#"{"deny":["SendMessage"]}"#)
    );
    assert_eq!(
        claude
            .permissions_document(None, &[NativeTool::AskUser])
            .as_deref(),
        Some(r#"{"deny":["AskUserQuestion"]}"#)
    );
    assert_eq!(claude.permissions_document(None, &[]), None);
    assert_eq!(
        claude
            .permissions_document(Some(r#"{"deny":["Bash"]}"#), &[])
            .as_deref(),
        Some(r#"{"deny":["Bash"]}"#)
    );
}

/// A permissions document claude cannot read is handed on as it was so the launch refuses it and no child runs on it.
#[test]
fn a_document_claude_cannot_read_is_left_for_the_launch_to_refuse() {
    assert_eq!(
        Claude::new()
            .permissions_document(Some("{not json"), &BOTH)
            .as_deref(),
        Some("{not json")
    );
}

/// What the engine says before its first good line: bytes that are not text, then what the peer says.
struct Garbled<R>(Option<Vec<u8>>, R);

impl<R: std::io::Read> std::io::Read for Garbled<R> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        if let Some(bytes) = self.0.take() {
            into[..bytes.len()].copy_from_slice(&bytes);
            return Ok(bytes.len());
        }
        self.1.read(into)
    }
}

/// A line that is not UTF-8 is an unknown line, as one that is not JSON is: the reader goes on, and what the engine says
/// after it is seen. A good line with one bad byte in a text still says what it says.
#[test]
fn a_line_that_is_not_text_does_not_end_the_reader() {
    let (mut process, peer) = scripted_process();
    let original = std::mem::replace(&mut process.stdout, Box::new(std::io::empty()));
    process.stdout = Box::new(Garbled(
        Some(
            b"\xff\xfe\n{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"S\xff\"}\n"
                .to_vec(),
        ),
        original,
    ));
    let asked = spec("claude");
    let command = Claude::new().command(&asked).unwrap();
    let launch = Launch::new(LaunchKind::Child, "claude-code", Stdio::StreamJson, command);
    let mut child = Claude::new()
        .start(&asked, &launch, &Handing::the(process))
        .unwrap();
    // The first line is skipped; the second, with a bad byte in the id, is read.
    assert_eq!(
        child.observations.next(),
        Some(ChildObservation::Started {
            native_id: "S\u{fffd}".to_string()
        })
    );
    peer.say(r#"{"type":"system","subtype":"init","session_id":"S2"}"#);
    peer.exit(Exit {
        code: Some(0),
        signal: None,
    });
    assert!(matches!(
        child.observations.last(),
        Some(ChildObservation::Exited { .. })
    ));
}

/// A line is read to its newline whatever it holds; one longer than the limit is dropped to its newline and the next is read.
#[test]
fn a_line_longer_than_the_limit_is_dropped_whole_and_the_next_is_read() {
    let mut reader = std::io::BufReader::with_capacity(4, &b"abc\nabcdefghijkl\nxy\xff\nlast"[..]);
    let mut kept = Vec::new();
    let mut said = Vec::new();
    while let Some(line) = read_line(&mut reader, &mut kept, 8).unwrap() {
        said.push(match line {
            Line::Text(text) => format!("text {text}"),
            Line::TooLong => "too long".to_string(),
        });
    }
    assert_eq!(
        said,
        ["text abc", "too long", "text xy\u{fffd}", "text last"]
    );
}

/// A child launched with the variable that makes claude go on with the cut turn ends that turn by its `result`, naming no
/// message; one launched without it ends nothing that it did not ask for.
#[test]
fn a_child_launched_to_go_on_with_the_cut_turn_expects_its_end() {
    for (go_on, expected) in [(true, true), (false, false)] {
        let (process, peer) = scripted_process();
        let asked = spec("claude");
        let command = Claude::new().command(&asked).unwrap();
        let mut launch = Launch::new(LaunchKind::Child, "claude-code", Stdio::StreamJson, command);
        if go_on {
            launch
                .env
                .insert(crate::RESUME_CUT_TURN.to_string(), "1".to_string());
        }
        let mut child = Claude::new()
            .start(&asked, &launch, &Handing::the(process))
            .expect("the handed process starts the child");
        peer.say(
            r#"{"type":"system","subtype":"init","cwd":"/work","session_id":"S1","tools":[]}"#,
        );
        assert!(matches!(
            child.observations.next(),
            Some(ChildObservation::Started { .. })
        ));
        peer.say(r#"{"type":"result","subtype":"success","is_error":false,"result":"re","session_id":"S1"}"#);
        peer.exit(Exit {
            code: Some(0),
            signal: None,
        });
        let next = child.observations.next();
        if expected {
            assert_eq!(next, Some(answered_nothing("re", "S1")), "go_on: {go_on}");
        } else {
            assert!(
                matches!(next, Some(ChildObservation::Exited { .. })),
                "{next:?}"
            );
        }
    }
}

fn answered_nothing(text: &str, native: &str) -> ChildObservation {
    ChildObservation::TurnEnded {
        message_ids: Vec::new(),
        outcome: TurnOutcome::Answered {
            answer: text.to_string(),
            native_id: Some(native.to_string()),
        },
    }
}

/// An agent in a container has no ctxloom program to put its asks to: its command names no permission prompt tool, so the program
/// declines what its permissions do not allow by itself (seen, with the real program, to answer and not to hang).
#[test]
fn a_command_without_callbacks_names_no_permission_prompt_tool() {
    let has = |callbacks| {
        child_command_with(&spec(""), callbacks)
            .unwrap()
            .args
            .iter()
            .any(|a| a == "--permission-prompt-tool")
    };
    assert!(has(true));
    assert!(!has(false));
}
