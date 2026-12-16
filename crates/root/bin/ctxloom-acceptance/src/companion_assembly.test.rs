//! Companion loadouts in the shared assembly (virtuous-word, companions
//! slice 1), through the binary: a registered companion's fragments reach
//! `materialize`, `context assemble` and `run --dry-run`; `--no-companions` and
//! `CTXLOOM_NO_COMPANIONS` run none; a companion that fails never fails the
//! command. The companion is the stub, a compiled program the binary execs.

use super::companion_stub::{Misbehaving, Stub};
use super::library::Project;
use crate::tests::files;

const OWN: &str = "FRAGMENT-BODY-own";
const MARKER: &str = "STUB-COMPANION-GUIDANCE-MARKER";
const LATER: &str = "STUB-COMPANION-PREMISED-BODY";

const LOADOUT: &str = "run:\n  version: 1.0.0\n  fragments:\n    guidance:\n      content: STUB-COMPANION-GUIDANCE-MARKER\n    later:\n      premise: you are about to do the later thing\n      content: STUB-COMPANION-PREMISED-BODY\n";

/// A project whose profile `dev` carries one fragment of its own, and a stub
/// companion `acme` registered with `loadout`.
fn world(loadout: &str) -> (Project, Stub, file_system::Rooted) {
    let project = Project::initialized();
    project.bundle("demo");
    project.fragment("demo", "own");
    project.profile("dev", "demo");
    let dir = files::root();
    let stub = Stub::install(dir.root(), "acme", loadout);
    project.put_on_path(stub.bin());
    let args = stub.add_args("acme");
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let ran = project.run(&args);
    ran.succeeds();
    (project, stub, dir)
}

fn assembled(project: &Project, env: &[(&str, &str)], flags: &[&str]) -> super::Ran {
    let mut args: Vec<&str> = flags.to_vec();
    args.extend(["context", "assemble", "-p", "dev", "--format", "json"]);
    project.run_with(env, &args)
}

/// A registered companion's fragment reaches `context assemble` after the profile's own, named under the companion's loadout, while a premised fragment is held back.
#[test]
fn a_registered_companions_fragment_reaches_context_assemble() {
    if !files::runs_scripts() {
        return;
    }
    let (project, _stub, _dir) = world(LOADOUT);
    let ran = assembled(&project, &[], &[]);
    ran.succeeds();
    let doc = ran.json()["assembled_context"].clone();
    let context = doc["context"].as_str().unwrap();
    assert!(
        context.contains(OWN) && context.contains(MARKER),
        "{context}"
    );
    assert!(
        context.find(OWN) < context.find(MARKER),
        "after the selected"
    );
    assert!(
        !context.contains(LATER),
        "a premise holds it back: {context}"
    );
    // OD-40 (design §1.2): a companion's fragment is named under its
    // loadout, `projects/{project}/companions/acme/bundles/loadout`.
    assert!(
        doc["fragments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["fragment"]
                .as_str()
                .is_some_and(|name| name.starts_with("projects/")
                    && name.ends_with("/companions/acme/bundles/loadout/fragments/guidance"))),
        "{doc}"
    );
    assert_eq!(ran.stderr, "", "nothing to warn of");
}

/// A registered companion's fragment reaches the materialized CLAUDE.md and a dry run's context, and its premised fragment does not.
#[test]
fn a_registered_companions_fragment_reaches_materialize_and_run() {
    if !files::runs_scripts() {
        return;
    }
    let (project, _stub, _dir) = world(LOADOUT);
    project
        .run(&[
            "project",
            "materialize",
            "dev",
            "--to",
            "out",
            "--engine",
            "claude-code",
        ])
        .succeeds();
    project.file_contains("out/CLAUDE.md", MARKER);
    project.file_contains("out/CLAUDE.md", OWN);
    project.file_lacks("out/CLAUDE.md", LATER);
    let run = project.run(&["run", "--dry-run", "-p", "dev", "--format", "json"]);
    run.succeeds();
    assert!(run.json()["run"]["context"]
        .as_str()
        .unwrap()
        .contains(MARKER));
}

const ITEMS: &str = "run:\n  version: 1.0.0\n  hooks:\n    pre_tool:\n      - command: acme-guard\n        tool: shell\n        type: command\n  commands:\n    check:\n      description: Acme check\n      content: ACME-CHECK-BODY\n  mcp:\n    acme-tool:\n      command: acme-mcp\n";

