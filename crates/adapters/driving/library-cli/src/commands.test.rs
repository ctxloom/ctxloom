//! RED (awaiting review): the command tree after the engines schema (owner
//! rulings 40-44): `engine` is a read-only noun, an agent is written with
//! `--engine --model --effort --permissions`, and the `llm` noun and every
//! `--llm` are gone.

use clap::Command;

use super::nouns;

fn parse(line: &[&str]) -> Result<clap::ArgMatches, clap::Error> {
    Command::new("ctxloom")
        .subcommands(nouns())
        .try_get_matches_from(std::iter::once("ctxloom").chain(line.iter().copied()))
}

fn noun_names() -> Vec<String> {
    nouns().iter().map(|n| n.get_name().to_string()).collect()
}

/// `engine` offers only `list` and `show`, with no create, edit or remove.
#[test]
fn test_engine_is_a_read_only_noun_with_list_and_show() {
    let engine = nouns()
        .into_iter()
        .find(|n| n.get_name() == "engine")
        .expect("the engine noun");
    let verbs: Vec<&str> = engine.get_subcommands().map(Command::get_name).collect();
    assert_eq!(
        verbs,
        ["list", "show"],
        "read-only: no create, edit or remove"
    );
    assert!(parse(&["engine", "show", "claude-code"]).is_ok());
    assert!(parse(&["engine", "list"]).is_ok());
}

/// The retired `llm` noun no longer exists and does not parse.
#[test]
fn test_the_llm_noun_is_gone() {
    assert!(
        !noun_names().contains(&"llm".to_string()),
        "{:?}",
        noun_names()
    );
    assert!(parse(&["llm", "list"]).is_err());
}

/// An agent is written with `--engine`, `--model` and `--effort`, and `--permissions` is an unknown flag.
#[test]
fn test_an_agent_is_written_with_engine_model_and_effort() {
    for verb in ["create", "edit"] {
        let matches = parse(&[
            "agent",
            verb,
            "dev",
            "--engine",
            "claude-code",
            "--model",
            "haiku",
            "--effort",
            "low",
        ])
        .unwrap_or_else(|e| panic!("{verb}: {e}"));
        let (_, agent) = matches.subcommand().unwrap();
        let (_, sub) = agent.subcommand().unwrap();
        assert_eq!(
            sub.get_one::<String>("engine").map(String::as_str),
            Some("claude-code")
        );
        assert_eq!(
            sub.get_one::<String>("model").map(String::as_str),
            Some("haiku")
        );
        assert_eq!(
            sub.get_one::<String>("effort").map(String::as_str),
            Some("low")
        );
        // Owner ruling 138: `--permissions` is gone, an unknown flag.
        let argv = ["agent", verb, "dev", "--permissions", "plan"];
        assert!(parse(&argv).is_err(), "{verb} --permissions still parses");
    }
}

/// No command accepts the retired `--llm` flag.
#[test]
fn test_no_command_takes_llm_any_more() {
    for line in [
        &["agent", "create", "dev", "--llm", "x"][..],
        &["agent", "edit", "dev", "--llm", "x"],
        &["profile", "create", "dev", "--llm", "x"],
        &["profile", "edit", "dev", "--llm", "x"],
        &["run", "--llm", "x"],
        &["run", "-l", "x"],
    ] {
        assert!(parse(line).is_err(), "{line:?} still parses");
    }
}

/// An agent takes `--session-home`, and the retired `--engine-home` is not a flag.
#[test]
fn test_an_agent_takes_a_session_home_and_no_engine_home() {
    assert!(parse(&["agent", "edit", "dev", "--engine-home", "host"]).is_err());
    assert!(parse(&["agent", "edit", "dev", "--session-home", "host"]).is_ok());
    assert!(parse(&["agent", "create", "dev", "--session-home", "session"]).is_ok());
}

/// `run` names its engine with `--engine`, as an agent does.
#[test]
fn test_run_names_its_engine_with_engine() {
    assert!(parse(&["run", "--dry-run", "--engine", "claude-code"]).is_ok());
}

/// The engine environment is the curated allowlist plus `--env` names, so `--env-host` is not a flag.
#[test]
fn test_an_agent_takes_no_env_host() {
    for verb in ["create", "edit"] {
        assert!(parse(&["agent", verb, "dev", "--env-host"]).is_err());
        assert!(parse(&["agent", verb, "dev", "--env-host=false"]).is_err());
        assert!(parse(&["agent", verb, "dev", "--env", "A"]).is_ok());
    }
}

