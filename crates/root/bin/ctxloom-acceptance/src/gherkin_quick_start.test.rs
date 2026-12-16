//! The steps of j003000, the Quick Start journey: `ctxloom init` on a real
//! pseudo-terminal (`terminal::Term`), driven as Alice drives it, by what
//! the screen shows.
//!
//! A turn of Claude Code ends when the session's own transcript says so: a
//! `turn_end` entry more than the turns already waited for (a `turn_failed`
//! one fails the step), read by `ctxloom session transcript show` as
//! `capture::read_transcript` reads it; then the screen is given a short
//! quiet ([`settle`]) before anything else is typed. The session is found by
//! the title init gives it (`init: interview`, `init: configured`). A
//! message she sends is sent when that transcript records it as a `prompt`
//! entry, never when the screen looks so.
//!
//! The terminal runs Alice's shell, `sh -i` with a fixed prompt and a clean
//! environment ([`shell`]); the command is typed at its prompt, and the
//! terminal's session ends when she types `exit` there, her shell exiting
//! with init's code.
//!
//! THE LIVE LANE. The first scenario runs a real Claude Code, so it runs
//! only on demand: `CTXLOOM_LIVE=1`, and a token, `CLAUDE_CODE_OAUTH_TOKEN`
//! or else the lanes' token file ([`live_token`]). Not asked for, its first
//! step panics with `files::UNSUPPORTED`, and the feature runner prints
//! `SKIP <scenario>: <why>` and leaves it unrun. Asked for with no token, the
//! step FAILS, naming the token file it tried: a run that was asked for
//! never passes unrun. The
//! token is declared to the cast's recorder and to the terminal, so neither
//! a cast nor a screen dump can show it. Every session runs on Haiku: the
//! home's config gives the engine `ANTHROPIC_MODEL` before init runs.
//!
//! Recorded: the whole terminal, in popcorn-pickle's session mode
//! (`gherkin_cast::session`): every read of its output and every key sent,
//! at its real time with long waits cut short, under the step running when
//! it happened; then each check run after it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use cucumber::gherkin::Step;
use cucumber::{given, then, when};
use serde_json::Value;

use super::World;
use crate::tests::gherkin_cast::{self, in_step, names_a_credential};
use crate::tests::gherkin_common::doc;
use crate::tests::terminal::Term;
use crate::tests::{files, host_var};

/// The variable that asks for the live lane, beside the token.
pub(crate) const LIVE_VARIABLE: &str = "CTXLOOM_LIVE";

/// The model every agent of the live run is pinned to.
pub(crate) const LIVE_MODEL: &str = "claude-haiku-5-5";

/// What init asks before the restart (`init_application::RESTART_QUESTION`).
const RESTART: &str = "Restart into your configured session?";

/// The titles init gives its two sessions.
const INTERVIEW_TITLE: &str = "init: interview";
const CONFIGURED_TITLE: &str = "init: configured";

/// What the steps keep.
#[derive(Default)]
pub(super) struct State {
    size: (u16, u16),
    term: Option<Term>,
    /// The questions init asked, as the screen showed them.
    questions: Vec<String>,
    /// The session Claude Code is running now, and the turns of it already
    /// waited for.
    session: Option<String>,
    turns: usize,
    /// The failed turns of it already accounted for (one she interrupted).
    failed: usize,
    /// The stand-in's record of its launches.
    launches: Option<PathBuf>,
    /// Secrets the terminal must never draw that are in no variable of the
    /// scenario (a token ctxloom reads from a file).
    secrets: Vec<String>,
}

/// A seconds count from the variable `name`, else `default`: the live
/// lane's patience, set wider on a slow day.
fn seconds(name: &str, default: u64) -> Duration {
    Duration::from_secs(
        host_var(name)
            .and_then(|v| v.to_str().and_then(|t| t.parse().ok()))
            .unwrap_or(default),
    )
}

/// How long a turn of the live agent may take.
fn turn_limit() -> Duration {
    seconds("CTXLOOM_LIVE_TURN_SECS", 600)
}

/// The quiet after a turn's end before the next key (milliseconds).
fn settle() -> Duration {
    Duration::from_millis(
        host_var("CTXLOOM_LIVE_SETTLE_MS")
            .and_then(|v| v.to_str().and_then(|t| t.parse().ok()))
            .unwrap_or(1500),
    )
}

fn term(w: &mut World) -> &mut Term {
    w.quick_start.term.as_mut().expect("a terminal was started")
}

/// The scenario's environment, as its commands get it.
fn env_of(w: &World) -> Vec<(String, String)> {
    w.common.env.clone()
}

/// `ctxloom args` in the project with the scenario's environment, not
/// recorded (the harness looking, not Alice).
fn look(w: &World, args: &[&str]) -> crate::tests::Ran {
    let env = env_of(w);
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    w.common.project.run_with(&env, args)
}

/// The harp of the session titled `title`, if one is listed.
fn session_titled(w: &World, title: &str) -> Option<String> {
    let listed = look(w, &["session", "list", "--ended", "--format", "json"]);
    if listed.code != 0 {
        return None;
    }
    let rows: Value = listed.json();
    rows["sessions"].as_array()?.iter().find_map(|row| {
        (row["title"].as_str() == Some(title))
            .then(|| row["name"].as_str()?.rsplit('/').next().map(str::to_string))
            .flatten()
    })
}

/// The entries of `harp`'s transcript of the arm `arm`, counted.
fn counted(lines: &[Value], arm: &str) -> usize {
    lines.iter().filter(|l| l.get(arm).is_some()).count()
}

// ---------------------------------------------------------------- Background

#[given(expr = "a pseudo-terminal of {int} columns and {int} rows")]
fn pseudo_terminal(w: &mut World, step: &Step, columns: u16, rows: u16) {
    in_step(step);
    // Not a skip: a build without a terminal ignores this feature's test,
    // and one run anyway has failed to run it.
    if let Some(why) = crate::tests::terminal::unavailable() {
        panic!("{why}");
    }
    w.quick_start.size = (columns, rows);
}

/// A directory, not yet a project, that her commands find from where she
/// types them (no `CTXLOOM_ROOT`); nothing is run to show it.
#[given("Alice's project is an empty directory")]
fn empty_project(w: &mut World, step: &Step) {
    in_step(step);
    w.common.project = crate::tests::library::Project::bare();
    w.common.set_env("CTXLOOM_ROOT", String::new());
}

