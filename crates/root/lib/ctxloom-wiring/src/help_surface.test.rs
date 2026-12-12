//! The help surface: the names the November vocabulary rulings and the
//! 2026-12-03 CLI rulings give the command line, and the absence of the names
//! they replace on the commands each test lists (`assert_flags`). Three tests
//! walk the whole command tree: the one alias of `remove`, and the help words
//! `backend` and `-p/-f/-t`. A retired name on a command no test lists is not
//! caught here.

use super::*;

fn tree() -> Command {
    let nouns = Commands::new(
        Arc::new(crate::fixtures::host_snapshot()),
        crate::fixtures::VERSION,
    )
    .nouns();
    ctxloom_cli::command(crate::fixtures::VERSION, nouns)
}

/// The command at `path` (`"bundle edit"`), if the tree has one.
fn at<'a>(root: &'a Command, path: &str) -> Option<&'a Command> {
    path.split_whitespace()
        .try_fold(root, |at, name| at.find_subcommand(name))
}

fn must<'a>(root: &'a Command, path: &str) -> &'a Command {
    at(root, path).unwrap_or_else(|| panic!("`ctxloom {path}` is not a command"))
}

/// Whether `command` takes `name`: a flag's long spelling or a positional's id.
fn takes(command: &Command, name: &str) -> bool {
    command
        .get_arguments()
        .any(|a| a.get_long() == Some(name) || (a.get_long().is_none() && a.get_id() == name))
}

/// Every command of the tree, with its path.
fn every(root: &Command) -> Vec<(String, &Command)> {
    fn walk<'a>(at: &'a Command, path: &str, out: &mut Vec<(String, &'a Command)>) {
        for sub in at.get_subcommands() {
            let here = format!("{path} {}", sub.get_name()).trim().to_string();
            out.push((here.clone(), sub));
            walk(sub, &here, out);
        }
    }
    let mut out = Vec::new();
    walk(root, "", &mut out);
    out
}

fn assert_flags(root: &Command, path: &str, has: &[&str], lacks: &[&str]) {
    let command = must(root, path);
    for name in has {
        assert!(takes(command, name), "`ctxloom {path}` takes no `{name}`");
    }
    for name in lacks {
        assert!(
            !takes(command, name),
            "`ctxloom {path}` still takes the retired `{name}`"
        );
    }
}

/// The retired commands `profile modify`, `bundle view` and `deps unhold` no longer exist on the
/// command line.
#[test]
fn test_profile_modify_bundle_view_and_deps_unhold_are_gone() {
    let root = tree();
    for path in ["profile modify", "bundle view", "deps unhold"] {
        assert!(at(&root, path).is_none(), "`ctxloom {path}` still exists");
    }
}

/// No command keeps the retired alias `del`, leaving `rm` the one alias of `remove`.
#[test]
fn test_the_one_alias_of_remove_is_rm() {
    let root = tree();
    for (path, command) in every(&root) {
        let aliases: Vec<&str> = command.get_all_aliases().collect();
        assert!(
            !aliases.contains(&"del"),
            "`ctxloom {path}` keeps the retired alias `del`: {aliases:?}"
        );
    }
}

/// `bundle edit` takes `add-command`, `remove-command`, `add-mcp-server` and `remove-mcp-server`,
/// and none of the retired prompt and short `mcp` spellings.
#[test]
fn test_a_bundle_names_its_commands_and_mcp_servers_by_their_kind() {
    assert_flags(
        &tree(),
        "bundle edit",
        &[
            "add-command",
            "remove-command",
            "add-mcp-server",
            "remove-mcp-server",
        ],
        &["add-prompt", "remove-prompt", "add-mcp", "remove-mcp"],
    );
}

/// `profile edit` masks and unmasks by ref instead of the retired include/exclude flags, and
/// `profile create` takes the same `add-*` flags edit does rather than `parent` and `include`.
#[test]
fn test_a_profile_is_masked_and_unmasked_by_ref_and_created_with_the_flags_edit_takes() {
    let root = tree();
    assert_flags(
        &root,
        "profile edit",
        &["mask", "unmask", "add-parent", "add-bundle"],
        &[
            "exclude-fragment",
            "include-fragment",
            "exclude-mcp",
            "include-mcp",
        ],
    );
    assert_flags(
        &root,
        "profile create",
        &["add-parent", "add-bundle", "add-skill"],
        &["parent", "include"],
    );
}

