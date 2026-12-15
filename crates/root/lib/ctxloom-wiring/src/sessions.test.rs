//! The mounted `session` and `hook` nouns.

use cli_support::Exit;
use std::sync::Arc;

use clap::Command;
use ctxloom_cli::{Call, Extension};
use presentation::{Catalog, Format};

use crate::commands::tests::{World, WorldCommands};
use crate::Commands;

fn commands() -> Commands {
    Commands::new(
        Arc::new(crate::fixtures::host_snapshot()),
        crate::fixtures::VERSION,
    )
}

/// Run `line` as the command line would: the nouns parsed, then handed over.
fn run(
    commands: &mut Commands,
    line: &[&str],
) -> Result<(u8, String, String), ctxloom_cli::Failure> {
    run_with(commands, "", line)
}

/// As [`run`], with `input` as the hook's payload (stdin, in the binary).
fn run_with(
    commands: &mut Commands,
    input: &str,
    line: &[&str],
) -> Result<(u8, String, String), ctxloom_cli::Failure> {
    let program = Command::new("ctxloom")
        .subcommand_required(true)
        .subcommands(commands.nouns());
    let matches = program
        .try_get_matches_from(std::iter::once("ctxloom").chain(line.iter().copied()))
        .unwrap();
    let noun = matches.subcommand_name().unwrap().to_string();
    let call = Call::with_globals(
        &matches,
        Some(Format::Text),
        Format::Text,
        client_args::Flags::default(),
    );
    let catalog = Catalog::en_us(&[crate::EN_US]).unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let speaker = ctxloom_presentation::Speaker::new(call.format(), &catalog);
    let code = if noun == "hook" {
        commands.hook(input, &call, &speaker, &mut out, &mut err)?
    } else {
        commands.run(&noun, &call, &speaker, &mut out, &mut err)?
    };
    Ok((
        code.code(true),
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    ))
}

/// The command line mounts one visible `session` noun and a hidden `hook` noun, which engines call
/// and people do not.
#[test]
fn test_the_nouns_include_session_and_a_hidden_hook() {
    let nouns = commands().nouns();
    let find = |name: &str| nouns.iter().find(|n| n.get_name() == name).expect(name);
    assert!(!find("session").is_hide_set());
    assert!(find("hook").is_hide_set());
    assert_eq!(
        nouns.iter().filter(|n| n.get_name() == "session").count(),
        1
    );
}

/// A trust is given only on an explicit yes: a bare Enter is a no.
#[test]
fn test_only_y_or_yes_is_a_yes_to_trust() {
    for yes in ["y\n", "Y", " yes \n", "YES"] {
        assert!(super::said_yes(yes), "{yes:?}");
    }
    for no in ["", "\n", "n", "no", "yess", "sure"] {
        assert!(!super::said_yes(no), "{no:?}");
    }
}

/// An environment of `vars` alone.
fn env_of(vars: &[(&str, &str)]) -> process_env::EnvSnapshot {
    let base = crate::fixtures::host_snapshot();
    process_env::EnvSnapshot::from_parts(
        base.flavor(),
        Ok(base.temp_dir().to_path_buf()),
        base.temp_dir().to_path_buf(),
        vars.iter()
            .map(|(n, v)| (std::ffi::OsString::from(n), std::ffi::OsString::from(v)))
            .collect::<Vec<_>>(),
    )
}

/// A trust's actor is the login the environment says: USER, else LOGNAME, else Windows' USERNAME;
/// none said, empty.
#[test]
fn test_the_users_login_is_read_from_user_then_logname_then_username() {
    let login = |vars: &[(&str, &str)]| super::user_login(&env_of(vars));
    assert_eq!(
        login(&[("USER", "alice"), ("LOGNAME", "bob"), ("USERNAME", "carol")]),
        "alice"
    );
    assert_eq!(login(&[("LOGNAME", "bob"), ("USERNAME", "carol")]), "bob");
    assert_eq!(login(&[("USERNAME", "carol")]), "carol");
    assert_eq!(login(&[("USER", ""), ("LOGNAME", "bob")]), "bob");
    assert_eq!(login(&[]), "");
}