// ---------------------------------------------------------------- the live lane

/// A program on the host's `PATH`, by name.
fn on_host_path(name: &str) -> Option<PathBuf> {
    files::search_path(&host_var("PATH").unwrap_or_default())
        .into_iter()
        .map(|dir| dir.join(name))
        .find(|path| files::program_exists(path))
}

/// The variable naming the claude token file: the lanes' convention
/// (`just test-container`; `claude_token_file` in ctxloom-compose's
/// tests/container_child.rs), reused here as it is.
const TOKEN_FILE_VARIABLE: &str = "CTXLOOM_LANE_CLAUDE_TOKEN_FILE";

/// Where the live run's token comes from.
enum TokenSource {
    /// `CLAUDE_CODE_OAUTH_TOKEN` in the environment: its value.
    Env(String),
    /// The lanes' token file: its path, and its value (read only to be
    /// declared a secret).
    File(PathBuf, String),
}

/// The live run's token: `CLAUDE_CODE_OAUTH_TOKEN` when it is set, else the
/// file [`TOKEN_FILE_VARIABLE`] names, else
/// `~/.config/secrets/claude-oauth-token`; when neither has one, why, naming
/// the file it tried ([`token_from`]).
fn live_token() -> Result<TokenSource, String> {
    token_from(
        host_var("CLAUDE_CODE_OAUTH_TOKEN").and_then(|v| v.into_string().ok()),
        host_var(TOKEN_FILE_VARIABLE).map(PathBuf::from),
        host_var("HOME").map(PathBuf::from),
        |path| files::read(path).map_err(|e| e.to_string()),
    )
}

/// [`live_token`] from what the host holds: the variable's value, the file
/// [`TOKEN_FILE_VARIABLE`] names, the HOME, and how a file is read. Its
/// error names the file it tried and where that path came from (under a
/// ctxloom session HOME is remapped, so the default one may be missed).
fn token_from(
    env: Option<String>,
    named: Option<PathBuf>,
    home: Option<PathBuf>,
    read: impl Fn(&std::path::Path) -> Result<String, String>,
) -> Result<TokenSource, String> {
    if let Some(set) = env.filter(|t| !t.trim().is_empty()) {
        return Ok(TokenSource::Env(set));
    }
    let (file, from) = match (named, home) {
        (Some(file), _) => (file, format!("named by {TOKEN_FILE_VARIABLE}")),
        (None, Some(home)) => (
            home.join(".config/secrets/claude-oauth-token"),
            format!(
                "the default, under HOME={}; set {TOKEN_FILE_VARIABLE} if that is not your own home",
                home.display()
            ),
        ),
        (None, None) => {
            return Err(format!(
                "CLAUDE_CODE_OAUTH_TOKEN is not set, and neither {TOKEN_FILE_VARIABLE} nor HOME is, so no token file was tried"
            ))
        }
    };
    let said = |why: &str| {
        format!(
            "CLAUDE_CODE_OAUTH_TOKEN is not set, and the token file {} ({from}) {why}",
            file.display()
        )
    };
    match read(&file) {
        Err(e) => Err(said(&format!("could not be read: {e}"))),
        Ok(text) if text.trim().is_empty() => Err(said("is empty")),
        Ok(text) => Ok(TokenSource::File(file, text.trim().to_string())),
    }
}

/// Her home config: the claude-code engine's token by ctxloom's own auth
/// mapping (`engines.claude-code.auth`, the `subscription` type's
/// `CLAUDE_CODE_OAUTH_TOKEN`, from `source`: a `${file:...}` or `${env:...}`
/// template), and the engine's environment, which every session of every
/// agent carries (the interview's and, after the restart, the configured
/// session's): `ANTHROPIC_MODEL` when `model` names one, and always
/// `DISABLE_AUTOUPDATER=1`.
///
/// The agent under test does not change itself during the test: Claude
/// Code's auto-updater is off (`DISABLE_AUTOUPDATER`, "Set to `1` to disable
/// automatic background updates", https://code.claude.com/docs/en/env-vars).
/// A live run once had it install an update mid-scenario, the same run
/// whose message was typed and never sent (2026-12-07).
fn home_config(source: &str, model: Option<&str>) -> String {
    let mut config = format!(
        "schema_version: 11\nengines:\n  claude-code:\n    auth:\n      use: subscription\n      subscription:\n        env:\n          CLAUDE_CODE_OAUTH_TOKEN: \"{source}\"\n"
    );
    config.push_str("    env:\n      DISABLE_AUTOUPDATER: \"1\"\n");
    if let Some(model) = model {
        config.push_str(&format!("      ANTHROPIC_MODEL: \"{model}\"\n"));
    }
    config
}

