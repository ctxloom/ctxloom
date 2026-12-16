//! The steps of j001000's opencode scenario: capture through opencode's
//! plugin, end to end, through the real binary (ruling 58).
//!
//! The assistant is a stub `opencode` on `PATH` (an interactive run, the
//! terminal stood in by `CTXLOOM_TEST_TERMINAL`). It does what opencode does
//! with a session home: it loads the plugin `$OPENCODE_CONFIG_DIR/plugins/
//! ctxloom.js` (under node; opencode runs it under Bun) and hands it the bus
//! events and the `chat.message` call a real opencode makes, in the shapes the
//! live probe saw (engine-opencode's fixtures), then disposes it. The plugin
//! runs `ctxloom hook opencode execute <Event>` for each event that records,
//! with the environment the stub was given, so the hooks reach the run's real
//! listener. Needs node on the host's `PATH`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{json, Value};

use super::World;
use crate::tests::files;
use crate::tests::gherkin_common::CommonWorld;

const CHAT_MESSAGE: &str =
    include_str!("../../../../adapters/driven/engine-opencode/src/fixtures/chat_message.json");
const ASSISTANT_OPEN: &str =
    include_str!("../../../../adapters/driven/engine-opencode/src/fixtures/assistant_open.json");
const ASSISTANT_COMPLETED: &str = include_str!(
    "../../../../adapters/driven/engine-opencode/src/fixtures/assistant_completed.json"
);
const TOOL_STEP_COMPLETED: &str = include_str!(
    "../../../../adapters/driven/engine-opencode/src/fixtures/tool_steps_completed.json"
);
const TOOL_COMPLETED: &str =
    include_str!("../../../../adapters/driven/engine-opencode/src/fixtures/tool_completed.json");
const TEXT_PART_END: &str =
    include_str!("../../../../adapters/driven/engine-opencode/src/fixtures/text_part_end.json");
const REASONING_PART_END: &str = include_str!(
    "../../../../adapters/driven/engine-opencode/src/fixtures/reasoning_part_end.json"
);
const SESSION_IDLE: &str =
    include_str!("../../../../adapters/driven/engine-opencode/src/fixtures/session_idle.json");

/// The prompt's user message, `chat.message`'s `output.message.id`.
const PROMPT_ID: &str = "msg_1c39b7ca0001Vu5HlXKcT90BCg";
/// The tool step's assistant message.
const TOOL_STEP: &str = "msg_1c39f7419001Rd3mT0pQk8SnLy";
/// The tool part's id: the call's id.
/// The file the file tool edited, a word of its input (recorded with the rest
/// of the input text), and the part that called it.
const EDITED: &str = "/work/src/lib.rs";
const EDIT_SECRET: &str = "OLD-TEXT-THAT-MUST-NOT-BE-KEPT";
const EDIT_PART: &str = "prt_edit0000000000000000001";
const TOOL_PART: &str = "prt_1c39f745b001c5IdBJ9I7M5n07";
/// The reply's text part's id: the words' message id.
const TEXT_PART: &str = "prt_1c39b7d0e001Ls1aH8dEy6GbZm";
/// The assistant's words.
const WORDS: &str = "The command `echo hi` ran and printed `hi`.";
/// The tool's output: its first lines are the entry's `result` (masked).
const TOOL_BODY: &str = "built the demo crate";
/// The digest of [`TOOL_BODY`] (`sha256sum`).
const TOOL_DIGEST: &str = "f9fc3b8ff40ee1d221c6fceee65a46ef013a24f52d8e8d0a468583460ff18e69";

/// The stub opencode: answers the version probe the run makes before it
/// launches (`opencode --version`, with the run's own environment, not the
/// session's) and records nothing for it; otherwise records its environment,
/// then runs the driver over the plugin its session home holds. The version
/// is the one engine-opencode's preseeded lock names for the plugin package.
const STUB: &str = r#"[ "${1:-}" = "--version" ] && { echo "opencode 1.18.4"; exit 0; }
here="$(dirname "$0")"
for v in CTXLOOM_RUN CTXLOOM_INCARNATION CTXLOOM_DATA_DIR CTXLOOM_SESSION OPENCODE_CONFIG_DIR; do
  eval "[ -n \"\${$v:-}\" ]" || echo "$v" >> "$here/opencode-missing"
