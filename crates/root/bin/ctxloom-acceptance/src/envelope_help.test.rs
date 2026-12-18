//! `--help` under `--format json`: ONE envelope whose `value` is a typed
//! help document (the command's path, its about text, its arguments, its
//! flags and its subcommands), so a client reads a command's shape without
//! scraping prose. Text help is unchanged, and `completion` (a shell script,
//! an external data form) stays outside the envelope.
//!
//! The value's shape, as these tests pin it:
//! `{path: [word], about: text, arguments: [{name, help}],
//!   flags: [{long, short|null, help}], subcommands: [{name, about}]}`.

use serde_json::Value;

use super::library::Project;

const HELP_TYPE: &str = "ctxloom.cli.v1.Help";

/// The envelope's six keys, in the order the family prints them.
const ENVELOPE_KEYS: [&str; 6] = ["tidemark", "source", "type", "value", "notes", "error"];

/// The help `args` ask for under json: it succeeds, prints nothing on
/// standard error, and standard output is ONE envelope of the help type; its
/// `value`.
fn help_value(args: &[&str]) -> Value {
    let ran = Project::bare().run(args);
    ran.succeeds();
    assert_eq!(ran.stderr, "", "{args:?}: nothing goes to stderr");
    let document: Value = serde_json::from_str(&ran.stdout).unwrap_or_else(|e| {
        panic!(
            "{args:?}: stdout is not one JSON document ({e}): {}",
            ran.stdout
        )
    });
    let keys: Vec<&str> = document
        .as_object()
        .unwrap_or_else(|| panic!("{args:?}: not an object: {document}"))
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ENVELOPE_KEYS, "{args:?}: {document}");
    assert!(document["tidemark"].is_u64(), "{document}");
    assert_eq!(document["source"], "ctxloom", "{document}");
    assert_eq!(document["type"], HELP_TYPE, "{document}");
    assert_eq!(document["notes"], serde_json::json!([]), "{document}");
    assert!(document["error"].is_null(), "{document}");
    document["value"].clone()
}

/// The strings `field` of each element of the array `list`.
fn names<'a>(list: &'a Value, field: &str) -> Vec<&'a str> {
    list.as_array()
        .unwrap_or_else(|| panic!("not a list: {list}"))
        .iter()
        .map(|item| {
            item[field]
                .as_str()
                .unwrap_or_else(|| panic!("no {field} in {item}"))
        })
        .collect()
}

/// The element of `list` whose `field` is `name`.
fn find<'a>(list: &'a Value, field: &str, name: &str) -> &'a Value {
    list.as_array()
        .and_then(|items| items.iter().find(|item| item[field] == name))
        .unwrap_or_else(|| panic!("no {field} {name:?} in {list}"))
}

/// Root help under `--format json`, the flag before or after `--help`, is one help envelope carrying the path, about text, global flags and subcommands.
#[test]
fn test_the_root_help_under_json_is_one_typed_envelope_of_the_root_command() {
    for args in [
        &["--format", "json", "--help"][..],
        &["--help", "--format", "json"],
    ] {
        let help = help_value(args);
        assert_eq!(help["path"], serde_json::json!(["ctxloom"]), "{help}");
        assert_eq!(
            help["about"], "Context for agents: bundles, profiles and sessions",
            "{help}"
        );
        assert_eq!(help["arguments"], serde_json::json!([]), "{help}");
        let flags = names(&help["flags"], "long");
        for flag in [
            "format",
            "degraded",
            "no-companions",
            "root",
            "data-dir",
            "help",
        ] {
            assert!(flags.contains(&flag), "no --{flag} in {flags:?}");
        }
        let subcommands = &help["subcommands"];
        let verbs = names(subcommands, "name");
        for verb in ["bundle", "init", "session", "run", "loadout", "daemon"] {
            assert!(verbs.contains(&verb), "no {verb} in {verbs:?}");
        }
        assert_eq!(
            find(subcommands, "name", "bundle")["about"],
            "Manage ctxloom bundles"
        );
    }
}

