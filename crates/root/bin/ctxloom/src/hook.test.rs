//! Acceptance: the hidden `hook` commands, through the real binary. Ported
//! from Go's tests/acceptance/features/cli/session_hooks.feature
//! (release/0.7): each scenario is named in a comment.
//!
//! These cover the machine contract: a hook warns and exits 0 on what it can
//! foresee, and stdout is the engine's input, so the stdout assertions parse
//! stdout ALONE, never the combined stream.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{binary, Env, Ran};
use crate::tests::files;

impl Env {
    /// Run `ctxloom args` with `stdin` on its standard input and `vars` in its
    /// environment (this home, and nothing else of the caller's).
    pub(crate) fn run_hook(&self, args: &[&str], stdin: &str, vars: &[(&str, &str)]) -> Ran {
        let mut command = Command::new(binary());
        command
            .args(args)
            .env_clear()
            .env("HOME", self.home())
            .env("USERPROFILE", self.home())
            .env("TMPDIR", crate::tests::temp_root())
            .env(crate::tests::LIFELINE, crate::tests::lifeline())
            .current_dir(self.home())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for name in ["PATH", "SystemRoot"] {
            if let Some(value) = crate::tests::host_var(name) {
                command.env(name, value);
            }
        }
        for (name, value) in vars {
            command.env(name, value);
        }
        let mut child = command.spawn().expect("ctxloom runs");
        crate::tests::feed(child.stdin.take().expect("stdin"), stdin);
        Ran::of(child.wait_with_output().expect("ctxloom finishes"))
    }
}

impl Env {
    /// Run `ctxloom args` as the interactive engine's hook process runs it:
    /// no `HOME` (nor `USERPROFILE`), `vars` and the engine's `PATH` only.
    pub(crate) fn run_hook_without_home(
        &self,
        args: &[&str],
        stdin: &str,
        vars: &[(&str, &str)],
    ) -> Ran {
        let mut command = Command::new(binary());
        command
            .args(args)
            .env_clear()
            .env("TMPDIR", crate::tests::temp_root())
            .env(crate::tests::LIFELINE, crate::tests::lifeline())
            .current_dir(self.home())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for name in ["PATH", "SystemRoot"] {
            if let Some(value) = crate::tests::host_var(name) {
                command.env(name, value);
            }
        }
        for (name, value) in vars {
            command.env(name, value);
        }
        let mut child = command.spawn().expect("ctxloom runs");
        crate::tests::feed(child.stdin.take().expect("stdin"), stdin);
        Ran::of(child.wait_with_output().expect("ctxloom finishes"))
    }
}

/// Every path under `dir`, relative to it, sorted.
fn tree(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, root: &Path, found: &mut Vec<PathBuf>) {
        for path in files::children(dir) {
            found.push(
                path.strip_prefix(root)
                    .expect("under the root")
                    .to_path_buf(),
            );
            if files::is_dir(&path) {
                walk(&path, root, found);
            }
        }
    }
    let mut found = Vec::new();
    walk(dir, dir, &mut found);
    found.sort();
    found
}

const HUD_PAYLOAD: &str =
    r#"{"model":{"display_name":"Opus 5"},"context_window":{"used_percentage":42}}"#;

/// Go's line, on the wire: no trailing newline (fmt.Print), the glyph and the
/// separator.
#[test]
fn test_hud_prints_gos_line_without_a_newline() {
    let env = Env::new();
    let ran = env.run_hook(
        &["hook", "claude-code", "execute", "statusline"],
        HUD_PAYLOAD,
        &[
            ("CTXLOOM_SESSION", RECORDED_SESSION),
            ("CTXLOOM_RUN", RECORDED_RUN.as_str()),
            ("CTXLOOM_INCARNATION", "1"),
        ],
    );
    assert!(
        ran.stdout
            .starts_with("\u{1b}[36mOpus 5\u{1b}[0m \u{2502} "),
        "{:?}",
        ran.stdout
    );
    assert!(
        ran.stdout.contains("\u{2301} brisk-copper-moth"),
        "{:?}",
        ran.stdout
    );
    assert!(!ran.stdout.ends_with('\n'), "{:?}", ran.stdout);
}