#[given("Alice has a Claude Code token, and has asked for the live run")]
fn live(w: &mut World, step: &Step) {
    in_step(step);
    if host_var(LIVE_VARIABLE).is_none_or(|v| v != "1") {
        panic!(
            "{}the @live lane is off: it runs a real Claude Code only when {LIVE_VARIABLE}=1 asks for it",
            files::UNSUPPORTED
        );
    }
    // Asked for, the live run is a failure without its token, never a skip.
    let token = live_token().unwrap_or_else(|why| {
        panic!(
            "the @live lane was asked for ({LIVE_VARIABLE}=1) and has no Claude Code token: {why}. Set CLAUDE_CODE_OAUTH_TOKEN, or keep one in a file (mode 0600, from `claude setup-token`) that {TOKEN_FILE_VARIABLE} names"
        )
    });
    // Declared to the recorder (and, at the start, to the terminal) before
    // anything runs; it reaches Claude Code through ctxloom's own auth
    // mapping, never through a file of the test's.
    let source = match token {
        TokenSource::Env(value) => {
            w.common.set_env("CLAUDE_CODE_OAUTH_TOKEN", value);
            "${env:CLAUDE_CODE_OAUTH_TOKEN}".to_string()
        }
        TokenSource::File(path, value) => {
            gherkin_cast::env_set("CLAUDE_CODE_OAUTH_TOKEN", &value);
            w.quick_start.secrets.push(value);
            format!("${{file:{}}}", path.display())
        }
    };
    let claude = on_host_path("claude").expect("a live run needs `claude` on PATH");
    let cargo = on_host_path("cargo").expect("a live run needs `cargo` on PATH");
    // Her tools, and no companion this machine happens to have (a first init
    // offers each it finds): a directory of her programs, first.
    let bin = w.common.project.home().join("bin");
    for (name, real) in [("claude", &claude), ("cargo", &cargo)] {
        files::put_program(
            bin.join(name),
            &format!("exec '{}' \"$@\"\n", real.display()),
        );
    }
    w.common
        .set_env("PATH", files::path_without_shipped_companions(&[bin]));
    // rustup and cargo keep their data under the real home, not the test's.
    let real_home = PathBuf::from(host_var("HOME").unwrap_or_default());
    for (name, below) in [("RUSTUP_HOME", ".rustup"), ("CARGO_HOME", ".cargo")] {
        let value = host_var(name)
            .map(PathBuf::from)
            .unwrap_or_else(|| real_home.join(below));
        w.common.set_env(name, value.display().to_string());
    }
    // Haiku for every session, the interview's too, in her own config: the
    // engine's environment (`engines.claude-code.env`), which every agent's
    // launch carries. An agent's own model in her home config is no pin
    // here: init writes the project's agents, and the home's
    // `agents.<name>.engine.claude-code.model` does not reach them (seen:
    // its source stays `default`).
    w.common.project.write_home(
        ".ctxloom/config.yaml",
        &home_config(&source, Some(LIVE_MODEL)),
    );
    // Claude Code's own first-run choice, made as she would have made it.
    w.common
        .project
        .write_home(".claude/settings.json", "{\n  \"theme\": \"dark\"\n}\n");
}

// ---------------------------------------------------------------- the stand-in

/// The stand-in: records each launch's arguments, a `--- launch` line
/// first, and exits 0.
const STAND_IN: &str = r#"log="$(dirname "$0")/launches"
printf -- '--- launch\n' >> "$log"
if [ -n "${CLAUDE_CODE_OAUTH_TOKEN:-}" ] && [ "$CLAUDE_CODE_OAUTH_TOKEN" = "$(cat "$(dirname "$0")/../secrets/claude-oauth-token")" ]; then
  echo 'token: from the file' >> "$log"
else
  echo 'token: not the file'"'"'s' >> "$log"
fi
for a in "$@"; do printf '%s\n' "$a" >> "$log"; done
exit 0
"#;

#[given("Alice's assistant is a stand-in for Claude Code that exits at once")]
fn stand_in(w: &mut World, step: &Step) {
    in_step(step);
    let bin = w.common.project.home().join("bin");
    files::put_program(bin.join("claude"), STAND_IN);
    w.quick_start.launches = Some(bin.join("launches"));
    w.common
        .set_env("PATH", files::path_without_shipped_companions(&[bin]));
}

/// The general bundles a first init puts in the default profile.
const GENERAL_BUNDLES: [&str; 3] = ["conduct", "code-quality", "ai-coding-general"];

/// ctxloom-default's address, as init registers it.
const DEFAULT_REMOTE: &str = "https://github.com/ctxloom/ctxloom-default";

/// A local repository holding ctxloom-default's general bundles, each one
/// fragment, served at its address by the home's git configuration
/// (`url.<fixture>.insteadOf`): init clones it as it would the real one,
/// and nothing reaches the network.
#[given("git reaches a local stand-in for ctxloom-default")]
fn local_default_remote(w: &mut World, step: &Step) {
    use crate::tests::deps::git_in;
    in_step(step);
    let root = w.common.project.home().join("ctxloom-default");
    let (bare, work) = (root.join("repository.git"), root.join("work"));
    files::mkdirs(&root);
    git_in(
        &root,
        &["init", "-q", "--bare", "-b", "main", "repository.git"],
    );
    git_in(&root, &["init", "-q", "-b", "main", "work"]);
    for bundle in GENERAL_BUNDLES {
        let tree = format!(".ctxloom/content/bundles/v2/{bundle}");
        files::put(
            work.join(format!("{tree}/bundle.yaml")),
            "schema_version: 4\nversion: 1.0.0\n",
        );
        files::put(
            work.join(format!("{tree}/fragments/{bundle}.md")),
            format!("The {bundle} stand-in.\n"),
        );
    }
    git_in(&work, &["add", "-A"]);
    git_in(&work, &["commit", "-q", "-m", "seed"]);
    git_in(
        &work,
        &["push", "-q", bare.to_str().expect("utf-8"), "main"],
    );
    let home = w.common.project.home();
    let held = files::read(home.join(".gitconfig")).unwrap_or_default();
    w.common.project.write_home(
        ".gitconfig",
        &format!(
            "{held}[url \"{}\"]\n\tinsteadOf = {DEFAULT_REMOTE}.git\n\tinsteadOf = {DEFAULT_REMOTE}\n",
            files::file_url(&bare)
        ),
    );
}

/// A fixture token (no credential) in a file of her home, and her config
/// giving it to the claude-code engine by ctxloom's own auth mapping, as
/// the live run gives the real one: nothing in the environment.
#[given("Alice's ctxloom config gives Claude Code its token from a file")]
fn token_from_file(w: &mut World, step: &Step) {
    in_step(step);
    const FIXTURE: &str = "acceptance-fixture-not-real-token"; // gitleaks:allow
    let file = w.common.project.home().join("secrets/claude-oauth-token");
    files::put(&file, format!("{FIXTURE}\n"));
    gherkin_cast::env_set("CLAUDE_CODE_OAUTH_TOKEN", FIXTURE);
    w.quick_start.secrets.push(FIXTURE.to_string());
    w.common.project.write_home(
        ".ctxloom/config.yaml",
        &home_config(&format!("${{file:{}}}", file.display()), None),
    );
}

#[then("each launch was given the token from that file")]
fn each_launch_given_the_file_token(w: &mut World, step: &Step) {
    in_step(step);
    let log = w.quick_start.launches.as_ref().expect("a stand-in");
    let text = files::read(log).unwrap_or_default();
    let launches: Vec<&str> = text.split("--- launch\n").skip(1).collect();
    assert!(!launches.is_empty(), "no launch: {text}");
    for launch in launches {
        assert!(
            launch.starts_with("token: from the file\n"),
            "a launch was not given the file's token: {}",
            launch.lines().next().unwrap_or_default()
        );
    }
}