/// `agent create` and `agent edit` name profiles with a repeatable `--profile`, not a plural
/// `--profiles`.
#[test]
fn test_an_agent_names_its_profiles_with_a_repeatable_profile() {
    let root = tree();
    for path in ["agent create", "agent edit"] {
        assert_flags(&root, path, &["profile"], &["profiles"]);
    }
}

/// Every export and materialize names its destination with `--to`, not `output`, `dest` or
/// `target`.
#[test]
fn test_every_export_and_target_names_its_destination_with_to() {
    let root = tree();
    assert_flags(&root, "bundle export", &["to"], &["output", "dest"]);
    assert_flags(&root, "bundle skill export", &["to"], &["output"]);
    assert_flags(&root, "profile export", &["to"], &["dest"]);
    assert_flags(&root, "project materialize", &["to"], &["target"]);
}

/// `--engine` names an engine program and `--container-tool` the container program, with the
/// retired `backend` and `runtime` spellings gone.
#[test]
fn test_what_names_a_program_is_engine_and_the_container_program_is_container_tool() {
    let root = tree();
    assert_flags(&root, "project materialize", &["engine"], &["backend"]);
    assert_flags(&root, "container build", &["engine"], &["backend"]);
    assert_flags(&root, "container build", &["container-tool"], &["runtime"]);
    assert_flags(&root, "container prune", &["container-tool"], &["runtime"]);
}

/// `search` filters with `--kind`, not the retired `--type`.
#[test]
fn test_search_filters_by_kind() {
    assert_flags(&tree(), "search", &["kind"], &["type"]);
}

/// A remote default is cleared with `unset` (not `clear`) and a hold is released with `undo`.
#[test]
fn test_a_default_is_cleared_with_unset_and_a_hold_released_with_undo() {
    let root = tree();
    assert_flags(&root, "remote default", &["unset"], &["clear"]);
    assert_flags(&root, "deps hold", &["undo"], &[]);
}

/// `deps pull` writes engine files with `--materialize`, and takes no `--yes`, which would mean
/// nothing there.
#[test]
fn test_deps_pull_writes_engine_files_with_materialize_and_yes_means_nothing_there() {
    assert_flags(&tree(), "deps pull", &["materialize"], &["yes"]);
}

/// Fragment, command, skill and MCP server are sub-nouns of `bundle`, each with its own verbs, and
/// no longer top-level; `mcp` is hidden plumbing whose one verb is the server an engine starts. The
/// bundle's MCP server has one `edit` (flags patch it, none opens the editor) and no `set`.
#[test]
fn test_the_item_nouns_are_sub_nouns_of_bundle_each_with_its_own_verbs() {
    let root = tree();
    for gone in ["fragment", "command", "skill"] {
        assert!(
            at(&root, gone).is_none(),
            "`ctxloom {gone}` is still a top-level command"
        );
    }
    // `mcp` is plumbing now: its one verb is the server an engine starts.
    let mcp = must(&root, "mcp");
    assert!(mcp.is_hide_set(), "`ctxloom mcp` is shown");
    let verbs: Vec<&str> = mcp.get_subcommands().map(Command::get_name).collect();
    assert_eq!(verbs, ["serve"]);
    let verbs_of = |path: &str| -> Vec<&str> {
        must(&root, path)
            .get_subcommands()
            .map(Command::get_name)
            .collect()
    };
    assert_eq!(
        verbs_of("bundle fragment"),
        ["list", "show", "premises", "create", "remove", "distill", "edit"]
    );
    assert_eq!(
        verbs_of("bundle command"),
        ["list", "show", "create", "remove", "distill", "edit"]
    );
    assert_eq!(
        verbs_of("bundle skill"),
        ["list", "show", "create", "remove", "export", "import"]
    );
    // One `edit`: flags patch it, none opens the editor; `set` is gone.
    assert_eq!(verbs_of("bundle mcp-server"), ["list", "show", "edit"]);
    assert_flags(
        &root,
        "bundle mcp-server edit",
        &[
            "ref",
            "command",
            "arg",
            "env",
            "url",
            "notes",
            "installation",
        ],
        &[],
    );
    assert_flags(&root, "bundle mcp-server show", &["ref"], &["name"]);
    for sub_noun in ["fragment", "command", "skill", "mcp-server"] {
        let bundle = must(&root, "bundle");
        assert!(
            bundle.find_subcommand(sub_noun).is_some(),
            "`ctxloom bundle {sub_noun}` is no command"
        );
    }
}

