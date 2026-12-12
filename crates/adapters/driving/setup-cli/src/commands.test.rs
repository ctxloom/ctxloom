//! The setup commands' shape: nouns, flags and arguments.

use clap::Command;

use super::*;

/// The program's line as these crates give it: their nouns, and the verbs
/// they add to `project`.
fn root() -> Command {
    nouns()
        .into_iter()
        .chain(std::iter::once(
            Command::new("project").subcommands(project_verbs()),
        ))
        .fold(Command::new("ctxloom"), Command::subcommand)
}

fn parse(args: &[&str]) -> clap::ArgMatches {
    let mut line = vec!["ctxloom"];
    line.extend(args);
    root().try_get_matches_from(line).expect("parses")
}

/// This crate adds exactly the nouns doctor and init and the project verbs clean and remint, each with help text.
#[test]
fn the_nouns_are_doctor_and_init_and_clean_and_remint_are_project_verbs() {
    let nouns = nouns();
    let names: Vec<&str> = nouns.iter().map(Command::get_name).collect();
    assert_eq!(names, vec!["doctor", "init"]);
    let verbs = project_verbs();
    let names: Vec<&str> = verbs.iter().map(Command::get_name).collect();
    assert_eq!(names, vec!["clean", "remint"]);
    for noun in &nouns {
        assert!(noun.get_about().is_some(), "{} has help", noun.get_name());
    }
}

/// clean confirms with --yes or -y and defaults to a dry plan without it.
#[test]
fn clean_takes_yes_long_or_short() {
    for form in ["--yes", "-y"] {
        let m = parse(&["project", "clean", form]);
        assert!(m
            .subcommand_matches("project")
            .and_then(|m| m.subcommand_matches("clean"))
            .unwrap()
            .get_flag("yes"));
    }
    assert!(!parse(&["project", "clean"])
        .subcommand_matches("project")
        .and_then(|m| m.subcommand_matches("clean"))
        .unwrap()
        .get_flag("yes"));
}

/// remint takes no argument: it names the project at the working root anew.
#[test]
fn remint_takes_no_argument() {
    let m = parse(&["project", "remint"]);
    let remint = m
        .subcommand_matches("project")
        .and_then(|m| m.subcommand_matches("remint"))
        .expect("parsed");
    assert_eq!(remint.ids().count(), 0);
}

/// doctor takes --deps as a switch; the removed --fix and --all are refused as unknown arguments.
#[test]
fn doctor_takes_deps_as_a_switch_and_no_fix_or_all() {
    let none = parse(&["doctor"]);
    let none = none.subcommand_matches("doctor").unwrap();
    assert!(!none.get_flag("deps"));
    let m = parse(&["doctor", "--deps"]);
    let m = m.subcommand_matches("doctor").unwrap();
    assert!(m.get_flag("deps"));
    // `--fix` removed the stale hook entries and `--all` listed every check;
    // with the stripper gone and every check always listed, neither is a flag.
    for gone in ["--fix", "--all"] {
        let refused = root()
            .try_get_matches_from(["ctxloom", "doctor", gone])
            .expect_err("a removed flag is refused");
        assert_eq!(refused.kind(), clap::error::ErrorKind::UnknownArgument);
    }
}

/// init takes --remote more than once, a --forge, and a prompt subcommand.
#[test]
fn init_takes_repeatable_remotes_a_forge_and_a_prompt() {
    let m = parse(&[
        "init", "--remote", "a/b", "--remote", "c/d", "--forge", "git",
    ]);
    let init = m.subcommand_matches("init").unwrap();
    let remotes: Vec<&String> = init.get_many::<String>("remote").unwrap().collect();
    assert_eq!(remotes, ["a/b", "c/d"]);
    assert_eq!(
        init.get_one::<String>("forge").map(String::as_str),
        Some("git")
    );
    let m = parse(&["init", "prompt"]);
    assert!(m
        .subcommand_matches("init")
        .unwrap()
        .subcommand_matches("prompt")
        .is_some());
}

/// No command parses that would store a credential: auth does not exist and doctor takes no token.
#[test]
fn there_is_no_auth_command_and_none_takes_a_credential() {
    for line in [
        vec!["auth"],
        vec!["auth", "status"],
        vec!["auth", "set", "--engine", "claude-code", "--mode", "token"],
        vec!["doctor", "--token", "x"],
    ] {
        let mut full = vec!["ctxloom"];
        full.extend(line.clone());
        let parsed = root().try_get_matches_from(full);
        assert!(parsed.is_err(), "{line:?} parsed");
    }
}

/// doctor --check takes a known check name and refuses an unknown one.
#[test]
fn doctor_takes_a_check_by_name_and_refuses_one_that_is_none() {
    let m = parse(&["doctor", "--check", "container", "--strict"]);
    let m = m.subcommand_matches("doctor").unwrap();
    assert_eq!(
        m.get_one::<String>("check").map(String::as_str),
        Some("container")
    );
    assert!(m.get_flag("strict"));
    let refused = root()
        .try_get_matches_from(["ctxloom", "doctor", "--check", "nope"])
        .expect_err("not a check");
    assert_eq!(refused.kind(), clap::error::ErrorKind::InvalidValue);
}

/// init is the one setup verb: it takes the engine, --no-pull and --dry-run.
#[test]
fn init_takes_the_engine_no_pull_and_dry_run() {
    let m = parse(&["init", "--engine", "mock", "--no-pull", "--dry-run"]);
    let init = m.subcommand_matches("init").unwrap();
    assert_eq!(
        init.get_one::<String>("engine").map(String::as_str),
        Some("mock")
    );
    assert!(init.get_flag("no-pull") && init.get_flag("dry-run"));
}

/// init takes --bare and the three runtime words, refuses any other runtime, and no longer knows --no-default-remote.
#[test]
fn init_takes_bare_and_a_runtime_and_no_longer_no_default_remote() {
    let init = |args: &[&str]| {
        let mut line = vec!["ctxloom", "init"];
        line.extend(args);
        root().try_get_matches_from(line)
    };
    let m = init(&["--bare"]).expect("parses");
    assert!(m.subcommand_matches("init").unwrap().get_flag("bare"));
    for runtime in ["host", "container-rootless", "container-rootful"] {
        let m = init(&["--runtime", runtime]).expect("parses");
        assert_eq!(
            m.subcommand_matches("init")
                .unwrap()
                .get_one::<String>("runtime")
                .map(String::as_str),
            Some(runtime)
        );
    }
    assert!(init(&["--runtime", "elsewhere"]).is_err());
    assert!(init(&["--no-default-remote"]).is_err());
}

/// init's long help names the three runtime words so users can pick one.
#[test]
fn init_help_names_the_three_runtime_words() {
    let init = init();
    let help = init.get_long_about().expect("long help").to_string();
    assert!(
        help.contains("host, container-rootless or container-rootful"),
        "{help}"
    );
}