/// D5 (2026-11-02): the HUD hook records no context sample. Go wrote
/// context-metrics.jsonl under the session's directory from here.
#[test]
fn test_hud_records_nothing() {
    let env = Env::new();
    let before = tree(env.home());
    let ran = env.run_hook(
        &["hook", "claude-code", "execute", "statusline"],
        HUD_PAYLOAD,
        &[
            ("CTXLOOM_SESSION", RECORDED_SESSION),
            ("CTXLOOM_RUN", RECORDED_RUN.as_str()),
            ("CTXLOOM_INCARNATION", "1"),
        ],
    );
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!(tree(env.home()), before, "the home is as it was");
}

/// The warning rides the diagnostic channel in the format the process chose:
/// an explicit json format makes it an envelope, still on stderr.
#[test]
fn test_session_start_warning_is_an_envelope_under_json() {
    let env = Env::new();
    let ran = env.run_hook(
        &[
            "--format",
            "json",
            "hook",
            "claude-code",
            "execute",
            "SessionStart",
        ],
        "{}",
        &[("CTXLOOM_SESSION", "has\"quote")],
    );
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!(ran.stdout, "");
    assert_eq!(ran.envelope()["code"], "hook-cli-no-usable-harp");
}

/// session_hooks.feature: "The retired turn-changed callback is not a command".
#[test]
fn test_the_retired_turn_changed_hook_is_not_a_command() {
    let env = Env::new();
    let ran = env.run_hook(
        &["hook", "turn-changed"],
        r#"{"hook_event_name":"Stop"}"#,
        &[],
    );
    assert_eq!(ran.code, 48, "{}", ran.said());
}

/// Go: the hook namespace is hidden ("Machine callback ... not for direct
/// use"), but answers -h.
#[test]
fn test_hook_is_hidden_from_the_root_help_and_answers_help() {
    let env = Env::new();
    let root = env.run(&["-h"]);
    assert_eq!(root.code, 0, "{}", root.said());
    assert!(
        !root
            .stdout
            .lines()
            .any(|l| l.trim_start().starts_with("hook")),
        "{}",
        root.stdout
    );
    let hook = env.run(&["hook", "-h"]);
    assert_eq!(hook.code, 0, "{}", hook.said());
}

// ---------------------------------------------------------------------------
// `hook <engine> execute <hook-name>`, the one form
// (owner, 2026-11-08). The engine is validated by the registry, the hook name
// is the engine's native event; the retired `session-bind` and `hud` are
// `hook claude-code execute SessionStart` and `... statusline`.

/// The statusline hook renders the engine's model and context use beside ctxloom's session name, with nothing on stderr and no trailing newline.
#[test]
fn test_execute_statusline_renders_the_engines_half_and_ctxloom_s_own() {
    let env = Env::new();
    let ran = env.run_hook(
        &["hook", "claude-code", "execute", "statusline"],
        HUD_PAYLOAD,
        &[
            ("CTXLOOM_SESSION", RECORDED_SESSION),
            ("CTXLOOM_RUN", RECORDED_RUN.as_str()),
            ("CTXLOOM_INCARNATION", "1"),
        ],
    );
    assert_eq!(ran.code, 0, "{}", ran.said());
    for want in ["Opus 5", "42%", "brisk-copper-moth"] {
        assert!(ran.stdout.contains(want), "{want:?} in {}", ran.said());
    }
    assert_eq!(ran.stderr, "", "a diagnostic would corrupt the bar");
    assert!(!ran.stdout.ends_with('\n'));
}

/// A statusline payload that is not JSON prints the bare `ctxloom` sentinel and exits 0, so the bar never breaks.
#[test]
fn test_execute_statusline_on_garbage_is_the_sentinel_and_exit_0() {
    let env = Env::new();
    let ran = env.run_hook(
        &["hook", "claude-code", "execute", "statusline"],
        "not json",
        &[("CTXLOOM_SESSION", RECORDED_SESSION)],
    );
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!(ran.stdout, "ctxloom");
}

/// The typed refusal lists the registry's names; nothing is guessed.
#[test]
fn test_execute_under_an_unknown_engine_is_refused_listing_the_known_ones() {
    let env = Env::new();
    let ran = env.run_hook(
        &[
            "--format",
            "json",
            "hook",
            "no-such-engine",
            "execute",
            "Stop",
        ],
        "{}",
        &[("CTXLOOM_SESSION", RECORDED_SESSION)],
    );
    assert_eq!(ran.code, 48, "{}", ran.said());
    assert_eq!(ran.stdout, "");
    let err = ran.envelope();
    assert_eq!(err["code"], "setup-application-unknown-hook-engine");
    assert_eq!(err["ext"]["args"]["engine"], "no-such-engine");
    assert!(
        err["ext"]["args"]["known"]
            .as_str()
            .unwrap()
            .contains("claude-code"),
        "{err}"
    );
}