/// The worktrees are listed, never purged by a verb of their own; `session remove` takes a
/// session's with it (owner ruling 2026-12-03 (3)).
#[test]
fn test_session_worktrees_lists_and_purges_nothing() {
    let root = tree();
    let verbs: Vec<&str> = must(&root, "session worktrees")
        .get_subcommands()
        .map(Command::get_name)
        .collect();
    assert_eq!(verbs, ["list"]);
}

/// One list and one title verb (cli-ux-review F2, accepted): `session list` takes the words
/// `search` took, and `session title <harp> [TEXT]` sets the title (with text) or has the titler
/// write it again (without); `search`, `rename` and `retitle` are gone.
#[test]
fn test_sessions_have_one_list_and_one_title_verb() {
    let root = tree();
    for gone in ["session search", "session rename", "session retitle"] {
        assert!(at(&root, gone).is_none(), "`ctxloom {gone}` still exists");
    }
    assert_flags(
        &root,
        "session list",
        &["query", "all", "state", "oneshots", "ended"],
        &[],
    );
    assert_flags(&root, "session title", &["harp", "text"], &[]);
}

/// The permission asks waiting for the person are `session asks [--session HARP]`, answered by
/// `session answer`, a verb of its own, not the `approvals` group with an `answer` under it (cli-
/// ux-review F2 and driving-print, accepted).
#[test]
fn test_session_asks_lists_and_session_answer_answers_and_approvals_is_gone() {
    let root = tree();
    assert!(
        at(&root, "session approvals").is_none(),
        "`ctxloom session approvals` still exists"
    );
    assert_flags(&root, "session asks", &["session"], &[]);
    assert!(
        must(&root, "session asks")
            .get_subcommands()
            .next()
            .is_none(),
        "`ctxloom session asks` has verbs of its own"
    );
    assert_flags(
        &root,
        "session answer",
        &["session", "first", "second", "third"],
        &[],
    );
}

/// One destroyer (cli-ux-review F2, accepted): `session remove` takes `--older-than` and `--all`
/// and, with neither a session nor an age, the configured age; `session sweep` is gone. A plain
/// build has no `remove` at all, so its flags are checked only when it exists.
#[test]
fn test_session_remove_is_the_one_destroyer_and_sweep_is_gone() {
    let root = tree();
    assert!(
        at(&root, "session sweep").is_none(),
        "`ctxloom session sweep` still exists"
    );
    if at(&root, "session remove").is_some() {
        assert_flags(
            &root,
            "session remove",
            &["older-than", "all", "yes", "even-if-live"],
            &["purge-older-than", "all-projects"],
        );
    }
}

