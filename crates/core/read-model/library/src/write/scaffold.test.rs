use super::*;

/// A new project's registry seeds no remote and its header says no guidance is built in,
/// so a fresh assistant is given none until a remote is added.
#[test]
fn test_the_default_remotes_seed_no_remote() {
    assert_eq!(
        DEFAULT_REMOTES,
        "# ctxloom Remote Sources\n# The repositories this project draws bundles and profiles from, under\n# `remotes:` (`ctxloom remote create <name> <url>` adds one).\n#\n# Registering a remote is the trust act: its content reaches the assistant\n# because the project added it. ctxloom builds in no guidance for the\n# assistant: until a remote is added, or the project writes bundles of its\n# own, the assistant is given none.\n\nschema_version: 2\n"
    );
    assert!(!DEFAULT_REMOTES.contains("ctxloom-default"));
}

/// The seeded profile inherits nothing and names no bundle, so a fresh project starts
/// with no coding guidance until a remote is added.
#[test]
fn test_the_seed_profile_is_bare() {
    let seeded = crate::profile::Profile::decode(SEED_PROFILE).expect("it decodes");
    assert!(seeded.parents.is_empty());
    assert!(seeded.bundles.is_empty());
    assert!(seeded.bundle_items.is_empty());
    assert!(seeded.fragments.is_empty());
    assert!(seeded.commands.is_empty());
    assert!(seeded.select_tags.is_empty());
    assert!(!SEED_PROFILE.contains("ai-developer"));
    assert!(!SEED_PROFILE.contains("ctxloom-default"));
    assert!(!SEED_PROFILE.contains("ctxloom+git"));
    assert_eq!(seeded.tags, ["default"]);
    assert_eq!(SEED_NAME, "default");
}

/// The scaffolded config names the engine on the default agent and holds no engine
/// registry or top-level auth; the engine block is the user's.
#[test]
fn test_the_scaffold_binds_the_default_agent_to_its_engine() {
    for engine in [
        "claude-code",
        "mock",
        "opencode",
        "mock-launch",
        "mock-lossy",
        "mock-noskills",
    ] {
        assert_eq!(
            initial_config(engine),
            format!("agents:\n  default:\n    engine:\n      use: {engine}\n    profiles:\n      - default\n    runtime:\n      use: host\ndefault_agent: default\nschema_version: 11\n")
        );
    }
}

/// The scaffolded config passes this build's schema and its text and section forms agree.
#[test]
fn test_what_it_scaffolds_is_a_config_this_build_reads() {
    for engine in ["claude-code", "opencode", "mock"] {
        let tree = crate::config::fixture::tree(&initial_config(engine));
        assert_eq!(initial_sections(engine), tree);
        assert!(
            crate::config::schema::validate(&tree).is_empty(),
            "{engine}"
        );
        assert_eq!(
            tree.entry("schema_version")
                .and_then(Value::text)
                .as_deref(),
            Some("11")
        );
    }
}

/// Init's answers (`output.dir`, `config.premised`) are written into the scaffolded
/// config only when answered, with sorted keys, and the result still validates.
#[test]
fn test_init_answers_ride_in_the_scaffolded_config() {
    assert_eq!(
        initial_config_with("claude-code", &Answered::default()),
        initial_config("claude-code")
    );
    let both = initial_config_with(
        "opencode",
        &Answered {
            output_dir: Some("out/".to_string()),
            premised: Some("always".to_string()),
        },
    );
    assert_eq!(
        both,
        "agents:\n  default:\n    engine:\n      use: opencode\n    profiles:\n      - default\n    runtime:\n      use: host\nconfig:\n  premised: always\ndefault_agent: default\noutput:\n  dir: out/\nschema_version: 11\n"
    );
    let doc = crate::config::fixture::tree(&both);
    let violations = crate::config::schema::validate(&doc);
    assert!(violations.is_empty(), "{violations:?}");
    let dir_only = initial_config_with(
        "mock",
        &Answered {
            output_dir: Some("ctxloom/".to_string()),
            premised: None,
        },
    );
    assert!(
        dir_only.contains("output:\n  dir: ctxloom/\n"),
        "{dir_only}"
    );
    assert!(!dir_only.contains("premised"), "{dir_only}");
}

/// The nested `.gitignore` starts with its comment, lists each private-state pattern on
/// its own line, and leaves none of them to git.
#[test]
fn test_the_nested_gitignore_lists_every_private_state_pattern() {
    let text = nested_gitignore();
    assert!(text.starts_with("# ctxloom's private working state"));
    assert!(
        text.ends_with("/cache\n/project-id\n/state\n*.lock\n"),
        "{text}"
    );
    assert_eq!(
        PRIVATE_STATE_PATTERNS,
        ["/cache", "/project-id", "/state", "*.lock"]
    );
    assert!(unignored_private_state(None, Some(&text)).is_empty());
}

/// The nested `.gitignore` header does not refer to Go's source list and says ctxloom
/// rewrites the file wholesale.
#[test]
fn test_the_nested_gitignore_names_no_go_source() {
    let text = nested_gitignore();
    assert!(!text.contains("PrivateStatePatterns"), "{text}");
    assert!(!text.contains("Change that list"), "{text}");
    assert!(
        text.contains("ctxloom REWRITES THIS FILE WHOLESALE"),
        "{text}"
    );
}

/// The project's `.ctxloom` keeps no sessions directory, since sessions live in the
/// ctxloom home, so nothing about sessions is ignored there.
#[test]
fn test_the_sessions_directory_is_no_private_state_of_the_project() {
    assert!(!PRIVATE_STATE_PATTERNS.contains(&"/sessions"));
    assert!(!nested_gitignore().contains("sessions"));
}

/// With no ignore file every private-state pattern is left to git, and comments and blank
/// lines ignore nothing.
#[test]
fn test_with_no_ignore_file_all_private_state_is_unignored() {
    assert_eq!(unignored_private_state(None, None), PRIVATE_STATE_PATTERNS);
    assert_eq!(
        unignored_private_state(Some("# /cache\ntarget/\n"), Some("\n# /state\n")),
        PRIVATE_STATE_PATTERNS,
        "comments and blank lines ignore nothing"
    );
}

/// The nested ignore file's lines count with or without the leading `/` or trailing `/`
/// and surrounding blanks.
#[test]
fn test_the_nested_spellings_each_ignore_their_pattern() {
    let nested = "cache/\nproject-id\n /state \n";
    assert_eq!(unignored_private_state(None, Some(nested)), ["*.lock"]);
}

/// The root ignore file's `.ctxloom/` spellings, anchored or not, count as ignoring a
/// pattern; a bare name at the root belongs to some other directory.
#[test]
fn test_the_root_spellings_each_ignore_their_pattern() {
    let root = ".ctxloom/cache/\n.ctxloom/project-id\n/.ctxloom/state/\n*.lock\n";
    assert!(unignored_private_state(Some(root), None).is_empty());
    assert_eq!(
        unignored_private_state(Some("cache/\nstate\n.ctxloom/*.lock\n"), None),
        ["/cache", "/project-id", "/state"]
    );
    assert_eq!(
        unignored_private_state(Some("/cache\n"), Some("*.lock\n")),
        ["/cache", "/project-id", "/state"],
        "an anchored pattern is ignored at the root by its .ctxloom/ spelling only"
    );
}