/// Make `home` one where no daemon can be started (s4-Q14, H2's tests): a
/// file where its daemon directory goes, so a hook with no endpoint in its
/// environment holds what it observed, and starts no daemon a test would
/// leave behind.
fn no_daemon_can_start(home: &Path) {
    files::put(home.join(".ctxloom/daemon"), "not a directory");
}

/// `stderr` is exactly `expected` held warnings (s4-Q14), and the session's
/// hold under `home` holds that many facts.
fn assert_held(home: &Path, stderr: &str, expected: usize, what: &str) {
    let said = warnings(stderr);
    assert_eq!(said.len(), expected, "{what}: {stderr}");
    for warning in &said {
        assert_eq!(warning["code"], "hook-cli-held", "{what}: {warning}");
    }
    let held: Vec<PathBuf> = files::children(home.join(".ctxloom/held"))
        .into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "held"))
        .collect();
    assert_eq!(held.len(), usize::from(expected > 0), "{what}: {held:?}");
}

/// The warnings a hook said on stderr: one JSON document each.
fn warnings(stderr: &str) -> Vec<serde_json::Value> {
    serde_json::Deserializer::from_str(stderr)
        .into_iter::<serde_json::Value>()
        .map(|w| w.expect("stderr holds JSON warnings only"))
        .collect()
}

/// `stderr` is exactly `expected` not-recorded warnings.
fn assert_not_recorded(stderr: &str, expected: usize, what: &str) {
    let said = warnings(stderr);
    assert_eq!(said.len(), expected, "{what}: {stderr}");
    for warning in &said {
        assert_eq!(
            warning["code"], "hook-cli-not-recorded",
            "{what}: {warning}"
        );
    }
}

/// The events that carry the primary agent's data are answered as silence, and
/// each observation they hold that cannot be delivered (no daemon serves, and
/// none can be started) is held with a stderr note: owner ruling C, s4-Q14
/// (H-Q2). An event that observes nothing says nothing.
#[test]
fn test_execute_of_the_data_events_answers_silence_and_notes_what_it_did_not_record() {
    let env = Env::new();
    no_daemon_can_start(env.home());
    let fixtures = [
        (
            "Stop",
            r#"{"session_id":"s","prompt_id":"p","hook_event_name":"Stop","last_assistant_message":"done"}"#,
            1,
        ),
        (
            "MessageDisplay",
            r#"{"session_id":"s","prompt_id":"p","hook_event_name":"MessageDisplay","turn_id":"t","message_id":"m","index":0,"final":true,"delta":"done"}"#,
            1,
        ),
        (
            "PostToolBatch",
            r#"{"session_id":"s","prompt_id":"p","hook_event_name":"PostToolBatch","tool_calls":[]}"#,
            0,
        ),
    ];
    for (native, payload, observations) in fixtures {
        let ran = env.run_hook(
            &["hook", "claude-code", "execute", native],
            payload,
            &[
                ("CTXLOOM_SESSION", RECORDED_SESSION),
                ("CTXLOOM_RUN", RECORDED_RUN.as_str()),
                ("CTXLOOM_INCARNATION", "1"),
            ],
        );
        assert_eq!(ran.code, 0, "{native}: {}", ran.said());
        assert_eq!(ran.stdout.trim(), "{}", "{native}");
        let said = warnings(&ran.stderr);
        assert_eq!(said.len(), observations, "{native}: {}", ran.stderr);
        for warning in &said {
            assert_eq!(warning["code"], "hook-cli-held", "{native}: {warning}");
        }
    }
}

const STOP: &str = r#"{"session_id":"s","prompt_id":"p","hook_event_name":"Stop","last_assistant_message":"done"}"#;
/// A well formed bearer: `<kind>.<root>.<64 hex>`, kind `r` for a run.
const A_BEARER: &str = "r.0a1b2c3d-0000-4000-8000-000000000001.\
    abababababababababababababababababababababababababababababababab"; // gitleaks:allow

