//! The program's nouns: the library's, with the publishing verbs added to
//! `bundle`, and the remote and dependency ones.

use super::*;
use crate::compose::{engines, DepsPuller, SetupRefresh};
use coded_diagnostic::Diagnostic;
use deps_application::{ProjectRefresh, Refresh};
use setup_application::Puller;

use presentation::Format;

fn verbs(noun: &Command) -> Vec<String> {
    noun.get_subcommands()
        .map(|c| c.get_name().to_string())
        .collect()
}

/// The command line carries the library's nouns and the dependency ones, with `bundle` mounted once
/// though two crates contribute verbs to it.
#[test]
fn test_the_nouns_are_the_librarys_and_the_dependency_ones() {
    let nouns = Commands::new(
        Arc::new(crate::fixtures::host_snapshot()),
        crate::fixtures::VERSION,
    )
    .nouns();
    let names: Vec<&str> = nouns.iter().map(Command::get_name).collect();
    for noun in ["bundle", "profile", "search", "remote", "deps"] {
        assert!(names.contains(&noun), "{noun} in {names:?}");
    }
    assert_eq!(names.iter().filter(|n| **n == "bundle").count(), 1);
}

/// `push` and `move` are added to `bundle` alone, beside its library verbs, and never to `profile`
/// or `agent`.
#[test]
fn test_only_the_bundle_noun_gains_the_publishing_verbs() {
    let nouns = Commands::new(
        Arc::new(crate::fixtures::host_snapshot()),
        crate::fixtures::VERSION,
    )
    .nouns();
    let find = |name: &str| nouns.iter().find(|n| n.get_name() == name).expect(name);
    let bundle = verbs(find("bundle"));
    assert!(bundle.contains(&"push".to_string()) && bundle.contains(&"move".to_string()));
    assert!(
        bundle.contains(&"list".to_string()),
        "the library's verbs stay: {bundle:?}"
    );
    for other in ["profile", "agent"] {
        let verbs = verbs(find(other));
        assert!(
            !verbs.contains(&"push".to_string()) && !verbs.contains(&"move".to_string()),
            "{other}: {verbs:?}"
        );
    }
}

pub(crate) use crate::fixtures::{world_without_programs, World, WorldCommands};

pub(crate) use crate::fixtures::{run_line, try_line};