#[then("the stand-in was started twice: for the interview, then for her configured session")]
fn stand_in_started_twice(w: &mut World, step: &Step) {
    in_step(step);
    let log = w.quick_start.launches.as_ref().expect("a stand-in");
    let text = files::read(log).unwrap_or_default();
    let launches: Vec<&str> = text.split("--- launch\n").skip(1).collect();
    assert_eq!(launches.len(), 2, "{text}");
    assert!(
        launches[0].contains("setup interview"),
        "the first launch is not the interview: {}",
        launches[0]
    );
    assert!(
        !launches[1].contains("setup interview"),
        "the restart was handed the interview again: {}",
        launches[1]
    );
}

// ---------------------------------------------------------------- the terminal

/// Her shell's prompt: fixed and plain, so no path or name of the machine
/// running the test is drawn.
const PROMPT: &str = "$ ";

/// How long her shell may take to come back to its prompt after init.
fn prompt_limit() -> Duration {
    seconds("CTXLOOM_INIT_SECS", 180)
}

/// Her shell: `sh -i` in her project, with the environment her `ctxloom`
/// would get (her temporary HOME, the scenario's variables), the directory
/// of the `ctxloom` under test first on its `PATH`, and [`PROMPT`]. Nothing
/// of the real user's shell reaches it: the terminal passes on no variable
/// it is not given, `ENV` (the file an interactive `sh` reads) is not among
/// them, and an `sh` that is not a login shell reads no profile.
fn shell(w: &World) -> std::process::Command {
    let env = env_of(w);
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let ctxloom = w.common.project.command_with(&env, &[]);
    let program = PathBuf::from(ctxloom.get_program());
    let dir = program.parent().expect("ctxloom's directory").to_path_buf();
    let mut command = std::process::Command::new("sh");
    command.arg("-i");
    for (name, value) in ctxloom.get_envs() {
        if let Some(value) = value {
            command.env(name, value);
        }
    }
    let path = ctxloom
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(ToOwned::to_owned))
        .unwrap_or_default();
    let mut paths = vec![dir];
    paths.extend(files::search_path(&path));
    command
        .env("PATH", std::env::join_paths(paths).expect("a PATH"))
        .env("PS1", PROMPT)
        .env_remove("ENV");
    if let Some(cwd) = ctxloom.get_current_dir() {
        command.current_dir(cwd);
    }
    command
}

/// Wait for her shell's prompt, with nothing typed after it.
fn at_the_prompt(w: &mut World, within: Duration) {
    term(w).expect_cursor_row(PROMPT.trim_end(), within);
}

/// Her shell is started on the terminal, and at its prompt she types the
/// line and presses Enter: the command runs as one typed at a terminal
/// does, its own `$ <line>` on the screen.
#[when(expr = "Alice runs {string} at the terminal")]
fn runs_at_terminal(w: &mut World, step: &Step, line: String) {
    in_step(step);
    let words = crate::tests::gherkin_common::split(&line);
    assert_eq!(words.first().map(String::as_str), Some("ctxloom"), "{line}");
    let started = Term::start(&shell(w), w.quick_start.size);
    let secrets: Vec<String> = w
        .common
        .env
        .iter()
        .filter(|(name, _)| names_a_credential(name))
        .map(|(_, value)| value.clone())
        .chain(w.quick_start.secrets.iter().cloned())
        .collect();
    started.secrets(&secrets);
    w.quick_start.term = Some(started);
    at_the_prompt(w, Duration::from_secs(30));
    term(w).send(&line);
    // Her keys, echoed by the terminal after the prompt, before Enter.
    term(w).expect(&format!("{PROMPT}{line}"), Duration::from_secs(30));
    term(w).quiet(Duration::from_millis(300), Duration::from_secs(30));
    term(w).enter();
}

/// Whether a screen row is one of init's questions: it ends with the
/// suggestion offered, `[...]`.
fn is_question(row: &str) -> bool {
    row.trim_end().ends_with(']')
}

#[when("she presses Enter at each of init's questions")]
fn enter_at_each_question(w: &mut World, step: &Step) {
    in_step(step);
    let deadline = Instant::now() + seconds("CTXLOOM_INIT_SECS", 180);
    let quiet = Duration::from_millis(500);
    loop {
        term(w).quiet(quiet, Duration::from_secs(60));
        assert!(
            !term(w).closed(),
            "init ended before its interview\n{}",
            term(w).dump("a question")
        );
        let row = term(w).cursor_row();
        if row.contains(RESTART) || term(w).screen().contains(RESTART) {
            break;
        }
        if is_question(&row) {
            w.quick_start.questions.push(row);
            if w.quick_start.questions.len() > 20 {
                let dump = term(w).dump("the interview");
                panic!(
                    "init asked more than 20 questions: {:#?}\n{dump}",
                    w.quick_start.questions
                );
            }
            term(w).enter();
            continue;
        }
        // Not a question: init is working, or the interview has begun.
        if session_titled(w, INTERVIEW_TITLE).is_some() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "init neither asked nor launched the interview\n{}",
            term(w).dump("a question or the interview")
        );
        std::thread::sleep(Duration::from_millis(500));
    }
    assert!(
        !w.quick_start.questions.is_empty(),
        "init asked nothing at a terminal\n{}",
        term(w).dump("a question")
    );
}

/// Wait for the session titled `title` to be listed; it is the one Claude
/// Code runs now, none of its turns waited for yet.
fn opened(w: &mut World, title: &str) {
    let deadline = Instant::now() + Duration::from_secs(120);
    let harp = loop {
        if let Some(harp) = session_titled(w, title) {
            break harp;
        }
        assert!(
            Instant::now() < deadline,
            "no session titled {title:?} was listed\n{}",
            term(w).dump(title)
        );
        std::thread::sleep(Duration::from_millis(500));
    };
    w.quick_start.session = Some(harp);
    w.quick_start.turns = 0;
    w.quick_start.failed = 0;
}