done
env | grep -E '^(CTXLOOM_|OPENCODE_|XDG_|HOME=)' > "$here/opencode-env"
printf '%s\n' "$@" > "$here/opencode-args"
node "$here/driver.mjs" "$OPENCODE_CONFIG_DIR/plugins/ctxloom.js" "$here/steps.json" > "$here/driver-out" 2>&1
echo "$?" > "$here/driver-code"
"#;

/// What opencode does with the plugin: one instance, each step handed to it
/// in order, then `dispose`, which `run` and the TUI await before they exit.
const DRIVER: &str = r#"import { readFileSync } from "node:fs"
import { pathToFileURL } from "node:url"
const [plugin, steps] = process.argv.slice(2)
const { CtxloomPlugin } = await import(pathToFileURL(plugin).href)
const hooks = await CtxloomPlugin({ serverUrl: new URL("http://127.0.0.1:47123/") })
for (const step of JSON.parse(readFileSync(steps, "utf8"))) {
  if (step.prompt) await hooks["chat.message"](step.prompt.input, step.prompt.output)
  else await hooks.event({ event: step.event })
}
await hooks.dispose()
"#;

impl World {
    fn opencode_dir(&self) -> PathBuf {
        self.adopt_scratch().join("bin")
    }

    fn opencode_harp(&self) -> String {
        let sessions = files::sessions_dir(self.common.project.home(), self.common.project.dir());
        let names: Vec<String> = files::children(&sessions)
            .iter()
            .filter(|p| files::is_dir(p))
            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect();
        assert_eq!(names.len(), 1, "one session was started: {names:?}");
        names[0].clone()
    }

    fn opencode_session_dir(&self) -> PathBuf {
        files::sessions_dir(self.common.project.home(), self.common.project.dir())
            .join(self.opencode_harp())
    }
}

/// A fixture as opencode hands it to the plugin: the bus event alone, without
/// what the plugin adds, `edit`ed.
fn event(fixture: &str, edit: impl FnOnce(&mut Value)) -> Value {
    let mut value: Value = serde_json::from_str(fixture).expect("a fixture");
    if let Some(object) = value.as_object_mut() {
        object.remove("ctxloom");
    }
    edit(&mut value);
    json!({ "event": value })
}

/// The session's events, in the order opencode emits them: the prompt; a
/// step that calls a tool; a reasoning part (never forwarded); the reply's
/// step, its text part, its completion; then the idle the turn ends with.
fn steps() -> Value {
    let prompt: Value = serde_json::from_str(CHAT_MESSAGE).expect("a fixture");
    let props = &prompt["properties"];
    json!([
        {"prompt": {
            "input": {"sessionID": props["sessionID"]},
            "output": {"message": props["message"], "parts": props["parts"]},
        }},
        event(ASSISTANT_OPEN, |v| {
            v["properties"]["info"]["id"] = json!(TOOL_STEP);
            v["properties"]["info"]["finish"] = json!("tool-calls");
        }),
        event(TOOL_COMPLETED, |v| {
            v["properties"]["part"]["state"]["output"] = json!(TOOL_BODY);
        }),
        // A file tool beside it: its path is said through the engine's data.
        event(TOOL_COMPLETED, |v| {
            v["properties"]["part"]["id"] = json!(EDIT_PART);
            v["properties"]["part"]["tool"] = json!("edit");
            v["properties"]["part"]["state"]["input"] =
                json!({"filePath": EDITED, "oldString": EDIT_SECRET});
        }),
        event(TOOL_STEP_COMPLETED, |v| {
            v["properties"]["info"]["parentID"] = json!(PROMPT_ID);
        }),
        event(ASSISTANT_OPEN, |_| {}),
        event(REASONING_PART_END, |_| {}),
        event(TEXT_PART_END, |v| {
            v["properties"]["part"]["text"] = json!(WORDS);
        }),
        event(ASSISTANT_COMPLETED, |_| {}),
        event(SESSION_IDLE, |_| {}),
    ])
}