/// The bearer in the form before holders were named: `<run>.<64 hex>`. No longer a bearer.
const AN_OLD_BEARER: &str = "0a1b2c3d-0000-4000-8000-000000000001.\
    abababababababababababababababababababababababababababababababab"; // gitleaks:allow

/// The session a run's hook is told by its resource name (`CTXLOOM_SESSION`,
/// review finding 6, s3-Q3): what it addresses its facts to, its UUIDv5, with
/// no session directory to read.
const RECORDED_SESSION: &str = "projects/amber-quiet-heron/sessions/brisk-copper-moth";

/// The text of `RECORDED_SESSION`'s first run, as its engine's environment names it
/// (`CTXLOOM_RUN`): what the engine did is recorded on that run.
static RECORDED_RUN: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    let name = sessions::SessionName::parse(RECORDED_SESSION).expect("a session name");
    runs::run_text(&name.uid(), 1)
});

/// A hook with no endpoint in its environment delivers to the user's daemon
/// (S16); where none serves and none can be started it HOLDS the observation
/// (s4-Q14, H-Q2), said once, and answers and exits 0, within its bound.
#[test]
fn test_a_hook_with_no_endpoint_and_no_daemon_holds_its_fact_within_its_bound() {
    let env = Env::new();
    no_daemon_can_start(env.home());
    let started = std::time::Instant::now();
    let ran = env.run_hook(
        &["hook", "claude-code", "execute", "Stop"],
        STOP,
        &[
            ("CTXLOOM_SESSION", RECORDED_SESSION),
            ("CTXLOOM_RUN", RECORDED_RUN.as_str()),
            ("CTXLOOM_INCARNATION", "1"),
        ],
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "within S16's bound: {:?}",
        started.elapsed()
    );
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!(ran.stdout.trim(), "{}");
    assert_held(env.home(), &ran.stderr, 1, "no endpoint");
    assert!(
        ran.stderr
            .contains("no ctxloom daemon could be reached or started"),
        "{}",
        ran.stderr
    );
}

/// Review finding 6 (ruling 87): a hook finds its session from the run, by the
/// id its environment names (`CTXLOOM_SESSION`), with no session directory and
/// no metadata.json to read: it gets as far as the delivery, which holds for
/// want of a daemon here.
#[test]
fn test_a_hook_finds_its_session_from_the_run_with_no_session_directory() {
    let env = Env::new();
    no_daemon_can_start(env.home());
    let ran = env.run_hook(
        &["hook", "claude-code", "execute", "Stop"],
        STOP,
        &[
            ("CTXLOOM_SESSION", RECORDED_SESSION),
            ("CTXLOOM_RUN", RECORDED_RUN.as_str()),
            ("CTXLOOM_INCARNATION", "1"),
        ],
    );
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!(ran.stdout.trim(), "{}");
    assert!(
        !ran.stderr.contains("no session directory"),
        "the session is the run's, not a directory's: {}",
        ran.stderr
    );
    assert_held(env.home(), &ran.stderr, 1, "no session directory");
}

/// A loopback URL nobody listens on: a port that was bound, then released.
fn closed_endpoint() -> String {
    let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe);
    format!("https://127.0.0.1:{port}")
}

/// A malformed bearer is no credential: the same fail-open, and the bearer text
/// is never echoed.
#[test]
fn test_a_hook_with_a_malformed_bearer_fails_open_without_echoing_it() {
    let env = Env::new();
    let ran = env.run_hook(
        &["hook", "claude-code", "execute", "Stop"],
        STOP,
        &[
            ("CTXLOOM_SESSION", RECORDED_SESSION),
            ("CTXLOOM_RUN", RECORDED_RUN.as_str()),
            ("CTXLOOM_INCARNATION", "1"),
            ("CTXLOOM_ENDPOINT", &closed_endpoint()),
            ("CTXLOOM_BEARER", "not-a-bearer-zzz"),
        ],
    );
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_not_recorded(&ran.stderr, 1, "malformed bearer");
    assert!(!ran.stderr.contains("not-a-bearer-zzz"), "{}", ran.stderr);
}