fn materialized(project: &Project, flags: &[&str]) {
    let mut args: Vec<&str> = flags.to_vec();
    args.extend([
        "project",
        "materialize",
        "dev",
        "--to",
        "out",
        "--engine",
        "claude-code",
    ]);
    project.run(&args).succeeds();
}

/// A companion's hooks, commands and MCP servers reach the materialized engine files, a shell hook mapped to the engine's tool names.
#[test]
fn a_registered_companions_hooks_commands_and_servers_reach_materialize() {
    if !files::runs_scripts() {
        return;
    }
    let (project, _stub, _dir) = world(ITEMS);
    materialized(&project, &[]);
    project.file_contains("out/.claude/settings.json", "acme-guard");
    project.file_contains("out/.claude/settings.json", "Bash|PowerShell");
    project.file_contains("out/.claude/commands/acme-check.md", "ACME-CHECK-BODY");
    project.file_contains("out/.mcp.json", "acme-mcp");
}

/// With `--no-companions`, none of a companion's hooks, commands or MCP servers are materialized.
#[test]
fn no_companions_delivers_none_of_their_hooks_commands_or_servers() {
    if !files::runs_scripts() {
        return;
    }
    let (project, _stub, _dir) = world(ITEMS);
    materialized(&project, &["--no-companions"]);
    project.file_lacks("out/.claude/settings.json", "acme-guard");
    project.file_is_absent("out/.claude/commands/acme-check.md");
    project.file_is_absent("out/.mcp.json");
}

/// A companion's premised fragment is listed in the premise index under its loadout, and is delivered when named directly.
#[test]
fn a_premised_companion_fragment_is_offered_in_the_premise_index_and_delivered_when_named() {
    if !files::runs_scripts() {
        return;
    }
    let (project, _stub, _dir) = world(LOADOUT);
    let premises = project.run(&["bundle", "fragment", "premises", "--format", "json"]);
    premises.succeeds();
    // OD-40: the `PremiseIndex` names the companion's fragment by its
    // resource name, below the companion's loadout.
    premises
        .contains("/companions/acme/bundles/loadout/fragments/later\"")
        .contains("you are about to do the later thing");
    let named = project.run(&[
        "context",
        "assemble",
        "-f",
        "ctxloom+companion:acme#fragments/later",
        "--format",
        "json",
    ]);
    named.succeeds();
    assert!(named.json()["assembled_context"]["context"]
        .as_str()
        .unwrap()
        .contains(LATER));
}