/// A bare `session` runs its default verb instead of printing usage, while a bare `hook` still
/// requires an argument.
#[test]
fn test_a_bare_session_is_its_default_verb_not_its_usage() {
    let noun = commands()
        .nouns()
        .into_iter()
        .find(|n| n.get_name() == "session")
        .unwrap();
    assert!(!noun.is_arg_required_else_help_set());
    assert!(noun.is_disable_help_subcommand_set());
    let hook = commands()
        .nouns()
        .into_iter()
        .find(|n| n.get_name() == "hook")
        .unwrap();
    assert!(hook.is_arg_required_else_help_set());
}

/// A misspelt session verb is refused at parse time as an invalid subcommand, and an engine's hook
/// accepts no verb but `execute`.
#[test]
fn test_an_unknown_session_verb_is_refused_by_the_parser_with_a_suggestion() {
    let program = Command::new("ctxloom").subcommands(commands().nouns());
    let refused = program
        .try_get_matches_from(["ctxloom", "session", "lisst"])
        .unwrap_err();
    assert_eq!(refused.kind(), clap::error::ErrorKind::InvalidSubcommand);
    let hook = Command::new("ctxloom")
        .subcommands(commands().nouns())
        .try_get_matches_from(["ctxloom", "hook", "claude-code", "nosuch"])
        .unwrap_err();
    // `execute` is the only verb of an engine's hook.
    assert_eq!(hook.kind(), clap::error::ErrorKind::UnknownArgument);
}

/// The statusline hook answers with the bare `ctxloom` name on stdout and nothing on stderr when
/// its payload is not a document.
#[test]
fn test_the_hud_hook_writes_its_statusline_to_stdout_only() {
    // The payload is read from stdin, which is not a document here: the
    // statusline hook answers with the bare name.
    let mut world = World::new("hud-no-document");
    world.set("CTXLOOM_SESSION", NAMED);
    let (code, out, err) = run(
        &mut world.commands(),
        &["hook", "claude-code", "execute", "statusline"],
    )
    .ok()
    .unwrap();
    assert_eq!(code, 16);
    assert!(out.contains("ctxloom"), "{out}");
    assert!(err.is_empty());
}

/// The `asks` hook of any engine prints the waiting-ask count from the same reader as the statusline, and with no daemon serving that is `0`, on stdout alone.
#[test]
fn test_the_asks_hook_prints_the_count_the_statusline_shows() {
    let mut world = World::new("asks-no-daemon");
    world.set("CTXLOOM_SESSION", NAMED);
    let (code, out, err) = run(
        &mut world.commands(),
        &["hook", "opencode", "execute", "asks"],
    )
    .ok()
    .unwrap();
    assert_eq!((code, out.as_str(), err.as_str()), (16, "0\n", ""));
}