/// `manage`, `materialize`, `clean`, `trust` and `key` are verbs of the `project` noun, in that
/// order, no longer top-level, and each keeps the flags it had, plus the confirmation the review's
/// fix lines add.
#[test]
fn test_project_is_the_noun_manage_materialize_clean_trust_and_key_moved_under() {
    let root = tree();
    for gone in ["manage", "materialize", "clean", "trust", "key"] {
        assert!(
            at(&root, gone).is_none(),
            "`ctxloom {gone}` is still a top-level command"
        );
    }
    for path in [
        "project list",
        "project trust",
        "project materialize",
        "project clean",
        "project remint",
        "project uninstall",
        "project hooks",
        "project statusline",
        "project key export",
        "project key import",
    ] {
        assert!(at(&root, path).is_some(), "`ctxloom {path}` is no command");
    }
    let verbs: Vec<&str> = must(&root, "project")
        .get_subcommands()
        .map(Command::get_name)
        .collect();
    assert_eq!(
        verbs,
        [
            "remint",
            "list",
            "trust",
            "materialize",
            "clean",
            "uninstall",
            "hooks",
            "statusline",
            "key"
        ]
    );
    // What each took where it was, and what the review's fix lines add: a
    // verb that removes confirms, and a project selector is the global `--root`.
    assert_flags(&root, "project trust", &["undo", "yes"], &[]);
    assert_flags(&root, "project uninstall", &["yes"], &[]);
    assert_flags(&root, "project statusline", &["undo", "yes"], &[]);
    assert_flags(&root, "project hooks", &["event", "profile"], &[]);
    assert_flags(&root, "project materialize", &["to", "engine"], &["target"]);
    assert_flags(&root, "project key export", &["file"], &["project"]);
    assert_flags(&root, "project key import", &["file"], &["project"]);
}

/// Every word a command, a flag or a positional says of itself.
fn words(root: &Command) -> Vec<(String, String)> {
    let mut said = Vec::new();
    for (path, command) in every(root) {
        for text in [
            command.get_about(),
            command.get_long_about(),
            command.get_after_help(),
            command.get_after_long_help(),
        ]
        .into_iter()
        .flatten()
        {
            said.push((path.clone(), text.to_string()));
        }
        for arg in command.get_arguments() {
            for text in [arg.get_help(), arg.get_long_help()].into_iter().flatten() {
                said.push((format!("{path} --{}", arg.get_id()), text.to_string()));
            }
            said.push((format!("{path} {}", arg.get_id()), arg.get_id().to_string()));
        }
    }
    said
}

/// No help text anywhere on the command tree says `backend`, the retired word for an engine.
#[test]
fn test_no_help_text_says_backend() {
    for (at, text) in words(&tree()) {
        assert!(
            !text.to_lowercase().contains("backend"),
            "`ctxloom {at}` says backend: {text}"
        );
    }
}

/// `run` takes `-p` and `-t` and no short for `--fragment`: a help text that speaks of "-p/-f/-t"
/// names a flag that is not there.
#[test]
fn test_no_help_text_cites_a_short_flag_run_does_not_take() {
    for (at, text) in words(&tree()) {
        assert!(
            !text.contains("-p/-f/-t"),
            "`ctxloom {at}` cites short flags that are not all there: {text}"
        );
    }
}

/// A noun with a writing verb (create, edit, set, remove, add, import) is never described as
/// "Inspect...".
#[test]
fn test_a_noun_that_writes_is_not_described_as_inspecting() {
    let root = tree();
    let writes = ["create", "edit", "set", "remove", "add", "import"];
    for command in root.get_subcommands() {
        let writes_too = command
            .get_subcommands()
            .any(|s| writes.contains(&s.get_name()));
        let about = command
            .get_about()
            .map(|a| a.to_string())
            .unwrap_or_default();
        assert!(
            !(writes_too && about.starts_with("Inspect")),
            "`ctxloom {}` writes, and says \"{about}\"",
            command.get_name()
        );
    }
}

/// The root names the data directory `--data-dir`, and the retired `--home-dir`, `--verbose` and
/// `-v` are gone.
#[test]
fn test_the_daemon_root_is_data_dir_and_verbose_is_gone() {
    let root = tree();
    assert!(takes(&root, "data-dir"), "the root takes no --data-dir");
    for retired in ["home-dir", "verbose"] {
        assert!(!takes(&root, retired), "the root still takes --{retired}");
    }
    assert!(
        root.get_arguments().all(|a| a.get_short() != Some('v')),
        "-v is not a flag"
    );
}