/// `--no-companions` and `CTXLOOM_NO_COMPANIONS=1` each run no companion at all, while `CTXLOOM_NO_COMPANIONS=0` still runs them.
#[test]
fn no_companions_runs_none_by_flag_or_by_environment() {
    if !files::runs_scripts() {
        return;
    }
    let (project, stub, _dir) = world(LOADOUT);
    // The companion would hang now: were it run, the command would wait out
    // the probe's limit and warn. Neither happens.
    let _ = stub.misbehaving(Misbehaving::Hangs);
    let started = std::time::Instant::now();
    let by_flag = assembled(&project, &[], &["--no-companions"]);
    by_flag.succeeds();
    let by_env = assembled(&project, &[("CTXLOOM_NO_COMPANIONS", "1")], &[]);
    by_env.succeeds();
    for ran in [&by_flag, &by_env] {
        let context = ran.json()["assembled_context"]["context"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(
            context.contains(OWN) && !context.contains(MARKER),
            "{context}"
        );
        assert_eq!(ran.stderr, "", "nothing ran, nothing to warn of");
    }
    assert!(
        started.elapsed() < std::time::Duration::from_secs(3),
        "a companion was run: {:?}",
        started.elapsed()
    );
    // Without the switch it is run (and hangs, and is said).
    let off = assembled(&project, &[("CTXLOOM_NO_COMPANIONS", "0")], &[]);
    off.succeeds().contains("loadout probe failed");
    assert!(!off.json()["assembled_context"]["context"]
        .as_str()
        .unwrap()
        .contains(MARKER));
}

/// A companion that exits with a failure status contributes nothing and is not warned of; the command still succeeds.
#[test]
fn a_companion_that_exits_with_a_status_offers_no_loadout_quietly() {
    if !files::runs_scripts() {
        return;
    }
    let (project, stub, _dir) = world(LOADOUT);
    let _ = stub.misbehaving(Misbehaving::Exits(3));
    let ran = assembled(&project, &[], &[]);
    ran.succeeds();
    assert!(ran.json()["assembled_context"]["context"]
        .as_str()
        .unwrap()
        .contains(OWN));
    assert!(!ran.json()["assembled_context"]["context"]
        .as_str()
        .unwrap()
        .contains(MARKER));
    assert_eq!(ran.stderr, "");
}

/// A companion that hangs is cut off at its limit with a warning naming it, and the command still succeeds without its fragment.
#[test]
fn a_companion_that_hangs_costs_its_limit_and_a_warning_never_the_command() {
    if !files::runs_scripts() {
        return;
    }
    let (project, stub, _dir) = world(LOADOUT);
    let _ = stub.misbehaving(Misbehaving::Hangs);
    let ran = assembled(&project, &[], &[]);
    ran.succeeds().contains("loadout probe failed");
    assert!(ran.said_words().contains("acme"), "{}", ran.stderr);
    let context = ran.json()["assembled_context"]["context"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        context.contains(OWN) && !context.contains(MARKER),
        "{context}"
    );
}

/// A loadout that does not parse, or has no run section, is warned of as unparseable and the command still succeeds.
#[test]
fn a_loadout_that_will_not_parse_is_a_warning_never_the_command() {
    if !files::runs_scripts() {
        return;
    }
    // `companion add` asks only that something be printed; what it prints is
    // judged where it is used.
    for bad in [
        "not: a loadout\n",
        "run: [\n",
        "init:\n  tooling:\n    - a\n",
    ] {
        let (project, _stub, _dir) = world(bad);
        let ran = assembled(&project, &[], &[]);
        ran.succeeds().contains("unparseable loadout");
        assert!(
            ran.json()["assembled_context"]["context"]
                .as_str()
                .unwrap()
                .contains(OWN),
            "{bad:?}"
        );
    }
}

/// A loadout with keys ctxloom does not know is still used, and each unknown key is named in a warning.
#[test]
fn a_loadout_with_a_key_ctxloom_does_not_know_is_used_and_the_key_said() {
    if !files::runs_scripts() {
        return;
    }
    let loadout = format!("{LOADOUT}  frobnicate: yes\ninit:\n  toling: x\n");
    let (project, _stub, _dir) = world(&loadout);
    let ran = assembled(&project, &[], &[]);
    ran.succeeds();
    let context = ran.json()["assembled_context"]["context"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        context.contains(OWN) && context.contains(MARKER),
        "{context}"
    );
    for key in ["frobnicate", "toling"] {
        assert!(ran.said_words().contains(key), "{}", ran.stderr);
    }
    assert!(!ran.said_words().contains("unparseable"), "{}", ran.stderr);
}

/// A registered companion whose program is not on PATH is warned of by name, and the other companions still contribute.
#[test]
fn a_companion_whose_program_is_gone_is_a_warning_never_the_command() {
    if !files::runs_scripts() {
        return;
    }
    let (project, _stub, _dir) = world(LOADOUT);
    let home = project.read_home(".ctxloom/library/config.yaml").unwrap();
    project.write_home(
        ".ctxloom/library/config.yaml",
        &format!("{home}  gone: {{}}\n"),
    );
    let ran = assembled(&project, &[], &[]);
    ran.succeeds()
        .contains("registered but its program ctxloom-companion-gone is not on PATH here");
    let context = ran.json()["assembled_context"]["context"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(context.contains(MARKER), "the others still contribute");
}

/// Commands that assemble no context, such as `bundle list` and `profile list`, run no companion.
#[test]
fn companions_are_not_run_for_a_command_that_assembles_nothing() {
    if !files::runs_scripts() {
        return;
    }
    let (project, stub, _dir) = world(LOADOUT);
    let _ = stub.misbehaving(Misbehaving::Hangs);
    let started = std::time::Instant::now();
    project.run(&["bundle", "list"]).succeeds();
    project.run(&["profile", "list"]).succeeds();
    assert!(started.elapsed() < std::time::Duration::from_secs(3));
}