/// Each session hook answers in the engine's own reply shape (`{}` for these hooks) and exits 16,
/// not a ctxloom-shaped document.
#[test]
fn test_each_session_hook_answers_through_the_engines_codec() {
    let mut world = World::new("hook-codec");
    world.set("CTXLOOM_SESSION", NAMED);
    for native in ["PostToolUse", "Stop"] {
        let line = ["hook", "claude-code", "execute", native];
        let (code, out, _) = run_with(&mut world.commands(), r#"{"skill":"x"}"#, &line)
            .ok()
            .unwrap();
        assert_eq!((code, out.as_str()), (16, "{}\n"), "{native}");
    }
}

/// A session start in a process with no harp binds nothing and says nothing.
#[test]
fn test_a_session_start_with_no_harp_is_silent() {
    let mut world = World::new("session-start-no-harp");
    world.set("CTXLOOM_SESSION", "");
    let (code, out, _) = run_with(
        &mut world.commands(),
        "{}",
        &["hook", "claude-code", "execute", "SessionStart"],
    )
    .ok()
    .unwrap();
    assert_eq!((code, out.as_str()), (16, ""));
}

/// A hook in a session ctxloom did not launch (`CTXLOOM_SESSION` absent: the human typed `claude`
/// in a project whose settings carry ctxloom's hooks) does nothing, on every event, as R-hand-started-
/// paused rules: it exits 0 with no stdout and no stderr, starts no daemon, mints and writes no
/// project id (nothing at all is made in its home or its project), warns of nothing, and blocks no
/// prompt.
#[test]
fn test_a_hook_with_no_launch_environment_does_nothing_on_every_event() {
    let payloads = [
        ("SessionStart", r#"{"session_id":"s1","source":"startup"}"#),
        (
            "UserPromptSubmit",
            r#"{"session_id":"s1","prompt_id":"p1","prompt":"hello"}"#,
        ),
        ("PostToolUse", r#"{"skill":"x","tool_name":"Skill"}"#),
        ("Stop", r#"{"session_id":"s1"}"#),
        ("statusline", r#"{"model":{"display_name":"M"}}"#),
        ("asks", ""),
    ];
    for (native, payload) in payloads {
        let world = World::new("hand-started");
        let (code, out, err) = run_with(
            &mut world.commands(),
            payload,
            &["hook", "claude-code", "execute", native],
        )
        .ok()
        .unwrap();
        assert_eq!(code, Exit::OK.code(true), "{native}");
        assert_eq!((out.as_str(), err.as_str()), ("", ""), "{native}");
        assert!(
            ctxloom_compose::fixtures::entries(world.dir().join("home")).is_empty(),
            "{native}: nothing is made in the home (no daemon, no spool)"
        );
        assert!(
            ctxloom_compose::fixtures::entries(world.dir().join("work")).is_empty(),
            "{native}: no project id is minted or written"
        );
    }
}

/// A session start with an EMPTY `CTXLOOM_SESSION` is as unlaunched: it warns of nothing and makes
/// nothing either.
#[test]
fn test_a_hook_with_an_empty_session_variable_does_nothing_too() {
    let mut world = World::new("hand-started-empty");
    world.set("CTXLOOM_SESSION", "");
    let (code, out, err) = run_with(
        &mut world.commands(),
        "{}",
        &["hook", "claude-code", "execute", "SessionStart"],
    )
    .ok()
    .unwrap();
    assert_eq!((code, out.as_str(), err.as_str()), (16, "", ""));
    assert!(ctxloom_compose::fixtures::entries(world.dir().join("home")).is_empty());
}

/// A hook for an engine ctxloom does not know is refused with the refused exit instead of answering
/// as if it were one.
#[test]
fn test_a_hook_for_an_engine_nobody_knows_is_refused_with_exit_20() {
    let mut world = World::new("hook-unknown-engine");
    world.set("CTXLOOM_SESSION", NAMED);
    let failure = run(
        &mut world.commands(),
        &["hook", "nosuch", "execute", "Stop"],
    )
    .err()
    .unwrap();
    assert_eq!(failure.exit, Exit::REFUSED);
}

/// `session transcript list` runs on the sessions use cases over the world's home (`list`, `search`
/// and `show` are the daemon's, and its client's acceptance tests are the binary's): no session is
/// recorded there, so it answers an empty list and exits 0.
#[test]
fn test_a_session_command_is_run_on_the_sessions_use_cases() {
    let world = World::new("session-list");
    let (code, out, err) = run(&mut world.commands(), &["session", "transcript", "list"])
        .ok()
        .unwrap();
    assert_eq!(code, 16, "{err}");
    assert!(err.is_empty(), "{err}");
    assert_eq!(out, "(no sessions)\n");
}

/// The session-start hook answers the engine with the harp the process names (`CTXLOOM_SESSION`,
/// the session's resource name: s3-Q3) on stdout, and nothing on stderr. A start that names a
/// conversation also binds it, delivered as capture is: `capture.test.rs`.
#[test]
fn test_the_session_start_hook_answers_with_the_harp_the_environment_names() {
    let mut world = World::new("session-bind");
    world.set("CTXLOOM_SESSION", NAMED);
    let payload = "{}";
    let (code, out, err) = run_with(
        &mut world.commands(),
        payload,
        &["hook", "claude-code", "execute", "SessionStart"],
    )
    .ok()
    .unwrap();
    assert_eq!(code, 16);
    assert!(out.contains("jolly-mute-magma"), "{out}");
    assert!(err.is_empty(), "{err}");
}

/// A session's resource name, as `CTXLOOM_SESSION` carries it (s3-Q3).
const NAMED: &str = "projects/amber-quiet-heron/sessions/jolly-mute-magma";

/// The statusline hook shows the harp of the session the environment names.
#[test]
fn test_the_hud_hook_shows_the_harp_the_environment_names() {
    let mut world = World::new("hud-harp");
    world.set("CTXLOOM_SESSION", NAMED);
    let (_, out, _) = run_with(
        &mut world.commands(),
        r#"{"model":{"display_name":"M"}}"#,
        &["hook", "claude-code", "execute", "statusline"],
    )
    .ok()
    .unwrap();
    assert!(out.contains("jolly-mute-magma"), "{out}");
}

/// The statusline counts the records the session's outbox holds from the local spool itself, so the
/// count shows with no daemon serving (the hud test world has none).
#[test]
fn test_the_hud_hook_counts_the_records_the_sessions_outbox_holds() {
    use run_ports::{HeldFact, HeldFacts};
    let mut world = World::new("hud-held");
    world.set("CTXLOOM_SESSION", NAMED);
    let wiring = world.wiring();
    let spool = fact_spool::Spool::at_home(wiring.fs(), wiring.home());
    let root =
        uuid::Uuid::from_bytes(*sessions::SessionName::parse(NAMED).unwrap().id().as_bytes());
    for id in ["a", "b"] {
        spool
            .hold(
                &root,
                HeldFact {
                    offer: None,
                    stamp: "v0.2.0-abcdef0".to_string(),
                    session: NAMED.to_string(),
                    external_id: id.to_string(),
                    book: vec![1],
                    held_at: None,
                    incarnation: 0,
                },
            )
            .unwrap();
    }
    let (_, out, _) = run_with(
        &mut world.commands(),
        r#"{"model":{"display_name":"M"}}"#,
        &["hook", "claude-code", "execute", "statusline"],
    )
    .ok()
    .unwrap();
    assert!(out.contains("2 held"), "{out}");
}

/// With no outbox (no home to read, no hold), the statusline says nothing of one and still answers.
#[test]
fn test_the_hud_hook_says_nothing_of_an_outbox_that_holds_nothing() {
    let mut world = World::new("hud-held-none");
    world.set("CTXLOOM_SESSION", NAMED);
    let (_, out, _) = run_with(
        &mut world.commands(),
        r#"{"model":{"display_name":"M"}}"#,
        &["hook", "claude-code", "execute", "statusline"],
    )
    .ok()
    .unwrap();
    assert!(!out.contains("held"), "{out}");
}

/// Hook capture: a hook that observes something it cannot deliver (no daemon serves, and none could
/// be started) answers the engine exactly as before, exits 0, holds what it observed (s4-Q14, H-Q2)
/// and says so on stderr, once per observation.
#[test]
fn test_a_hook_that_cannot_record_still_answers_and_says_so_on_stderr() {
    let mut world = World::new("hook-not-recorded");
    world.set("CTXLOOM_SESSION", NAMED);
    // The run its observations are told on, as the engine's environment names it.
    let uid = sessions::SessionName::parse(NAMED).unwrap().uid();
    let run = uuid::Uuid::from_slice(&runs::run_root(&uid, 1).value).unwrap();
    world.set("CTXLOOM_RUN", run.to_string());
    world.set("CTXLOOM_INCARNATION", "1");
    let payload = r#"{"session_id":"s1","prompt_id":"p1","prompt":"echo hi"}"#;
    let (code, out, err) = run_with(
        &mut world.commands(),
        payload,
        &["hook", "claude-code", "execute", "UserPromptSubmit"],
    )
    .ok()
    .unwrap();
    assert_eq!((code, out.as_str()), (16, "{}\n"));
    assert_eq!(err.matches("hook-cli-held").count(), 1, "{err}");
    assert!(
        err.contains("jolly-mute-magma") && err.contains("hook:prompt:"),
        "{err}"
    );
}

/// A hook that observes nothing records nothing and says nothing on stderr.
#[test]
fn test_a_hook_that_observes_nothing_says_nothing_on_stderr() {
    let mut world = World::new("hook-observes-nothing");
    world.set("CTXLOOM_SESSION", NAMED);
    let (code, out, err) = run_with(
        &mut world.commands(),
        r#"{"skill":"x"}"#,
        &["hook", "claude-code", "execute", "PostToolUse"],
    )
    .ok()
    .unwrap();
    assert_eq!((code, out.as_str()), (16, "{}\n"));
    assert!(err.is_empty(), "{err}");
}