/// The global options are printed in full on the root help alone, and no subcommand's help reprints
/// them.
#[test]
fn test_the_global_options_are_in_full_on_the_root_help_alone() {
    let mut root = tree();
    let root_help = root.render_long_help().to_string();
    for flag in ["--format", "--data-dir", "--root", "--degraded"] {
        assert!(root_help.contains(flag), "the root help lacks {flag}");
    }
    for path in [
        "bundle list",
        "session list",
        "doctor",
        "run",
        "daemon status",
    ] {
        let mut command = must(&root, path).clone();
        let help = command.render_long_help().to_string();
        for flag in ["--format", "--data-dir", "--degraded", "--config-set"] {
            assert!(
                !help.contains(flag),
                "`ctxloom {path} --help` reprints the global {flag}:\n{help}"
            );
        }
    }
}

/// Retired overlapping flags are gone: `materialize` has no `--force` or `--global`, `deps pull`
/// says `--reinstall` and the distillers `--again` where `--force` was, and `doctor` has no `fix`,
/// `all` or `force`.
#[test]
fn test_one_flag_means_overwrite_and_one_means_every_project() {
    let root = tree();
    // `materialize --force` ("write the user-global scope too") was read by
    // nothing, so it is gone rather than renamed.
    assert_flags(&root, "project materialize", &[], &["force", "global"]);
    assert_flags(&root, "deps pull", &["reinstall"], &["force"]);
    for path in [
        "bundle fragment distill",
        "bundle command distill",
        "bundle distill",
    ] {
        assert_flags(&root, path, &["again"], &["force"]);
    }
    assert_flags(&root, "doctor", &[], &["fix", "all", "force"]);
}

/// `init` is the one setup verb and `doctor` the one health verb: the `manage`, `config create`,
/// `auth` and `container check` commands they replace are gone.
#[test]
fn test_init_is_the_one_setup_verb_and_doctor_the_one_health_verb() {
    let root = tree();
    for path in [
        "manage install",
        "manage check",
        "manage hooks check",
        "manage gitignore",
        "config create",
        "auth",
        "container check",
    ] {
        assert!(at(&root, path).is_none(), "`ctxloom {path}` still exists");
    }
    assert_flags(&root, "init", &["engine", "no-pull", "dry-run"], &["print"]);
    assert_flags(&root, "doctor", &["check", "strict", "deps"], &[]);
}

/// `run` has no `-f` or `-r` short flag, so the short spellings stay free.
#[test]
fn test_run_has_no_short_flags_for_fragment_and_command() {
    let root = tree();
    let run = must(&root, "run");
    for arg in run.get_arguments() {
        assert!(
            !matches!(arg.get_short(), Some('f' | 'r')),
            "`ctxloom run --{}` still has the short -{}",
            arg.get_id(),
            arg.get_short().unwrap_or(' ')
        );
    }
}

/// No help text carries a draft marker, a plan step number or the retired `runtime: container`
/// value.
#[test]
fn test_no_help_text_cites_a_plan_step_or_a_runtime_value_that_is_gone() {
    for (at, text) in words(&tree()) {
        for gone in ["DRAFT", "step 10", "runtime: container"] {
            assert!(
                !text.contains(gone),
                "`ctxloom {at}` says \"{gone}\": {text}"
            );
        }
    }
}

/// The refusal that says what `ctxloom run` needs to run names only flags `run` takes: a flag it
/// names must exist on `run`, by long or short spelling, and it names at least one.
#[test]
fn test_the_no_prompt_refusal_names_only_flags_run_takes() {
    let catalog = presentation::Catalog::en_us(&[runs::EN_US]).unwrap();
    let said = catalog.message(&runs::RunRejection::NoPrompt);
    let root = tree();
    let run = must(&root, "run");
    let mut named = 0;
    for word in said.split_whitespace() {
        let word = word.trim_end_matches([',', '.', ';']);
        let takes_it = if let Some(long) = word.strip_prefix("--") {
            takes(run, long)
        } else if let Some(short) = word.strip_prefix('-').and_then(|s| s.chars().next()) {
            run.get_arguments().any(|a| a.get_short() == Some(short))
        } else {
            continue;
        };
        named += 1;
        assert!(
            takes_it,
            "`ctxloom run` takes no `{word}`, yet says: {said}"
        );
    }
    assert!(named > 0, "the refusal names no flag at all: {said}");
}
