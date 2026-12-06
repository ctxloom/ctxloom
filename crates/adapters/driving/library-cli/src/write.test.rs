//! The write verbs as the program runs them: the command line parsed by this
//! crate's nouns, the application over in-memory ports, the answer as bytes
//! and what the ports were asked to write. The texts and shapes are the ones
//! the acceptance scenarios (`tests/library_write_*`) hold the binary to.

use std::sync::Arc;

use ctxloom_presentation::Speaker;
use library_application::fakes::{Mem, Setup, CONFIG, ENVELOPE};
use library_application::Library;

use super::*;

pub(crate) const DEMO: &[(&str, &str)] = &[
    ENVELOPE,
    ("fragments/example.md", "EXAMPLE"),
    ("prompts/review.md", "REVIEW"),
    ("mcp/tools.yaml", "command: echo\n"),
    (
        "skills/reviewer/SKILL.md",
        "---\nname: reviewer\ndescription: d\n---\nbody\n",
    ),
];

pub(crate) const PROJECT: &[(&str, &str)] = &[ENVELOPE, ("profiles/dev.yaml", "bundles: [demo]\n")];

pub(crate) fn world() -> (Library, Arc<Mem>) {
    Setup {
        bundles: &[("demo", DEMO), ("project", PROJECT)],
        layers: &[CONFIG],
        ..Setup::default()
    }
    .fixture()
}

pub(crate) fn run_on(library: &Library, line: &[&str], how: How) -> Ran {
    let program = Command::new("ctxloom")
        .subcommand_required(true)
        .arg(clap::Arg::new("format").long("format").global(true))
        .subcommands(nouns());
    let mut argv = vec!["ctxloom"];
    argv.extend_from_slice(line);
    let matches = program
        .try_get_matches_from(argv)
        .unwrap_or_else(|e| panic!("{line:?} does not parse: {e}"));
    let noun = matches.subcommand_name().unwrap().to_string();
    let call = Call {
        matches: &matches,
        explicit_format: how.explicit,
        default_format: Format::Json,
        stdout_is_terminal: how.terminal,
        globals: client_args::Flags {
            degraded: how.degraded,
            no_companions: false,
            config_set: Vec::new(),
            trusted: false,
        },
    };
    let catalog = Catalog::en_us(&[library_application::EN_US]).unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let speaker = Speaker::new(call.format(), &catalog);
    let exit = run(
        library,
        &crate::tests::Project,
        &crate::tests::ServedBy {
            library,
            names: &crate::tests::Project,
        },
        &noun,
        &call,
        &speaker,
        &mut out,
        &mut err,
    );
    if let Err(failure) = &exit {
        speaker.failed(failure, &mut err);
    }
    speaker.close(&mut out).unwrap();
    let exit = exit
        .map(|exit| exit.code(true))
        .map_err(|f| format!("{}:{}", f.cause.code(), f.exit.code(true)));
    Ran {
        exit,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

/// A success's text: ok, or a preview's would-change (ruling 153), which its
/// own tests hold to its code.
pub(crate) fn text(library: &Library, line: &[&str]) -> String {
    let ran = run_on(library, line, TEXT);
    assert!(ran.code() < 32, "{line:?}: a success: {}", ran.err);
    ran.out
}

pub(crate) fn json(library: &Library, line: &[&str]) -> serde_json::Value {
    let ran = run_on(library, line, JSON);
    assert!(ran.code() < 32, "{line:?}: a success: {}", ran.err);
    let named = ran.document()["type"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(
        named.starts_with("ctxloom.v2."),
        "{line:?}: a served message of ctxloom.v2, not {named}"
    );
    ran.json()
}

pub(crate) fn refused_code(library: &Library, line: &[&str], how: How) -> String {
    run_on(library, line, how).refused().to_string()
}

pub(crate) const JSON_EXPLICIT: How = JSON;

// The verbs Go answers in text only refuse an explicit json before writing.
#[test]
fn test_the_text_only_verbs_refuse_json_and_write_nothing() {
    let (library, mem) = world();
    for line in [vec!["config", "edit"], vec!["agent", "default"]] {
        let before = mem.writes();
        let refused = refused_code(&library, &line, JSON);
        assert!(
            refused.contains("unsupported-format"),
            "{line:?}: {refused}"
        );
        assert_eq!(mem.writes(), before, "{line:?} wrote");
    }
}

// Smoke 2026-11-19: off a terminal with no --format, `profile create` and
// `agent default <agent>` answer json, as every other verb does there
// (CLAUDE.md: "`--format` is `json` or `text` (json off a terminal)"); json
// asked for by name is json too.
#[test]
fn test_profile_create_and_agent_default_answer_json_off_a_terminal() {
    const DERIVED: How = How {
        explicit: None,
        terminal: false,
        degraded: false,
    };
    let (library, _) = world();
    let created = run_on(
        &library,
        &["profile", "create", "base", "--add-bundle", "demo"],
        DERIVED,
    );
    assert_eq!(created.code(), 16, "{}", created.err);
    let name = created.json()["profile"]["name"].clone();
    assert!(
        name.as_str().is_some_and(|n| n.ends_with("/profiles/base")),
        "{}",
        created.out
    );
    let set = run_on(&library, &["agent", "default", "dev"], DERIVED);
    assert_eq!(set.code(), 16, "{}", set.err);
    assert_eq!(set.json()["agent"], "dev", "{}", set.out);
    assert_eq!(json(&library, &["agent", "default", "dev"])["agent"], "dev");
}