/// An endpoint nobody listens on: the delivery is unavailable, said once per
/// observation, and the hook still answers and exits 0.
#[test]
fn test_a_hook_whose_endpoint_is_dead_says_it_could_not_reach_the_listener() {
    let env = Env::new();
    let ran = env.run_hook(
        &["hook", "claude-code", "execute", "Stop"],
        STOP,
        &[
            ("CTXLOOM_SESSION", RECORDED_SESSION),
            ("CTXLOOM_RUN", RECORDED_RUN.as_str()),
            ("CTXLOOM_INCARNATION", "1"),
            ("CTXLOOM_ENDPOINT", &closed_endpoint()),
            ("CTXLOOM_BEARER", A_BEARER),
            ("CTXLOOM_TLS_CERT", A_CERT),
        ],
    );
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!(ran.stdout.trim(), "{}");
    assert_not_recorded(&ran.stderr, 1, "dead endpoint");
    assert!(
        ran.stderr.contains("cannot reach the listener"),
        "{}",
        ran.stderr
    );
    assert!(!ran.stderr.contains(A_BEARER), "{}", ran.stderr);
}

/// The bearer's old two-part form names no holder, so it is no bearer: the hook names no usable
/// listener, says the listener is not running, and exits 0 (it fails open), however good the
/// endpoint. A fixture still in that form made every endpoint check below report this instead.
#[test]
fn test_a_hook_with_the_old_two_part_bearer_names_no_listener() {
    let env = Env::new();
    let ran = env.run_hook(
        &["hook", "claude-code", "execute", "Stop"],
        STOP,
        &[
            ("CTXLOOM_SESSION", RECORDED_SESSION),
            ("CTXLOOM_RUN", RECORDED_RUN.as_str()),
            ("CTXLOOM_INCARNATION", "1"),
            ("CTXLOOM_ENDPOINT", &closed_endpoint()),
            ("CTXLOOM_BEARER", AN_OLD_BEARER),
            ("CTXLOOM_TLS_CERT", A_CERT),
        ],
    );
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert!(
        ran.stderr.contains("the listener is not running"),
        "{}",
        ran.stderr
    );
    assert!(!ran.stderr.contains("cannot reach"), "{}", ran.stderr);
}

/// A certificate in the form the run sets (base64 of a DER SEQUENCE); a hook
/// that reaches no handshake needs no real one.
const A_CERT: &str = "MAMBAgM=";

/// No fallback: a listener named with no usable certificate in the environment
/// is refused by type, the hook still answers and exits 0, and the bearer is
/// never echoed.
#[test]
fn test_a_hook_without_a_usable_certificate_is_refused_and_says_so() {
    for (cert, said) in [
        (None, "CTXLOOM_TLS_CERT is not set"),
        (Some("!!!!"), "CTXLOOM_TLS_CERT is not a certificate"),
    ] {
        let env = Env::new();
        let endpoint = closed_endpoint();
        let mut vars = vec![
            ("CTXLOOM_SESSION", RECORDED_SESSION),
            ("CTXLOOM_RUN", RECORDED_RUN.as_str()),
            ("CTXLOOM_INCARNATION", "1"),
            ("CTXLOOM_ENDPOINT", endpoint.as_str()),
            ("CTXLOOM_BEARER", A_BEARER),
        ];
        if let Some(cert) = cert {
            vars.push(("CTXLOOM_TLS_CERT", cert));
        }
        let ran = env.run_hook(&["hook", "claude-code", "execute", "Stop"], STOP, &vars);
        assert_eq!(ran.code, 0, "{}", ran.said());
        assert_eq!(ran.stdout.trim(), "{}");
        assert_not_recorded(&ran.stderr, 1, "no certificate");
        assert!(ran.stderr.contains(said), "{}", ran.stderr);
        assert!(!ran.stderr.contains(A_BEARER), "{}", ran.stderr);
    }
}

/// No downgrade: an http endpoint is never dialed.
#[test]
fn test_a_hook_with_a_plaintext_endpoint_is_refused_and_says_so() {
    let env = Env::new();
    let ran = env.run_hook(
        &["hook", "claude-code", "execute", "Stop"],
        STOP,
        &[
            ("CTXLOOM_SESSION", RECORDED_SESSION),
            ("CTXLOOM_RUN", RECORDED_RUN.as_str()),
            ("CTXLOOM_INCARNATION", "1"),
            ("CTXLOOM_ENDPOINT", "http://127.0.0.1:9"),
            ("CTXLOOM_BEARER", A_BEARER),
            ("CTXLOOM_TLS_CERT", A_CERT),
        ],
    );
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_not_recorded(&ran.stderr, 1, "plaintext");
    assert!(ran.stderr.contains("plaintext"), "{}", ran.stderr);
    assert!(!ran.stderr.contains(A_BEARER), "{}", ran.stderr);
}