/// The `Alice ...:` step that runs the scenario (the generic `Alice ...:` step
/// is the World's `alice_runs`, which hands it here): whether it is that step.
pub(super) fn forwards(w: &mut World, step: &cucumber::gherkin::Step) -> bool {
    if !step
        .value
        .contains("its plugin forwards the session's events")
    {
        return false;
    }
    let bin = w.opencode_dir();
    files::put(bin.join("driver.mjs"), DRIVER);
    files::put(bin.join("steps.json"), steps().to_string());
    files::put_program(bin.join("opencode"), STUB);
    let host = crate::tests::host_var("PATH").unwrap_or_default();
    w.common.set_env("PATH", files::path_led_by(&bin, &host));
    w.common.set_env("CTXLOOM_TEST_TERMINAL", "1".to_string());
    // Set where Alice runs ctxloom: it would make opencode skip the plugin.
    w.common.set_env("OPENCODE_PURE", "1".to_string());
    w.before_run();
    let lines = crate::tests::gherkin_common::doc(step);
    w.common_mut().run_lines(&lines, "");
    true
}

/// The stub opencode of ruling 69's scenario: says what its data directory
/// holds where opencode reads its login (`$XDG_DATA_HOME/opencode/auth.json`):
/// a link and where it points, a file of its own, or nothing.
const LOGIN_STUB: &str = r#"here="$(dirname "$0")"
f="$XDG_DATA_HOME/opencode/auth.json"
if [ -L "$f" ]; then echo "link $(readlink "$f")" > "$here/opencode-login"
elif [ -e "$f" ]; then echo "file" > "$here/opencode-login"
else echo "none" > "$here/opencode-login"
fi
env > "$here/opencode-env-all"
pwd -P > "$here/opencode-cwd"
"#;

/// The `Alice ...:` step of ruling 69's scenario: an interactive opencode
/// that reports its login, then exits.
pub(super) fn reports_login(w: &mut World, step: &cucumber::gherkin::Step) -> bool {
    if !step.value.contains("and it reports its login")
        && !step.value.contains("and it reports its environment")
    {
        return false;
    }
    let bin = w.opencode_dir();
    files::put_program(bin.join("opencode"), LOGIN_STUB);
    let host = crate::tests::host_var("PATH").unwrap_or_default();
    w.common.set_env("PATH", files::path_led_by(&bin, &host));
    w.common.set_env("CTXLOOM_TEST_TERMINAL", "1".to_string());
    let lines = crate::tests::gherkin_common::doc(step);
    // A worktree needs a repository to be made from.
    if lines.contains("--workspace worktree") {
        w.git_backed();
    }
    w.before_run();
    w.common_mut().run_lines(&lines, "");
    true
}

#[cucumber::then("opencode's data directory held a link to her opencode login, not a copy")]
fn opencode_login_linked(w: &mut World) {
    if os::host().flavor() == os::Flavor::Windows {
        // A symlink needs a privilege a Windows user lacks: her login is
        // copied there (ruling 80), never linked.
        panic!(
            "{}Windows copies the login where unix links it",
            files::UNSUPPORTED
        );
    }
    let login = w
        .common
        .project
        .home()
        .join(".local/share/opencode/auth.json");
    assert_eq!(
        files::path_key(
            files::read(w.opencode_dir().join("opencode-login"))
                .expect("opencode ran")
                .trim()
        ),
        files::path_key(&format!("link {}", login.display())),
        "{}",
        w.ran().said()
    );
}