/// A nested verb's json help gives its path and about text, and each flag with its short form or null and its help.
#[test]
fn test_a_nested_verbs_help_under_json_lists_its_flags_with_their_shorts() {
    let help = help_value(&["session", "remove", "--help", "--format", "json"]);
    assert_eq!(
        help["path"],
        serde_json::json!(["ctxloom", "session", "remove"]),
        "{help}"
    );
    assert_eq!(
        help["about"],
        "Destroy a session: every event of it and of its runs, its directory and its lock. Not available in the default `ctxloom` build; this verb exists only in `ctxloom-purge`",
        "{help}"
    );
    assert_eq!(help["arguments"], serde_json::json!([]), "{help}");
    assert_eq!(help["subcommands"], serde_json::json!([]), "{help}");
    let flags = &help["flags"];
    for flag in [
        "session",
        "older-than",
        "all",
        "yes",
        "even-if-live",
        "help",
    ] {
        assert!(
            names(flags, "long").contains(&flag),
            "no --{flag} in {flags}"
        );
    }
    assert_eq!(find(flags, "long", "yes")["short"], "y", "{flags}");
    assert!(find(flags, "long", "session")["short"].is_null(), "{flags}");
    assert_eq!(
        find(flags, "long", "session")["help"],
        "The session's name",
        "{flags}"
    );
}

/// `session prune` is listed in the `session` group's json help with the line that says where it
/// exists, as `session remove` is: both builds show it.
#[test]
fn test_the_session_groups_help_under_json_lists_prune_with_its_disclaimer() {
    let help = help_value(&["session", "--help", "--format", "json"]);
    let prune = find(&help["subcommands"], "name", "prune");
    let about = prune["about"].as_str().unwrap_or_default();
    assert!(
        about.contains("this verb exists only in `ctxloom-purge`"),
        "{prune}"
    );
}

/// A command group's json help lists its subcommands with their about text.
#[test]
fn test_a_nested_groups_help_under_json_lists_its_subcommands() {
    let help = help_value(&["bundle", "--help", "--format", "json"]);
    assert_eq!(
        help["path"],
        serde_json::json!(["ctxloom", "bundle"]),
        "{help}"
    );
    assert_eq!(help["about"], "Manage ctxloom bundles", "{help}");
    let subcommands = &help["subcommands"];
    let verbs = names(subcommands, "name");
    for verb in [
        "list", "show", "create", "edit", "remove", "export", "import",
    ] {
        assert!(verbs.contains(&verb), "no {verb} in {verbs:?}");
    }
    assert_eq!(
        find(subcommands, "name", "list")["about"],
        "List installed bundles"
    );
}

/// A verb's positional arguments are listed by name in its json help, apart from its flags.
#[test]
fn test_a_verbs_positional_arguments_are_listed_by_name() {
    // `search [QUERY]`: the one positional.
    let help = help_value(&["search", "--help", "--format", "json"]);
    assert_eq!(
        help["path"],
        serde_json::json!(["ctxloom", "search"]),
        "{help}"
    );
    assert_eq!(names(&help["arguments"], "name"), ["QUERY"], "{help}");
    for flag in ["tag", "kind"] {
        assert!(names(&help["flags"], "long").contains(&flag), "{help}");
    }
}

/// Text help stays clap's prose, at the root and nested, and is not JSON.
#[test]
fn test_the_text_help_is_unchanged() {
    let project = Project::bare();
    let root = project.run(&["--format", "text", "--help"]);
    root.succeeds();
    assert!(
        root.stdout
            .starts_with("Context for agents: bundles, profiles and sessions\n\nUsage: ctxloom [OPTIONS] [COMMAND]\n"),
        "{}",
        root.stdout
    );
    let nested = project.run(&["--format", "text", "bundle", "list", "--help"]);
    nested.succeeds();
    assert_eq!(
        nested.stdout,
        "List installed bundles\n\nUsage: ctxloom bundle list\n\nOptions:\n  -h, --help  Print help\n"
    );
    assert!(serde_json::from_str::<Value>(&root.stdout).is_err());
}

/// `completion` prints its shell script even under `--format json`, not an envelope.
#[test]
fn test_completion_stays_outside_the_envelope() {
    let ran = Project::bare().run(&["completion", "bash", "--format", "json"]);
    ran.succeeds();
    assert!(
        serde_json::from_str::<Value>(&ran.stdout).is_err(),
        "completion printed JSON: {}",
        ran.stdout
    );
    assert!(ran.stdout.contains("ctxloom"), "{}", ran.stdout);
}