/// A hook with no harp is in a session ctxloom did not launch: it does nothing (R-hand-started-
/// paused), so it attempts no observation, warns of none and answers nothing.
#[test]
fn test_a_hook_with_no_harp_does_nothing() {
    let env = Env::new();
    let ran = env.run_hook(
        &["hook", "claude-code", "execute", "Stop"],
        r#"{"session_id":"s","prompt_id":"p","hook_event_name":"Stop"}"#,
        &[],
    );
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!(ran.stdout, "");
    assert_eq!(ran.stderr, "", "{}", ran.said());
}

/// A session start in a session ctxloom did not launch is silent on both streams (it once warned
/// of no usable harp: R-hand-started-paused).
#[test]
fn test_execute_session_start_with_no_harp_is_silent_on_both_streams() {
    let env = Env::new();
    let ran = env.run_hook(
        &["hook", "claude-code", "execute", "SessionStart"],
        r#"{"session_id":"vendor-session-42","hook_event_name":"SessionStart"}"#,
        &[],
    );
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!(ran.stdout, "", "nothing truthful to emit");
    assert_eq!(ran.stderr, "", "and nothing to warn of: {}", ran.said());
}

/// A launched session whose `CTXLOOM_SESSION` names a harp that cannot be a marker (it holds a
/// quote) still warns of no usable harp, and emits nothing.
#[test]
fn test_execute_session_start_with_an_unusable_harp_warns() {
    let env = Env::new();
    let ran = env.run_hook(
        &["hook", "claude-code", "execute", "SessionStart"],
        r#"{"session_id":"vendor-session-42","hook_event_name":"SessionStart"}"#,
        &[("CTXLOOM_SESSION", "has\"quote")],
    );
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!(ran.stdout, "", "nothing truthful to emit");
    assert!(ran.stderr.contains("no usable harp"), "{}", ran.said());
}

/// A hook process started by hand, as the engine runs it: `payload_bytes` of payload on a pipe
/// it writes whole, `vars` and the home's `HOME` in its environment, working in `cwd`. What it
/// ran as, and whether the whole payload was taken off the pipe (an engine that is refused
/// its write reports the hook as failed).
fn run_hand_started(
    env: &Env,
    cwd: &Path,
    payload_bytes: usize,
    vars: &[(&str, &Path)],
) -> (Ran, bool) {
    let mut command = Command::new(binary());
    command
        .args(["hook", "claude-code", "execute", "UserPromptSubmit"])
        .env_clear()
        .env("HOME", env.home())
        .env("USERPROFILE", env.home())
        .env("TMPDIR", crate::tests::temp_root())
        .env(crate::tests::LIFELINE, crate::tests::lifeline())
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in ["PATH", "SystemRoot"] {
        if let Some(value) = crate::tests::host_var(name) {
            command.env(name, value);
        }
    }
    for (name, value) in vars {
        command.env(name, value);
    }
    let mut child = command.spawn().expect("ctxloom runs");
    let stdin = child.stdin.take().expect("stdin");
    let writer = std::thread::spawn(move || crate::tests::feed(stdin, &"x".repeat(payload_bytes)));
    let ran = Ran::of(child.wait_with_output().expect("ctxloom finishes"));
    (ran, writer.join().expect("the writer finishes"))
}