/// The environment the stub opencode was given, by name.
fn opencode_env(w: &World) -> BTreeMap<String, String> {
    files::read(w.opencode_dir().join("opencode-env-all"))
        .expect("opencode ran")
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[cucumber::then(
    expr = "opencode's environment held {string} as {string}, and no CTXLOOM_PERMIT_ variable"
)]
fn opencode_env_held(w: &mut World, name: String, value: String) {
    w.ran().succeeds();
    let env = opencode_env(w);
    assert_eq!(env.get(&name), Some(&value), "{:?}", env.keys());
    assert!(
        !env.keys().any(|k| k.starts_with("CTXLOOM_PERMIT_")),
        "{:?}",
        env.keys()
    );
}

#[cucumber::then(expr = "opencode's {string} was the run's own, not {string}")]
fn opencode_env_runs_own(w: &mut World, name: String, value: String) {
    let env = opencode_env(w);
    let held = env
        .get(&name)
        .unwrap_or_else(|| panic!("{name} is the run's"));
    assert_ne!(held, &value);
}

#[cucumber::then(
    "opencode's HOME, XDG_DATA_HOME and OPENCODE_CONFIG_DIR were its session home's, and its PATH led with ctxloom's directory"
)]
fn opencode_env_relocated(w: &mut World) {
    w.ran().succeeds();
    let env = opencode_env(w);
    let home = w.opencode_session_dir().join("home");
    let home = home.to_string_lossy();
    let key = |name: &str| env.get(name).map(|value| files::path_key(value));
    assert_eq!(key("HOME"), Some(files::path_key(&home)));
    assert_eq!(key("OPENCODE_CONFIG_DIR"), Some(files::path_key(&home)));
    assert_eq!(
        key("XDG_DATA_HOME"),
        Some(files::path_key(&format!("{home}/xdg/data")))
    );
    let path = env.get("PATH").expect("a PATH");
    assert!(!path.starts_with("/evil"), "{path}");
}

#[cucumber::then(
    "opencode's RUSTUP_HOME was hers, its CARGO_HOME and npm_config_cache were the defaults under her home, and neither was its session home's"
)]
fn opencode_env_tool_homes(w: &mut World) {
    w.ran().succeeds();
    let env = opencode_env(w);
    let hers = w.common.project.home().to_string_lossy().to_string();
    assert_eq!(
        env.get("RUSTUP_HOME").map(String::as_str),
        Some("/fixture/rustup-not-real"),
        "{:?}",
        env.keys()
    );
    assert_eq!(env.get("CARGO_HOME"), Some(&format!("{hers}/.cargo")));
    assert_eq!(env.get("npm_config_cache"), Some(&format!("{hers}/.npm")));
    assert_eq!(env.get("TASKLOOM_HOME"), Some(&format!("{hers}/.ctxloom")));
    let session = w.opencode_session_dir().to_string_lossy().to_string();
    assert!(env
        .iter()
        .filter(|(k, _)| [
            "RUSTUP_HOME",
            "CARGO_HOME",
            "npm_config_cache",
            "TASKLOOM_HOME"
        ]
        .contains(&k.as_str()))
        .all(|(_, v)| !v.starts_with(&session)));
}

#[cucumber::then(
    "opencode ran in its session home, with what its plugin's hooks need to reach ctxloom and without OPENCODE_PURE"
)]
fn opencode_environment(w: &mut World) {
    w.ran().succeeds();
    // The stub's version is hard-coded (this test crate reaches no
    // engine-opencode): a pin that moves on shows here, as the notice the run
    // gives for a version that is not the pinned one.
    assert!(
        !w.ran()
            .output()
            .contains("opencode plugins are written against"),
        "the stub's opencode version is not the pinned one: {}",
        w.ran().said()
    );
    let dir = w.opencode_dir();
    assert_eq!(
        files::read(dir.join("opencode-missing")).unwrap_or_default(),
        "",
        "opencode's environment lacked variables"
    );
    let env = files::read(dir.join("opencode-env")).expect("opencode ran");
    let var = |name: &str| {
        env.lines()
            .find_map(|l| l.strip_prefix(&format!("{name}=")))
            .map(str::to_string)
    };
    let home = w.opencode_session_dir().join("home");
    let home = home.to_string_lossy();
    assert_eq!(var("OPENCODE_CONFIG_DIR").as_deref(), Some(&*home));
    assert_eq!(var("HOME").as_deref(), Some(&*home));
    assert_eq!(
        var("XDG_CONFIG_HOME"),
        Some(format!("{home}/xdg/config")),
        "{env}"
    );
    assert_eq!(var("OPENCODE_PURE"), None, "{env}");
    // Slice 4 U7: its plugin's hooks find the user's daemon themselves; no
    // listener of the run's own is named to them.
    for name in ["CTXLOOM_ENDPOINT", "CTXLOOM_BEARER", "CTXLOOM_TLS_CERT"] {
        assert_eq!(var(name), None, "{name}: {env}");
    }
    for file in [
        "plugins/ctxloom.js",
        "AGENTS.md",
        "package-lock.json",
        "xdg/config/opencode/package-lock.json",
    ] {
        assert!(
            files::exists(w.opencode_session_dir().join("home").join(file)),
            "{file} in the session home"
        );
    }
}