/// The item noun `bundle <noun>`: a sub-noun of bundle.
fn item_noun(noun: &str) -> Command {
    nouns()
        .into_iter()
        .find(|n| n.get_name() == "bundle")
        .expect("the bundle noun")
        .find_subcommand(noun)
        .unwrap_or_else(|| panic!("the {noun} sub-noun of bundle"))
        .clone()
}

/// Each item noun's `create` help names the reference form of its own kind.
#[test]
fn test_each_item_create_names_its_own_reference_form() {
    let help = |noun: &str| -> String {
        let noun = item_noun(noun);
        let create = noun.find_subcommand("create").expect("create").clone();
        let text = create
            .get_arguments()
            .find(|a| a.get_id() == "bundle")
            .and_then(|a| a.get_help().map(ToString::to_string))
            .expect("the bundle argument's help");
        text
    };
    assert!(
        help("fragment").starts_with("bundle#fragments/name"),
        "{}",
        help("fragment")
    );
    assert!(
        help("command").starts_with("bundle#commands/name"),
        "{}",
        help("command")
    );
}

/// Each item noun's `create` and `remove` speak of its own kind.
#[test]
fn test_each_item_nouns_create_and_remove_name_its_own_kind() {
    let about = |noun: &str, verb: &str| {
        item_noun(noun)
            .find_subcommand(verb)
            .unwrap_or_else(|| panic!("{noun} {verb}"))
            .get_about()
            .map(ToString::to_string)
            .unwrap()
    };
    assert_eq!(about("fragment", "create"), "Create a new fragment");
    assert_eq!(about("command", "create"), "Create a new command");
    assert_eq!(about("fragment", "remove"), "Remove a fragment");
    assert_eq!(about("command", "remove"), "Remove a command");
}

/// Each item noun's `distill` speaks of its own kind and reference form.
#[test]
fn test_each_item_nouns_distill_names_its_own_kind() {
    let distill = |noun: &str| {
        item_noun(noun)
            .find_subcommand("distill")
            .unwrap_or_else(|| panic!("{noun} distill"))
            .clone()
    };
    let help = |command: &Command| {
        let about = command.get_about().map(ToString::to_string).unwrap();
        let reference = command
            .get_arguments()
            .find(|a| a.get_id() == "ref")
            .and_then(|a| a.get_help())
            .map(ToString::to_string)
            .unwrap();
        (about, reference)
    };
    let (about, reference) = help(&distill("fragment"));
    assert!(about.starts_with("Distill a fragment:"), "{about}");
    assert_eq!(reference, "bundle#fragments/name");
    let (about, reference) = help(&distill("command"));
    assert!(about.starts_with("Distill a command:"), "{about}");
    assert_eq!(reference, "bundle#commands/name");
}

/// `config set`'s long help lists every home-only key with its advice, so a refused key says where to set it.
#[test]
fn test_config_set_long_help_lists_every_home_only_key_with_its_advice() {
    let set = nouns()
        .into_iter()
        .find(|n| n.get_name() == "config")
        .and_then(|config| {
            config
                .get_subcommands()
                .find(|s| s.get_name() == "set")
                .cloned()
        })
        .expect("config set");
    // Clap wraps long help at the terminal width whenever any crate in the
    // build turns on its `wrap_help` feature (the journey runner does), so
    // compare words, not line breaks.
    let help = set.term_width(40).render_long_help().to_string();
    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let help_words = words(&help);
    for entry in library_application::HOME_ONLY {
        assert!(
            help_words.contains(&entry.dotted()),
            "{}: {help}",
            entry.dotted()
        );
        assert!(
            help_words.contains(&words(entry.advice)),
            "{}: {help}",
            entry.dotted()
        );
    }
    assert!(help.contains("--home"), "{help}");
}

/// `run`'s prompt is the positional words alone, and `--prompt` is an unknown flag.
#[test]
fn test_run_takes_its_prompt_as_words_never_as_a_flag() {
    let words = parse(&["run", "--dry-run", "hello", "world"]).unwrap();
    let run = words.subcommand_matches("run").unwrap();
    let said: Vec<&String> = run.get_many::<String>("prompt_words").unwrap().collect();
    assert_eq!(said, ["hello", "world"]);
    let flagged = parse(&["run", "--dry-run", "--prompt", "pp", "hello"]).unwrap_err();
    assert_eq!(flagged.kind(), clap::error::ErrorKind::UnknownArgument);
}