/// The names of the files under `dir`, relative to it, sorted.
fn files_under(dir: &std::path::Path) -> Vec<String> {
    fn walk(root: &std::path::Path, at: &std::path::Path, out: &mut Vec<String>) {
        for (name, is_dir) in crate::fixtures::entries(at) {
            let path = at.join(name);
            if is_dir {
                walk(root, &path, out);
            } else {
                out.push(path.strip_prefix(root).unwrap().display().to_string());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// The composed engines are claude-code first, then opencode, then the mocks, in that order, since
/// the order is the default pick.
#[test]
fn test_the_engines_composed_in_are_claude_first_then_opencode_then_the_mocks() {
    assert_eq!(
        engines().names(),
        [
            "claude-code",
            "opencode",
            "mock",
            "mock-launch",
            "mock-lossy",
            "mock-noskills"
        ]
    );
}

/// Every engine the build names (the schema's `type` branches, the valid-engines list) is
/// registered, opencode with them (ruling 58); Go's config-schema enum test.
#[test]
fn test_every_engine_the_build_names_is_registered() {
    let mut named: Vec<String> = ctxloom_compose::library_build::declared_engines()
        .names()
        .into_iter()
        .map(ToString::to_string)
        .collect();
    let mut registered = engines().names();
    named.sort();
    registered.sort();
    assert_eq!(registered, named);
}

/// A library verb that still runs in process answers over the world's home: a bare `agent default`
/// says no default is set. The library's reads are the daemon's, and a unit test starts no daemon.
#[test]
fn test_a_library_command_is_run_over_the_home() {
    let world = World::new("library");
    // A verb still in process (the library's reads are the daemon's since
    // step 10a U2, and a unit test starts no daemon; `agent default` is a
    // write's verb, its bare form the default it would change).
    let (code, out, err) =
        try_line(&mut world.commands(), Format::Text, &["agent", "default"]).unwrap();
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (16, "No default agent set.\n", "")
    );
}

/// `clean` is a daemon write (`Clean`), never run in process (step 10b U9): with no daemon to be
/// had (this world has none), it fails and takes nothing. Its targets' paths are reclaim-
/// application's to join.
#[test]
fn test_clean_asks_the_daemon_and_takes_nothing_without_one() {
    let world = World::new("setup");
    let cached = world.dir.join("home/.ctxloom/cache/bundles/kept.txt");
    crate::fixtures::mkdirs(cached.parent().expect("a directory"));
    crate::fixtures::put_mode(&cached, "cached", 0o644);
    let failed = try_line(
        &mut world.commands(),
        Format::Json,
        &["project", "clean", "--yes"],
    );
    let Err(failure) = failed else {
        panic!("clean ran in process")
    };
    let code = coded_diagnostic::Diagnostic::code(failure.cause.as_ref()).to_string();
    assert!(code.starts_with("daemon-"), "{code}");
    assert!(crate::fixtures::exists(&cached), "nothing taken");
}

/// A bare `project` is `project list`, as a bare noun lists: it asks the daemon for the trusted
/// projects (this world has none, so it fails as `project list` does), and never succeeds silently
/// doing nothing (cli-ux-review F5).
#[test]
fn test_a_bare_project_lists_as_project_list_does() {
    let code_of = |line: &[&str]| {
        let world = World::new("setup");
        match try_line(&mut world.commands(), Format::Json, line) {
            Ok(ran) => panic!("{line:?} went on without a daemon: {ran:?}"),
            Err(failure) => coded_diagnostic::Diagnostic::code(failure.cause.as_ref()).to_string(),
        }
    };
    let listed = code_of(&["project", "list"]);
    assert!(listed.starts_with("daemon-"), "{listed}");
    assert_eq!(code_of(&["project"]), listed);
}

/// `deps check`, `remote discover`, `bundle push` and `bundle move` are the daemon's calls
/// (CheckDependencies, DiscoverRemotes, PushBundle, MoveBundle), never run in process: with no
/// daemon to be had (this world has none) each fails asking it.
#[test]
fn test_the_dependency_commands_that_run_git_ask_the_daemon_and_run_nothing_without_one() {
    let world = World::new("deps");
    for line in [
        &["deps", "check"][..],
        &["remote", "discover"],
        &["bundle", "push", "nosuch"],
        &["bundle", "move", "nosuch", "--to", "elsewhere"],
    ] {
        let Err(failure) = try_line(&mut world.commands(), Format::Json, line) else {
            panic!("{line:?} ran in process")
        };
        let code = coded_diagnostic::Diagnostic::code(failure.cause.as_ref()).to_string();
        assert!(code.starts_with("daemon-"), "{line:?}: {code}");
    }
}

/// The hook service answers through the engine's codec: known engine events yield an event or a
/// missing-harp note, a stop answers `{}`, and an engine nobody knows is an error.
#[test]
fn test_the_hooks_answer_through_the_engines_codec() {
    use hook_cli::HookService;
    let world = World::new("hooks");
    let mut commands = world.commands();
    let hooks = commands.hooks().ok().unwrap();
    for native in ["SessionStart", "PostToolUse", "Stop"] {
        let answer = hooks.execute("claude-code", native, "{}", "").ok().unwrap();
        assert!(answer.event.is_some() || answer.harp_missing, "{native}");
    }
    assert_eq!(
        hooks
            .execute("claude-code", "Stop", "{}", "x")
            .ok()
            .unwrap()
            .stdout,
        "{}\n"
    );
    assert!(hooks.execute("nosuch", "Stop", "{}", "x").is_err());
}

/// What a refresh preview names: each engine, what it would write and release.
fn planned(refresh: &Refresh) -> Vec<(String, Vec<String>, Vec<String>)> {
    refresh
        .engines
        .iter()
        .map(|e| (e.engine.clone(), e.wrote.clone(), e.released.clone()))
        .collect()
}

/// A refresh without consent only previews the project: it names the target and each engine, and
/// writes no file. Everything rides claude's launch (owner ruling 2026-11-12), so with nothing at
/// rest there is nothing to write or give back.
#[test]
fn test_a_refresh_without_consent_previews_the_project_and_writes_nothing() {
    let world = World::new("preview");
    let here = world.env().cwd().unwrap().display().to_string();
    let mut commands = world.commands();
    let wired = commands.wired().ok().unwrap();
    let refresh = SetupRefresh {
        setup: &wired.surface,
        flags: client_args::Flags::default(),
    };
    let preview = refresh.refresh(false).ok().unwrap();
    assert_eq!(preview.target, here);
    // Everything rides claude's launch (owner ruling 2026-11-12): with
    // nothing at rest there is nothing to write or give back, and the
    // context it carries on the launch is left alone.
    assert_eq!(
        planned(&preview),
        [("claude-code".to_string(), vec![], vec![])]
    );
    assert!(files_under(std::path::Path::new(&here)).is_empty());
}

/// A refresh plans for the engines the command's own flags choose (here a `--config-set` of the
/// agent's engine), not the config alone.
#[test]
fn test_a_refresh_is_asked_for_the_flags_of_the_command() {
    let world = World::new("flags");
    let mut commands = world.commands();
    let wired = commands.wired().ok().unwrap();
    let refresh = SetupRefresh {
        setup: &wired.surface,
        flags: client_args::Flags {
            config_set: vec!["agents.m.engine.use=mock".to_string()],
            ..client_args::Flags::default()
        },
    };
    let preview = refresh.refresh(false).ok().unwrap();
    let engines: Vec<String> = planned(&preview).into_iter().map(|e| e.0).collect();
    assert_eq!(engines, ["mock"]);
}

/// A consented refresh gives back what an earlier materialize wrote at rest, which the launch
/// carries now, and answers its target; the preview names the hooks it would release before it
/// does.
#[test]
fn test_a_consented_refresh_writes_the_project_and_answers_its_target() {
    let world = World::new("write");
    let here = world.env().cwd().unwrap();
    let mut commands = world.commands();
    let wired = commands.wired().ok().unwrap();
    let refresh = SetupRefresh {
        setup: &wired.surface,
        flags: client_args::Flags::default(),
    };
    // What an earlier materialize wrote at rest, which the launch carries
    // now: the refresh gives it back.
    wired
        .surface
        .materialize(&setup_application::MaterializeRequest {
            yes: true,
            ..setup_application::MaterializeRequest::default()
        })
        .ok()
        .unwrap();
    let settings = here.join(".claude/settings.json");
    assert!(
        crate::fixtures::fs().exists(&settings).unwrap(),
        "materialized at rest"
    );
    let preview = refresh.refresh(false).ok().unwrap();
    assert!(
        planned(&preview)[0].2.contains(&"hooks".to_string()),
        "{:?}",
        planned(&preview)
    );
    let done = refresh.refresh(true).ok().unwrap();
    assert_eq!(done.target, here.display().to_string());
    assert!(done.engines.is_empty());
    let left = crate::fixtures::fs()
        .read_to_string(&settings)
        .unwrap_or_default();
    assert!(!left.contains("SessionStart"), "{left}");
}

const ORIGIN: &str = "file:///srv/origin.git";

/// The pull a init ends with, over fakes: `dev` drawing on
/// origin's demo bundle, which is not yet installed.
fn unpulled() -> (Arc<deps_application::fakes::FakeFiles>, DepsPuller) {
    use deps_application::fakes::Fixture;
    let fx = Fixture::new();
    fx.origin("origin", ORIGIN);
    fx.profile("dev", &[&Fixture::reference(ORIGIN, "demo")]);
    let Fixture { files, deps, .. } = fx;
    (files, DepsPuller(Rc::new(deps)))
}

/// A pull answers how many bundles it installed: one the first time, none once they are in.
#[test]
fn test_the_pull_answers_how_many_it_installed() {
    let (_, puller) = unpulled();
    assert_eq!(puller.pull(), Ok(1));
    assert_eq!(puller.pull(), Ok(0));
}

/// A pull whose install fails is the pull-failed error carrying how many it could not install,
/// never a count that hides the failure.
#[test]
fn test_a_pull_that_could_not_install_is_an_error_not_a_count() {
    let (files, puller) = unpulled();
    files.fail_installs(true);
    let said = puller.pull().unwrap_err();
    assert_eq!(said.code(), "deps-application-pull-failed", "{said}");
    assert!(said.to_string().contains("count=1"), "{said}");
}

/// A pull drawing on a remote nobody registered is refused with the not-registered code instead of
/// installing from a stranger.
#[test]
fn test_a_pull_that_is_refused_answers_the_refusal_code() {
    use deps_application::fakes::Fixture;
    let fx = Fixture::new();
    fx.profile(
        "dev",
        &[&Fixture::reference("file:///srv/stranger.git", "demo")],
    );
    let puller = DepsPuller(Rc::new(fx.deps));
    let said = puller.pull().unwrap_err();
    assert_eq!(said.code(), "deps-application-not-registered", "{said}");
}

/// The daemon's own processes have no standard output: their stderr is their log, so a death says
/// why there (a spawned daemon that loses the lock says `instance-held` in it). Their failure is
/// never a document on stdout; `daemon status` still answers one.
#[test]
fn test_the_daemons_own_verbs_say_their_failure_on_the_error_stream() {
    let commands = Commands::new(
        Arc::new(crate::fixtures::host_snapshot()),
        crate::fixtures::VERSION,
    );
    let program = Command::new("ctxloom")
        .subcommand_required(true)
        .subcommands(commands.nouns());
    let answering = |line: &[&str]| {
        let matches = program
            .clone()
            .try_get_matches_from(std::iter::once("ctxloom").chain(line.iter().copied()))
            .unwrap();
        let call = Call::with_globals(
            &matches,
            Some(Format::Json),
            Format::Json,
            client_args::Flags::default(),
        );
        commands.answering(&call)
    };
    for line in [&["daemon", "serve"][..], &["daemon", "supervise"]] {
        assert_eq!(
            answering(line),
            ctxloom_presentation::Answering::Log,
            "{line:?}"
        );
    }
    assert_eq!(
        answering(&["daemon", "status"]),
        ctxloom_presentation::Answering::Document
    );
}

/// Only the `hook` noun is an engine's hook. `deck` is routed with the sessions as `hook` is,
/// but it is a command a person runs at a terminal that no engine launched: taking it for a hook
/// made a hand-started `ctxloom deck` do nothing at all, exit 0, whatever its flags.
#[test]
fn test_only_the_hook_noun_is_a_hook_though_deck_and_session_share_its_route() {
    let commands = Commands::new(
        Arc::new(crate::fixtures::host_snapshot()),
        crate::fixtures::VERSION,
    );
    let is_hook = |line: &[&str]| {
        let matches = clap::Command::new("ctxloom")
            .subcommand_required(true)
            .subcommands(commands.nouns())
            .try_get_matches_from(line)
            .unwrap();
        let noun = matches.subcommand_name().expect("a noun").to_string();
        commands.is_hook(&noun)
    };
    assert!(is_hook(&[
        "ctxloom",
        "hook",
        "claude-code",
        "execute",
        "Stop"
    ]));
    assert!(!is_hook(&["ctxloom", "deck"]));
    assert!(!is_hook(&["ctxloom", "session", "list"]));
}