#[cucumber::then("every hook the plugin ran left nothing unrecorded")]
fn hooks_recorded(w: &mut World) {
    let dir = w.opencode_dir();
    assert_eq!(
        files::read(dir.join("driver-code"))
            .unwrap_or_default()
            .trim(),
        "0",
        "{}",
        files::read(dir.join("driver-out")).unwrap_or_default()
    );
    let log = w.opencode_session_dir().join("home/ctxloom-hooks.log");
    let said = files::read(&log).expect("the plugin ran its hooks, which write here");
    assert!(
        !said.contains("hook-cli-not-recorded") && !said.contains("ctxloom:"),
        "a hook said: {said}"
    );
}

/// The file tool's entry: its path is the engine's data and the entry's
/// `extra`; the bash call before it has none.
fn file_tool_is_said_by_its_path(bash: &Value, edit: &Value) {
    assert_eq!(edit["tool"]["tool_use_id"], EDIT_PART);
    assert_eq!(edit["tool"]["name"], "edit");
    assert_eq!(edit["extra"]["opencode.path"], EDITED, "{edit}");
    assert!(edit["extra"].get("opencode.summary").is_none(), "{edit}");
    assert_eq!(bash["extra"]["opencode.summary"], "echo hi", "{bash}");
    assert_eq!(bash["extra"]["opencode.result"], TOOL_BODY, "{bash}");
    assert!(
        bash["extra"].get("opencode.path").is_none(),
        "no path for bash: {bash}"
    );
}

#[cucumber::then(
    "the session's transcript holds her prompt, the tool call with its status, the assistant's words and the turn's end, each once"
)]
fn transcript_holds(w: &mut World) {
    // Ruling 87a: read from the session's events, as a person reads it.
    let lines = super::capture::read_transcript(w, &w.opencode_harp());
    super::capture::holds_only_its_home(&w.opencode_session_dir());
    use super::capture::{assert_no_envelope, count, kind_of};
    let kinds: Vec<&str> = lines.iter().map(kind_of).collect();
    assert_eq!(
        kinds,
        // No `session_end` at the exit (owner 2026-11-15).
        ["prompt", "tool", "tool", "words", "turn_end"],
        "each once, the turn ended twice (its completion and its idle): {lines:#?}"
    );
    for line in &lines {
        // The log is one session's: nothing in an entry names its engine.
        assert_no_envelope(line);
    }
    assert_eq!(lines[0]["prompt"]["text"], "Reply with exactly: ok");
    let tool = &lines[1]["tool"];
    assert_eq!(tool["prompt_id"], PROMPT_ID);
    assert_eq!(tool["tool_use_id"], TOOL_PART);
    assert_eq!(tool["name"], "bash");
    assert_eq!(tool["status"], "STATUS_COMPLETED");
    // The input's text is recorded, with its size and digest beside it.
    let input = tool["input"].as_str().expect("the input's text");
    assert_eq!(input.len(), 21, "{tool}");
    assert!(input.contains("echo hi"), "{tool}");
    assert_eq!(count(&tool["input_bytes"]), 21);
    assert_eq!(
        tool["input_sha256"],
        "1eab1ef18bb109ae99f48bfe7efaba9dde08e27bdb46438214bd6c65eb3ff2ff"
    );
    assert_eq!(count(&tool["response_bytes"]), TOOL_BODY.len() as u64);
    assert_eq!(tool["response_sha256"], TOOL_DIGEST);
    file_tool_is_said_by_its_path(&lines[1], &lines[2]);
    let words = &lines[3]["words"];
    assert_eq!(words["prompt_id"], PROMPT_ID);
    assert_eq!(words["message_id"], TEXT_PART);
    assert_eq!(words["text"], WORDS);
    assert_eq!(words["is_final"], true);
    assert_eq!(lines[4]["turn_end"]["prompt_id"], PROMPT_ID);
    let whole = serde_json::to_string(&lines).unwrap();
    assert!(
        lines[2]["tool"]["input"]
            .as_str()
            .is_some_and(|input| input.contains(EDIT_SECRET)),
        "the edit's input text is recorded: {:?}",
        lines[2]
    );
    assert!(
        !whole.contains("The user wants ok."),
        "the reasoning was kept"
    );
}