/// A hand-started hook decides before it reads its payload: one over the hook's bound (16 MiB)
/// is taken off the pipe whole and unbuffered, not refused, and the hook exits 0 with both
/// streams empty and its home and its project untouched. The engine writing the payload is
/// not left with a closed pipe (some engines report a hook failed when it is).
#[test]
fn test_a_hand_started_hook_with_an_oversized_payload_is_drained_and_does_nothing() {
    let env = Env::new();
    let project = env.home().join("project");
    files::mkdirs(&project);
    let before = tree(env.home());
    let (ran, written) = run_hand_started(&env, &project, 17 * 1024 * 1024, &[]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!((ran.stdout.as_str(), ran.stderr.as_str()), ("", ""));
    assert!(written, "the whole payload was read off the pipe");
    assert_eq!(
        tree(env.home()),
        before,
        "its home and project are untouched"
    );
}

/// A hand-started hook with `CTXLOOM_ROOT` exported to another repository than its working
/// directory's says nothing of the override: the decision to do nothing comes before the note.
#[test]
fn test_a_hand_started_hook_says_nothing_of_an_overridden_root() {
    let env = Env::new();
    let (inherited, here) = (env.home().join("inherited"), env.home().join("here"));
    for repository in [&inherited, &here] {
        files::mkdirs(repository.join(".git"));
        files::mkdirs(repository.join(".ctxloom"));
    }
    let before = tree(env.home());
    let (ran, _) = run_hand_started(&env, &here, 16, &[("CTXLOOM_ROOT", &inherited)]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!((ran.stdout.as_str(), ran.stderr.as_str()), ("", ""));
    assert_eq!(tree(env.home()), before, "nothing is made");
}

/// The hook name is a verb of the engine, not of ctxloom: the old verbs and the
/// `--engine` flag are not commands.
#[test]
fn test_the_old_hook_verbs_are_not_commands() {
    let env = Env::new();
    for line in [
        vec!["hook", "hud"],
        vec!["hook", "session-bind", "--engine", "claude-code"],
        vec!["hook", "session-start", "--engine", "claude-code"],
        vec!["hook", "skill-mates", "--engine", "claude-code"],
    ] {
        let ran = env.run_hook(&line, "{}", &[]);
        assert_eq!(ran.code, 48, "{line:?}: {}", ran.said());
    }
}

/// `hook -h` lists `execute` and no longer lists the retired `session-bind`.
#[test]
fn test_hook_help_names_execute() {
    let env = Env::new();
    let hook = env.run(&["hook", "-h"]);
    assert_eq!(hook.code, 0, "{}", hook.said());
    assert!(hook.stdout.contains("execute"), "{}", hook.stdout);
    assert!(!hook.stdout.contains("session-bind"), "{}", hook.stdout);
}

/// Owner ruling 2026-11-08: the interactive engine's env carries no HOME, so a
/// hook process finds ctxloom's home through CTXLOOM_DATA_DIR, and answers as it
/// does with a HOME.
#[test]
fn test_a_hook_process_without_home_finds_the_home_through_ctxloom_home() {
    let env = Env::new();
    no_daemon_can_start(env.home());
    let home = env.home().join(".ctxloom").to_string_lossy().to_string();
    let payload = r#"{"session_id":"s","prompt_id":"p","hook_event_name":"Stop","last_assistant_message":"done"}"#;
    let ran = env.run_hook_without_home(
        &["hook", "claude-code", "execute", "Stop"],
        payload,
        &[
            ("CTXLOOM_DATA_DIR", &home),
            ("CTXLOOM_SESSION", RECORDED_SESSION),
            ("CTXLOOM_RUN", RECORDED_RUN.as_str()),
            ("CTXLOOM_INCARNATION", "1"),
        ],
    );
    assert_eq!(ran.code, 0, "{}", ran.said());
    assert_eq!(
        ran.stdout.trim(),
        "{}",
        "a data event answers the empty response"
    );
    // The home was found (no no-home refusal): the one observation of a turn
    // end could not be delivered, and is held there, and said so.
    assert_held(env.home(), &ran.stderr, 1, "Stop");
    let start = env.run_hook_without_home(
        &["hook", "claude-code", "execute", "SessionStart"],
        "{}",
        &[("CTXLOOM_DATA_DIR", &home)],
    );
    assert_eq!(start.code, 0, "{}", start.said());
    assert!(!start.stderr.contains("no home"), "{}", start.said());
}

/// Without HOME and without the variable there is no home to find, and the
/// refusal says which variables were looked for.
#[test]
fn test_a_hook_process_with_no_home_at_all_is_refused_naming_both_variables() {
    let env = Env::new();
    let ran = env.run_hook_without_home(
        &["--format", "json", "hook", "claude-code", "execute", "Stop"],
        "{}",
        &[("CTXLOOM_SESSION", RECORDED_SESSION)],
    );
    assert_eq!(ran.code, 32, "{}", ran.said());
    let err = ran.envelope();
    assert_eq!(err["code"], "ctxloom-compose-no-home");
    assert!(
        err["message"]
            .as_str()
            .unwrap()
            .contains("CTXLOOM_DATA_DIR"),
        "{err}"
    );
}