#[then("Claude Code opens on ctxloom's setup interview")]
fn interview_opens(w: &mut World, step: &Step) {
    in_step(step);
    opened(w, INTERVIEW_TITLE);
}

#[then("Claude Code opens again, in her configured session")]
fn configured_opens(w: &mut World, step: &Step) {
    in_step(step);
    opened(w, CONFIGURED_TITLE);
    // No prompt opens it: it is ready when it has drawn its input box
    // ([`has_opened`]) and fallen quiet. Quiet alone is no opening: the
    // session is listed before Claude Code draws anything, and the
    // terminal can be silent for longer than the settle in between, so a
    // message was once typed before Claude Code read keys, its Enter lost
    // (live3.log, 2026-12-07).
    term(w).wait_for(
        "Claude Code's input box",
        Duration::from_secs(120),
        has_opened,
    );
    let settle = settle();
    term(w).quiet(settle, Duration::from_secs(120));
}

/// Claude Code's question before a tool runs that its permissions do not
/// already allow; Enter takes its first answer, yes.
const PERMISSION_ASKED: &str = "Do you want to proceed?";

/// The foot of Claude Code's question form (its AskUserQuestion tool): a
/// turn that shows it waits on her, and ends no turn until she answers.
/// Its own words, not "Esc to cancel", which a permission prompt's foot
/// says too (as the passing live run's cast drew them, 2026-12-07:
/// `Enter to select · Tab/Arrow keys to navigate · Esc to cancel`).
const QUESTION_FORM: &str = "Tab/Arrow keys to navigate";

/// What Claude Code's screen is waiting on her for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    /// A permission prompt ([`PERMISSION_ASKED`]).
    Permission,
    /// Its question form ([`QUESTION_FORM`]).
    Question,
    /// Neither.
    Neither,
}

/// What `screen` shows: a screen holding [`PERMISSION_ASKED`] is a
/// permission prompt, whatever else it holds.
fn shown(screen: &str) -> Shown {
    if screen.contains(PERMISSION_ASKED) {
        Shown::Permission
    } else if screen.contains(QUESTION_FORM) {
        Shown::Question
    } else {
        Shown::Neither
    }
}