// ---- engine env templating (docs/plans/engine-env-templating.plan.md, red spec)

#[cucumber::then(expr = "opencode's environment did not hold {string}")]
fn opencode_env_lacks(w: &mut World, name: String) {
    w.ran().succeeds();
    let env = opencode_env(w);
    assert!(!env.contains_key(&name), "{:?}", env.keys());
}

#[cucumber::then(expr = "opencode's {string} was her home followed by {string}")]
fn opencode_env_her_home_then(w: &mut World, name: String, tail: String) {
    w.ran().succeeds();
    let env = opencode_env(w);
    let hers = w.common.project.home().to_string_lossy().to_string();
    assert_eq!(
        env.get(&name),
        Some(&format!("{hers}{tail}")),
        "{:?}",
        env.keys()
    );
}

#[cucumber::then(expr = "the checkout her session ran in held no {string} of its own")]
fn opencode_checkout_lacks(w: &mut World, name: String) {
    w.ran().succeeds();
    let cwd = files::read(w.opencode_dir().join("opencode-cwd")).expect("opencode ran");
    let cwd = std::path::PathBuf::from(cwd.trim());
    assert!(
        cwd.to_string_lossy().contains("/worktrees/"),
        "it ran in a scratch checkout, not the live project: {}\n{}",
        cwd.display(),
        w.ran().said()
    );
    assert!(files::read(cwd.join(&name)).is_err(), "{}", cwd.display());
}

#[cucumber::then(
    "opencode was launched on port 0 under a password only its environment held, and its plugin told the rendezvous the run client waits for where it serves"
)]
fn opencode_served_and_fed(w: &mut World) {
    w.ran().succeeds();
    let dir = w.opencode_dir();
    let args = files::read(dir.join("opencode-args")).expect("opencode ran");
    let args: Vec<&str> = args.lines().collect();
    let at = args
        .iter()
        .position(|a| *a == "--port")
        .expect("a --port flag");
    assert_eq!(args[at + 1], "0", "no port was picked for it: {args:?}");
    let host = args
        .iter()
        .position(|a| *a == "--hostname")
        .expect("a --hostname flag");
    assert_eq!(args[host + 1], "127.0.0.1");
    let env = files::read(dir.join("opencode-env")).expect("opencode ran");
    let var = |name: &str| {
        env.lines()
            .find_map(|l| l.strip_prefix(&format!("{name}=")))
            .map(str::to_string)
    };
    let password = var("OPENCODE_SERVER_PASSWORD").expect("a password in its environment");
    assert_eq!(password.len(), 64, "256 random bits as hex");
    assert!(
        !args.iter().any(|a| a.contains(&password)),
        "the password was in argv"
    );
    let rendezvous = var("CTXLOOM_OPENCODE_RENDEZVOUS").expect("a rendezvous named");
    let told =
        files::read(&rendezvous).unwrap_or_else(|e| panic!("the plugin made {rendezvous}: {e}"));
    let told: Value = serde_json::from_str(&told).expect("the plugin wrote json");
    assert_eq!(
        told["url"], "http://127.0.0.1:47123",
        "the URL its server serves on"
    );
}