/// The text of Claude Code's input box: the rows between the screen's
/// last two rules (rows of `\u{2500}` alone), its `\u{276f}` taken off and
/// its rows joined by single spaces; none when the screen has no two rules.
fn input_box(screen: &str) -> Option<String> {
    let rows: Vec<&str> = screen.lines().collect();
    let rules: Vec<usize> = (0..rows.len()).filter(|&i| is_rule(rows[i])).collect();
    let [.., top, bottom] = rules[..] else {
        return None;
    };
    let text = rows[top + 1..bottom].join(" ");
    let text = text.trim_start();
    let text = text.strip_prefix('\u{276f}').unwrap_or(text);
    Some(text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// A rule of Claude Code's screen: a row of `\u{2500}` alone, as wide as a
/// box is (the input box's are the terminal's width).
fn is_rule(row: &str) -> bool {
    let row = row.trim();
    row.chars().count() >= 20 && row.chars().all(|c| c == '\u{2500}')
}

/// Whether Claude Code has opened on the screen: its own (alternate)
/// screen is up and its input box ([`input_box`]) is drawn on it. Its
/// first frames, the banner alone, are not yet an opening; nor is a box on
/// her shell's screen, left by a Claude Code that has exited.
fn has_opened(screen: &vt100::Screen) -> bool {
    if !screen.alternate_screen() {
        return false;
    }
    let (_, columns) = screen.size();
    let text = screen.rows(0, columns.get()).collect::<Vec<_>>().join("\n");
    input_box(&text).is_some()
}

/// How many of the transcript's `prompt` entries are `message`, its
/// whitespace aside: a message Claude Code took (its UserPromptSubmit,
/// which ctxloom records), whatever the screen shows.
fn prompts_of(lines: &[Value], message: &str) -> usize {
    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let message = words(message);
    lines
        .iter()
        .filter_map(|line| line.get("prompt")?.get("text")?.as_str())
        .filter(|text| words(text) == message)
        .count()
}

/// What a wait on the agent came to.
#[derive(Debug, PartialEq, Eq)]
enum Waited {
    /// Its transcript recorded a turn's end.
    TurnEnded,
    /// It put a question form on the screen.
    Asked,
}

/// Approve each permission Claude Code asks for (Enter: its first answer,
/// yes) until its turn ends, or, when `stop_at_a_question`, until it shows
/// a question form; a failed turn, or a wait past [`turn_limit`], panics
/// with the screen.
fn approve_until(w: &mut World, stop_at_a_question: bool) -> Waited {
    let harp = w.quick_start.session.clone().expect("a session is open");
    let deadline = Instant::now() + turn_limit();
    let mut last_look: Option<Instant> = None;
    let waited = loop {
        // A marker seen decides nothing until the screen has fallen quiet
        // and been read again: a read taken mid-redraw may hold a prompt's
        // foot without its head.
        let mut seen = shown(&term(w).screen());
        if seen != Shown::Neither {
            term(w).quiet(Duration::from_millis(300), Duration::from_secs(30));
            seen = shown(&term(w).screen());
        }
        if seen == Shown::Permission {
            term(w).enter();
            // Until the question is gone, so one ask is answered once.
            term(w).wait_for(
                "the permission question to close",
                Duration::from_secs(30),
                |screen| !screen.contents().contains(PERMISSION_ASKED),
            );
            continue;
        }
        if seen == Shown::Question {
            if stop_at_a_question {
                break Waited::Asked;
            }
            let dump = term(w).dump("the turn's end");
            panic!("Claude Code asked her a question instead of ending its turn\n{dump}");
        }
        if last_look.is_none_or(|at| at.elapsed() >= Duration::from_secs(2)) {
            last_look = Some(Instant::now());
            let lines = super::capture::read_transcript(w, &harp);
            if counted(&lines, "turn_failed") > w.quick_start.failed {
                let dump = term(w).dump("the turn's end");
                panic!("the turn failed: {lines:#?}\n{dump}");
            }
            let ended = counted(&lines, "turn_end");
            if ended > w.quick_start.turns {
                w.quick_start.turns = ended;
                break Waited::TurnEnded;
            }
        }
        if Instant::now() >= deadline {
            let dump = term(w).dump("the turn's end");
            panic!(
                "the turn did not end within {}s\n{dump}",
                turn_limit().as_secs()
            );
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let settle = settle();
    term(w).quiet(settle, Duration::from_secs(120));
    waited
}

#[when("she approves each permission Claude Code asks for, until its turn ends")]
fn approves_until_turn_ends(w: &mut World, step: &Step) {
    in_step(step);
    approve_until(w, false);
}

/// The interview's opening turn asks her its questions in a form; one that
/// ends its turn instead is as good (she answers in her own words either
/// way).
#[when("she approves each permission Claude Code asks for, until it asks her a question")]
fn approves_until_asked(w: &mut World, step: &Step) {
    in_step(step);
    approve_until(w, true);
}

/// Esc closes Claude Code's question form, so she can answer in the prompt
/// in her own words.
#[when("she presses Esc, to answer in her own words")]
fn presses_esc(w: &mut World, step: &Step) {
    in_step(step);
    term(w).send("\u{1b}");
    term(w).wait_for(
        "the question form to close",
        Duration::from_secs(30),
        |screen| !screen.contents().contains(QUESTION_FORM),
    );
    let settle = settle();
    term(w).quiet(settle, Duration::from_secs(60));
    // The turn she interrupted is hers, not a failure, whatever it recorded.
    let harp = w.quick_start.session.clone().expect("a session is open");
    let lines = super::capture::read_transcript(w, &harp);
    w.quick_start.turns = counted(&lines, "turn_end");
    w.quick_start.failed = counted(&lines, "turn_failed");
}

#[when("she sends Claude Code:")]
fn sends(w: &mut World, step: &Step) {
    in_step(step);
    let text = doc(step);
    let message = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let harp = w.quick_start.session.clone().expect("a session is open");
    let before = prompts_of(&super::capture::read_transcript(w, &harp), &message);
    term(w).send(&message);
    term(w).quiet(Duration::from_millis(300), Duration::from_secs(30));
    term(w).enter();
    // Sent when the session's transcript records it as a prompt
    // ([`prompts_of`]): Claude Code took it and its turn began. No read of
    // the screen says so: a box read empty while Claude Code was still
    // starting once passed a message that was never sent (live3.log,
    // 2026-12-07). One Enter only: a lost one is reported here, never
    // hidden by a second.
    let limit = Duration::from_secs(30);
    let deadline = Instant::now() + limit;
    loop {
        let lines = super::capture::read_transcript(w, &harp);
        if prompts_of(&lines, &message) > before {
            break;
        }
        if Instant::now() >= deadline {
            let dump = term(w).dump("the message to be sent");
            panic!(
                "the message was typed and Enter pressed, but it was never sent: the session's transcript records no such prompt after {}s: {lines:#?}\n{dump}",
                limit.as_secs()
            );
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[when(expr = "she types {string} and presses Enter")]
fn types_and_enter(w: &mut World, step: &Step, text: String) {
    in_step(step);
    term(w).send(&text);
    term(w).quiet(Duration::from_millis(300), Duration::from_secs(30));
    term(w).enter();
}

#[then(expr = "init asks {string}")]
fn init_asks(w: &mut World, step: &Step, question: String) {
    in_step(step);
    term(w).expect(&question, Duration::from_secs(120));
}

#[when("she presses Enter")]
fn presses_enter(w: &mut World, step: &Step) {
    in_step(step);
    term(w).enter();
}

/// init has ended when her shell draws its prompt again.
#[then("init exits, and her shell's prompt is back")]
fn init_exits(w: &mut World, step: &Step) {
    in_step(step);
    at_the_prompt(w, prompt_limit());
}

/// She has typed `exit`: a shell's `exit` with no code exits with the last
/// command's, init's. The terminal's session ends here, and is recorded.
#[then(expr = "her shell exits with init's exit code, {int}")]
fn shell_exits(w: &mut World, step: &Step, code: i32) {
    in_step(step);
    let exited = term(w).exit(Duration::from_secs(60));
    let dump = term(w).dump("its end");
    assert_eq!(exited, Some(code), "{dump}");
    assert!(
        !term(w).leaked(),
        "a declared secret was drawn on the screen"
    );
    // The terminal's session, on its own timeline.
    let (started, log) = term(w).session();
    let size = term(w).size();
    let dir = w.common.project.dir().display().to_string();
    let home = w.common.project.home().display().to_string();
    gherkin_cast::session(started, &log, size, &dir, &home);
}

// ---------------------------------------------------------------- the checks

#[then(expr = "{string} succeeds and prints no {string}")]
fn succeeds_without(w: &mut World, step: &Step, script: String, word: String) {
    in_step(step);
    let ran = w.common.run_shell(&script);
    assert_eq!(ran.code, 0, "{}", ran.said());
    let said = format!("{}{}", ran.stdout, ran.stderr);
    assert!(!said.contains(&word), "{script} printed {word:?}: {said}");
}

#[then(expr = "{string} prints nothing")]
fn prints_nothing(w: &mut World, step: &Step, script: String) {
    in_step(step);
    let ran = w.common.run_shell(&script);
    let said = format!("{}{}", ran.stdout, ran.stderr);
    assert!(said.trim().is_empty(), "{script} printed: {said}");
}

#[then(expr = "{string} lists the interview and her configured session")]
fn lists_both(w: &mut World, step: &Step, script: String) {
    in_step(step);
    let ran = w.common.run_shell(&script);
    assert_eq!(ran.code, 0, "{}", ran.said());
    for title in [INTERVIEW_TITLE, CONFIGURED_TITLE] {
        assert!(
            session_titled(w, title).is_some(),
            "no session titled {title:?}: {}",
            ran.said()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_file(_: &std::path::Path) -> Result<String, String> {
        Err("No such file or directory".to_string())
    }

    /// A token in the environment variable is used before any token file is looked at.
    #[test]
    fn the_token_variable_comes_first() {
        let got = token_from(Some("t".into()), None, Some("/h".into()), no_file);
        assert!(matches!(got, Ok(TokenSource::Env(t)) if t == "t"));
    }

    /// With no token set, a missing default token file is reported by its full path under HOME, with the HOME it used and the read error.
    #[test]
    fn a_missing_default_token_file_is_named_with_the_home_it_was_under() {
        let Err(why) = token_from(Some("  ".into()), None, Some("/remapped".into()), no_file)
        else {
            panic!("no token, yet one was found");
        };
        assert!(
            why.contains("/remapped/.config/secrets/claude-oauth-token"),
            "{why}"
        );
        assert!(why.contains("HOME=/remapped"), "{why}");
        assert!(why.contains("No such file"), "{why}");
    }

    /// A token file named by its variable that holds only whitespace is reported by path and variable as empty.
    #[test]
    fn an_empty_named_token_file_is_named_and_said_empty() {
        let Err(why) = token_from(None, Some("/x/token".into()), Some("/h".into()), |_| {
            Ok("\n".to_string())
        }) else {
            panic!("an empty file is no token");
        };
        assert!(why.contains("/x/token"), "{why}");
        assert!(why.contains(TOKEN_FILE_VARIABLE), "{why}");
        assert!(why.contains("is empty"), "{why}");
    }

    /// A token file's value is trimmed and reported with the file it came from.
    #[test]
    fn a_token_file_gives_its_trimmed_value() {
        let got = token_from(None, Some("/x/token".into()), None, |_| Ok("abc\n".into()));
        assert!(
            matches!(got, Ok(TokenSource::File(p, v)) if p == std::path::Path::new("/x/token") && v == "abc")
        );
    }

    /// A line ending in a bracketed suggestion is a question; progress text and an empty line are not.
    #[test]
    fn a_question_ends_with_its_suggestion() {
        assert!(is_question("Where do session outputs go? [ctxloom/]"));
        assert!(is_question("Keep it? [Y/n] "));
        assert!(!is_question("Cloning ctxloom-default..."));
        assert!(!is_question(""));
    }

    /// The foot of a permission prompt, as the failed live run's screen
    /// showed it (2026-12-07), and as the passing run's cast drew it.
    const PERMISSION_FOOT: &str =
        " Esc to cancel \u{b7} Tab to amend \u{b7} ctrl+x r to report unwanted prompt";

    /// A permission prompt, whole: from the failed live run's screen
    /// (2026-12-07).
    const PERMISSION_SCREEN: &str = "\
\u{25cf} Inspecting remote, searching and bundle command help and bundle list
 Bash command
 Inspect remote, search and bundle command help and bundle list

 Do you want to proceed?
 \u{276f} 1. Yes
   2. Yes, and don't ask again for ctxloom remote *, ctxloom search *, and ctxloom bundle *
   3. Yes, and switch to auto mode \u{b7} auto mode handles these prompts for you
   4. No

 Esc to cancel \u{b7} Tab to amend \u{b7} ctrl+x r to report unwanted prompt
";

    /// The question form (Claude Code's AskUserQuestion), from the passing
    /// live run's cast, rendered (2026-12-07), its options shortened.
    const QUESTION_SCREEN: &str = "\
\u{2190}  \u{2610} Stack  \u{2610} Models  \u{2610} Env model  \u{2610} Companions  \u{2714} Submit  \u{2192}

\u{2502} What stack will this project use? The directory has no code yet, so I can't detect it.

\u{276f} 1. Not decided yet (Recommended)
  2. Go
  5. Type something.
  6. Chat about this

Enter to select \u{b7} Tab/Arrow keys to navigate \u{b7} Esc to cancel
";

    /// A whole permission prompt on screen is recognised as one.
    #[test]
    fn a_permission_prompt_is_one_whatever_its_foot_says() {
        assert_eq!(shown(PERMISSION_SCREEN), Shown::Permission);
    }

    /// Claude Code's question form on screen is recognised as a question, not a permission prompt.
    #[test]
    fn the_question_form_is_a_question() {
        assert_eq!(shown(QUESTION_SCREEN), Shown::Question);
    }

    /// A read taken mid-redraw: the permission prompt's foot drawn, its
    /// head not yet. It is no question form.
    #[test]
    fn a_half_drawn_permission_prompt_is_no_question() {
        let half = format!("\u{25cf} Inspecting remote\n\n{PERMISSION_FOOT}\n");
        assert_eq!(shown(&half), Shown::Neither);
    }

    /// A screen showing ordinary tool output is neither a permission prompt nor a question.
    #[test]
    fn a_screen_with_neither_shows_neither() {
        assert_eq!(
            shown("\u{25cf} Web Search(\"x\")\n  \u{23bf}  Did 1 search in 7s\n"),
            Shown::Neither
        );
    }

    /// The message of j003000's configured session.
    const HELLO: &str = "Create a hello-world Rust project in the directory hello whose src/main.rs has the line use std::collections::HashMap; and never uses it, so that cargo build prints a warning. Build it, then fix the warning and build it again.";

    /// Typed, its Enter lost: the screen of the failed live run of
    /// 2026-12-07 (live2.log), its blank rows dropped.
    const TYPED_SCREEN: &str = "\
 \u{2590}\u{259b}\u{2588}\u{2588}\u{2588}\u{259b}\u{2588}   Claude Code v2.1.337
\u{259d}\u{259c}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2580}  Haiku 5.5 \u{b7} Claude API
 \u{259d}\u{259d}   \u{259d}\u{259d}   /tmp/.tmpsQMEyU/project

  Fable 5.2 is here for your longest and toughest coding tasks. It draws down usage faster than Opus
  5.5. Switch with /model.

                                                            \u{2714} Update installed \u{b7} Restart to update
\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}
\u{276f} Create a hello-world Rust project in the directory hello whose src/main.rs has the line use
  std::collections::HashMap; and never uses it, so that cargo build prints a warning. Build it,
  then fix the warning and build it again.
\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}
  Haiku 5.5 \u{2502} \u{2301} tidal-dingy-tanning
  \u{23f5}\u{23f5} accept edits on (shift+tab to cycle)
";

    /// Sent: the passing live run's cast, rendered 0.4 s after its Enter
    /// (2026-12-07). The message is above, in the conversation; the box is
    /// empty.
    const SENT_SCREEN: &str = "\
 \u{2590}\u{259b}\u{2588}\u{2588}\u{2588}\u{259b}\u{2588}   Claude Code v2.1.337
\u{259d}\u{259c}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2580}  Haiku 5.5 \u{b7} Claude API
 \u{259d}\u{259d}   \u{259d}\u{259d}   /home/you/project
  Fable 5.2 is here for your longest and toughest coding tasks. It draws down usage faster than Opus
  5.5. Switch with /model.
\u{276f} Create a hello-world Rust project in the directory hello whose src/main.rs has the line use
  std::collections::HashMap; and never uses it, so that cargo build prints a warning. Build it,
  then fix the warning and build it again.
\u{273b} Topsy-turvying\u{2026}
                                                                                \u{25d0} medium \u{b7} /effort
\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}
\u{276f}
\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}
  Haiku 5.5 \u{2502} $0.00 \u{2502} \u{2301} unguided-rectal-grazing
  \u{23f5}\u{23f5} accept edits on (shift+tab to cycle) \u{b7} esc to interrupt \u{b7} \u{2190} for agents
";

    /// `screen`'s rows drawn on a terminal of j003000's size, as Claude
    /// Code draws them: on its alternate screen when `alternate`.
    fn drawn(screen: &str, alternate: bool) -> vt100::Parser {
        let size = |n: u16| std::num::NonZeroU16::new(n).expect("a size");
        let mut parser = vt100::Parser::new(size(40), size(100), 0);
        if alternate {
            parser.process(b"\x1b[?1049h\x1b[H");
        }
        parser.process(screen.replace('\n', "\r\n").as_bytes());
        parser
    }

    /// Claude Code counts as open once its input box is drawn on its alternate screen, empty or typed into.
    #[test]
    fn claude_code_has_opened_when_its_input_box_is_drawn() {
        assert!(has_opened(drawn(SENT_SCREEN, true).screen()));
        assert!(has_opened(drawn(TYPED_SCREEN, true).screen()));
    }

    /// Its first frames: the banner, no input box yet. A key typed now is
    /// typed before Claude Code reads keys (live3.log, 2026-12-07).
    #[test]
    fn claude_code_starting_has_not_opened() {
        let banner =
            "\n \u{2590}\u{259b}\u{2588}\u{2588}\u{2588}\u{259b}\u{2588}   Claude Code v2.1.337\n";
        assert!(!has_opened(drawn(banner, true).screen()));
        assert!(!has_opened(drawn("", true).screen()));
    }

    /// Before the restart's Claude Code draws, the terminal shows her
    /// shell's screen (init's own output): whatever it holds, no Claude
    /// Code has opened on it; nor once Claude Code has left its screen.
    #[test]
    fn a_box_off_claude_codes_screen_is_not_an_opening() {
        assert!(!has_opened(drawn(SENT_SCREEN, false).screen()));
        let mut left = drawn(SENT_SCREEN, true);
        left.process(b"\x1b[?1049l");
        assert!(!has_opened(left.screen()));
    }

    /// A prompt entry of a session's transcript, as `read_transcript`
    /// gives it.
    fn prompt(text: &str) -> Value {
        serde_json::json!({"prompt": {"prompt_id": "p1", "text": text}})
    }

    /// A message that was sent is found once among the transcript's prompts, beside other entries.
    #[test]
    fn a_message_sent_is_a_prompt_of_the_transcript() {
        let lines = vec![
            prompt("Take every default"),
            serde_json::json!({"turn_end": {"prompt_id": "p1"}}),
            prompt(HELLO),
        ];
        assert_eq!(prompts_of(&lines, HELLO), 1);
    }

    /// Claude Code keeps the message as typed; it is the same message
    /// however its whitespace runs.
    #[test]
    fn a_prompt_is_the_message_whatever_its_whitespace() {
        let wrapped = HELLO.replacen(' ', "\n", 3) + "\n";
        assert_eq!(prompts_of(&[prompt(&wrapped)], HELLO), 1);
    }

    /// Typed and never sent (live2.log, live3.log): no prompt recorded,
    /// whatever the screen showed.
    #[test]
    fn a_message_not_sent_is_no_prompt() {
        assert_eq!(prompts_of(&[], HELLO), 0);
        assert_eq!(prompts_of(&[prompt("Take every default")], HELLO), 0);
        assert_eq!(
            prompts_of(&[serde_json::json!({"words": {"text": HELLO}})], HELLO),
            0
        );
    }

    /// The input box is the text between the screen's last two horizontal rules: empty once sent, the whole message while typed.
    #[test]
    fn the_box_is_the_text_between_the_last_two_rules() {
        assert_eq!(input_box(SENT_SCREEN).as_deref(), Some(""));
        let typed = input_box(TYPED_SCREEN).expect("a box");
        assert!(
            typed.starts_with("Create a hello-world Rust project"),
            "{typed}"
        );
        assert!(typed.ends_with("build it again."), "{typed}");
    }

    /// A screen with no horizontal rules has no input box.
    #[test]
    fn a_screen_with_no_box_has_none() {
        assert_eq!(input_box("no rules here\n"), None);
    }

    /// The home config the journey writes turns Claude Code's auto-updater off with or without a model, and sets the model when given.
    #[test]
    fn every_claude_code_launch_has_its_auto_updater_off() {
        for model in [None, Some(LIVE_MODEL)] {
            let config = home_config("${env:CLAUDE_CODE_OAUTH_TOKEN}", model);
            assert!(
                config.contains("\n    env:\n      DISABLE_AUTOUPDATER: \"1\"\n"),
                "{config}"
            );
        }
        let config = home_config("x", Some(LIVE_MODEL));
        assert!(
            config.contains(&format!("      ANTHROPIC_MODEL: \"{LIVE_MODEL}\"\n")),
            "{config}"
        );
    }

    /// Transcript entries are counted by their arm, and an arm with none counts zero.
    #[test]
    fn the_entries_of_one_arm_are_counted() {
        let lines = vec![
            serde_json::json!({"prompt": {}}),
            serde_json::json!({"turn_end": {}}),
            serde_json::json!({"turn_end": {}}),
            serde_json::json!({"turn_failed": {}}),
        ];
        assert_eq!(counted(&lines, "turn_end"), 2);
        assert_eq!(counted(&lines, "turn_failed"), 1);
        assert_eq!(counted(&lines, "words"), 0);
    }
}
