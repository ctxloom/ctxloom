use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine_claude::Claude;
use engine_ports::{ItemKind, Verdict};
use file_system::{Fs, Perms};
use library_application::Materials;
use loadout::{Kind, Loadout, Reason, State};
use test_dir::TestDir;

use crate::library::{flags, Libraries};

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn put(path: &Path, text: &str) {
    let fs = fs();
    fs.create_dir_all(path.parent().unwrap(), os::Mode::DIR)
        .unwrap();
    fs.write_atomic(path, text.as_bytes(), Perms::Exact(os::Mode::FILE))
        .unwrap();
}

const SECRET: &str = "planted-value-7f3a9";

/// A project whose role `scribe` has the profile `writing`, which names the bundles `project` and `extra`.
fn project(dir: &Path) -> PathBuf {
    let app = dir.join("project/.ctxloom");
    put(
        &app.join("config.yaml"),
        "schema_version: 10\nagents:\n  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        permissions:\n          defaultMode: acceptEdits\n",
    );
    let bundles = app.join("content/bundles/v2");
    for name in ["project", "extra"] {
        put(
            &bundles.join(name).join("bundle.yaml"),
            "schema_version: 4\nversion: 1.0.0\n",
        );
        put(&bundles.join(name).join("fragments/tone.md"), "TONE\n");
    }
    put(
        &bundles.join("project/profiles/writing.yaml"),
        "bundles: [project, extra]\n",
    );
    let own = bundles.join("project");
    put(&own.join("prompts/build.md"), "BUILD-BODY\n");
    put(
        &own.join("skills/review/SKILL.md"),
        &format!("---\nname: review\ndescription: reviews\n---\nREVIEW {SECRET}\n"),
    );
    put(
        &own.join("mcp/search.yaml"),
        &format!("command: search\nargs: [--fast]\nenv:\n  TOKEN: {SECRET}\n"),
    );
    put(
        &own.join("hooks/pre_shell/check.yaml"),
        &format!("command: check-one\nargs: [{SECRET}]\n"),
    );
    // A second bundle brings a hook for the same moment: both are given.
    put(
        &bundles.join("extra/hooks/pre_shell/audit.yaml"),
        "command: check-two\n",
    );
    dir.join("project")
}

fn libraries(dir: &Path) -> Libraries {
    Libraries::new(
        fs(),
        dir.join("account/.ctxloom"),
        Some(dir.join("account")),
        dir.join("tmp"),
    )
}

fn gathered(dir: &Path) -> (Materials, Loadout) {
    let folder = project(dir);
    let libraries = libraries(dir);
    let (library, _) = libraries
        .open(&folder, &libraries.home_for(""))
        .expect("a library");
    let materials = library
        .materials(&flags(), "scribe")
        .result
        .expect("materials");
    let loadout = crate::gives::gives(&materials, &BTreeMap::new(), &[]).loadout;
    (materials, loadout)
}

fn gathered_with_library(dir: &Path) -> (library_application::Library, Materials, Loadout) {
    let folder = match fs().metadata(&dir.join("project/.ctxloom")).is_ok() {
        true => dir.join("project"),
        false => project(dir),
    };
    let libraries = libraries(dir);
    let (library, _) = libraries
        .open(&folder, &libraries.home_for(""))
        .expect("a library");
    let materials = library
        .materials(&flags(), "scribe")
        .result
        .expect("materials");
    let loadout = crate::gives::gives(&materials, &BTreeMap::new(), &[]).loadout;
    (library, materials, loadout)
}

fn state_of(loadout: &Loadout, kind: Kind, name: &str) -> State {
    loadout
        .items
        .iter()
        .find(|i| i.kind == kind && i.name == name)
        .unwrap_or_else(|| panic!("no {kind:?} {name} in {:?}", loadout.items))
        .state
}

#[test]
fn test_every_kind_a_role_brings_is_made_into_the_lists_in_the_order_given() {
    let dir = TestDir::new("brings-lists");
    let (materials, loadout) = gathered(dir.path());
    let brings = super::brings_of(&materials, &loadout, None);
    let ids = |names: Vec<&String>| names.into_iter().cloned().collect::<Vec<_>>();
    assert_eq!(brings.commands.len(), 1, "{brings:?}");
    assert_eq!(brings.commands[0].item.name, "project/build");
    assert_eq!(brings.commands[0].item.body.trim(), "BUILD-BODY");
    assert_eq!(brings.skills.len(), 1);
    let skill = &brings.skills[0].item;
    assert_eq!(
        (skill.name.as_str(), skill.description.as_str()),
        ("review", "reviews")
    );
    assert!(skill.files.iter().any(|f| f.path == "SKILL.md"));
    assert_eq!(brings.servers.len(), 1);
    let server = &brings.servers[0].item;
    assert_eq!(
        (server.name.as_str(), server.command.as_str()),
        ("search", "search")
    );
    assert_eq!(server.args, vec!["--fast".to_owned()]);
    // Hooks of one moment, from two bundles: both are there, none replaces the other, each by the moment it is for.
    let commands: Vec<&str> = brings
        .hooks
        .iter()
        .map(|h| h.item.hook.command.as_str())
        .collect();
    assert_eq!(commands.len(), 2, "{commands:?}");
    assert!(commands.contains(&"check-one") && commands.contains(&"check-two"));
    assert!(brings.hooks.iter().all(|h| h.item.moment == "pre_shell"));
    // Each item is named by its bundle and its own name, which is what the answer repeats.
    let hook_ids = ids(brings.hooks.iter().map(|h| &h.id).collect());
    assert!(
        hook_ids
            .iter()
            .any(|id| id.ends_with("#hooks/pre_shell/check")),
        "{hook_ids:?}"
    );
}

#[test]
fn test_what_a_role_brings_is_given_in_a_trusted_project_and_the_surfaces_hold_it() {
    let dir = TestDir::new("brings-trusted");
    let (library, materials, mut loadout) = gathered_with_library(dir.path());
    let carried = super::carried(
        &Claude::new(),
        &library,
        &materials,
        &mut loadout,
        true,
        false,
    );
    assert!(carried.not_given().is_empty(), "{:?}", carried.answers);
    let inputs = &carried.surfaces.0;
    assert_eq!(
        (
            inputs.commands.len(),
            inputs.skills.len(),
            inputs.mcp.len(),
            inputs.hooks.get("pre_shell").map(Vec::len)
        ),
        (1, 1, 1, Some(2))
    );
    assert_eq!(state_of(&loadout, Kind::Server, "search"), State::Given);
    assert_eq!(
        state_of(&loadout, Kind::Hook, "pre_shell/check"),
        State::Given
    );
}

#[test]
fn test_in_a_project_that_is_not_trusted_servers_and_hooks_are_held_back_and_named_and_the_rest_is_given(
) {
    let dir = TestDir::new("brings-untrusted");
    let (library, materials, mut loadout) = gathered_with_library(dir.path());
    let carried = super::carried(
        &Claude::new(),
        &library,
        &materials,
        &mut loadout,
        false,
        false,
    );
    let inputs = &carried.surfaces.0;
    assert!(
        inputs.mcp.is_empty() && inputs.hooks.is_empty(),
        "{inputs:?}"
    );
    assert_eq!((inputs.commands.len(), inputs.skills.len()), (1, 1));
    for (kind, name) in [
        (Kind::Server, "search"),
        (Kind::Hook, "pre_shell/check"),
        (Kind::Hook, "pre_shell/audit"),
    ] {
        assert_eq!(state_of(&loadout, kind, name), State::HeldBack, "{name}");
    }
    assert_eq!(state_of(&loadout, Kind::Command, "build"), State::Given);
    assert_eq!(state_of(&loadout, Kind::Skill, "review"), State::Given);
    let said: Vec<String> = loadout
        .items
        .iter()
        .filter(|i| i.state == State::HeldBack)
        .map(loadout::Item::say)
        .collect();
    assert!(said.iter().all(|s| s.contains("project trust")), "{said:?}");
}

#[test]
fn test_a_server_the_program_cannot_take_is_not_given_with_the_reason() {
    let dir = TestDir::new("brings-gaps");
    let folder = project(dir.path());
    let own = folder.join(".ctxloom/content/bundles/v2/project");
    // Named like the program's own server, which that one replaces; and one that has neither a command nor a URL.
    put(&own.join("mcp/ctxloom.yaml"), "command: other\n");
    put(&own.join("mcp/empty.yaml"), "notes: nothing to run\n");
    let (library, materials, mut loadout) = gathered_with_library(dir.path());
    let carried = super::carried(
        &Claude::new(),
        &library,
        &materials,
        &mut loadout,
        true,
        false,
    );
    let gap = |name: &str| {
        loadout
            .items
            .iter()
            .find(|i| i.kind == Kind::Server && i.name == name)
            .map(|i| (i.state, i.reason.clone()))
            .expect("the item")
    };
    assert_eq!(
        gap("ctxloom"),
        (
            State::NotCarried,
            Reason::ReplacedByOwn {
                name: "ctxloom".to_owned()
            }
        )
    );
    assert_eq!(
        gap("empty"),
        (State::NotCarried, Reason::ServerWithoutCommandOrUrl)
    );
    assert_eq!(gap("search").0, State::Given);
    assert!(carried
        .answers
        .iter()
        .any(|a| a.kind == ItemKind::Server && matches!(a.verdict, Verdict::NotGiven(_))));
    assert!(carried.surfaces.0.mcp.iter().all(|s| s.name != "empty"));
}

#[test]
fn test_no_value_of_a_server_a_hook_or_a_skill_is_in_what_is_said_of_the_lists() {
    let dir = TestDir::new("brings-secret");
    let (library, materials, mut loadout) = gathered_with_library(dir.path());
    let brings = super::brings_of(&materials, &loadout, None);
    let carried = super::carried(
        &Claude::new(),
        &library,
        &materials,
        &mut loadout,
        true,
        false,
    );
    // The lists, the answer's surfaces and the items (which are what is recorded and said) name items and show no value.
    let shown = format!("{brings:?} {carried:?} {:?}", loadout.items);
    assert!(!shown.contains(SECRET), "{shown}");
    let said: String = loadout
        .items
        .iter()
        .map(loadout::Item::say)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!said.contains(SECRET), "{said}");
    // The values are where they belong: in the surfaces, which become files of the worker's own home.
    assert!(carried.surfaces.0.mcp[0].env.values().any(|v| v == SECRET));
}

#[test]
fn test_hooks_of_one_moment_from_two_bundles_are_all_in_the_programs_hooks_file() {
    let dir = TestDir::new("brings-prepare");
    let (library, materials, mut loadout) = gathered_with_library(dir.path());
    let carried = super::carried(
        &Claude::new(),
        &library,
        &materials,
        &mut loadout,
        true,
        false,
    );
    let program = Claude::new();
    let prepared = engine_ports::Engine::prepare(
        &program,
        &engine_ports::PrepareRequest {
            home: "/home-of-the-worker".to_owned(),
            context: "CONTEXT".to_owned(),
            offered: Vec::new(),
            interactive: false,
            cwd: None,
            existing: BTreeMap::new(),
            permissions: None,
            session_home: engine_ports::SessionHome::Session,
            surfaces: carried.surfaces,
        },
    )
    .expect("prepared");
    let hooks = prepared
        .files
        .iter()
        .find(|f| f.rel == "ctxloom-hooks.json")
        .map(|f| String::from_utf8_lossy(&f.bytes).into_owned())
        .expect("the hooks file");
    assert!(
        hooks.contains("check-one") && hooks.contains("check-two"),
        "both hooks of the moment are given, none replaces the other: {hooks}"
    );
    let files: Vec<&str> = prepared.files.iter().map(|f| f.rel.as_str()).collect();
    assert!(
        files.iter().any(|f| f.starts_with("commands/"))
            && files.iter().any(|f| f.contains("skills/")),
        "{files:?}"
    );
}

/// The server `search` names its token by reference, as a bundle with a secrets file keeps it.
fn with_a_secret_reference(dir: &Path) {
    let own = dir.join("project/.ctxloom/content/bundles/v2/project");
    put(
        &own.join("mcp/search.yaml"),
        "command: search\nenv:\n  TOKEN: ${secret:env.TOKEN}\n",
    );
}

#[test]
fn test_a_secret_is_put_back_where_the_agent_is_launched_and_nowhere_else() {
    let dir = TestDir::new("brings-overlay");
    let (_, _) = gathered(dir.path());
    with_a_secret_reference(dir.path());
    put(
        &dir.path()
            .join("project/.ctxloom/secrets/project/search.yaml"),
        &format!("env:\n  TOKEN: {SECRET}\n"),
    );
    let (library, materials, mut loadout) = gathered_with_library(dir.path());
    // The daemon judges the start and never holds a value: the reference stays where it is.
    let judged = super::carried(
        &Claude::new(),
        &library,
        &materials,
        &mut loadout,
        true,
        false,
    );
    assert_eq!(state_of(&loadout, Kind::Server, "search"), State::Given);
    assert_eq!(judged.surfaces.0.mcp[0].env["TOKEN"], "${secret:env.TOKEN}");
    // The runner that launches has the value from the file, and only in what rides the launch.
    let mut launched = loadout.clone();
    let carried = super::carried(
        &Claude::new(),
        &library,
        &materials,
        &mut launched,
        true,
        true,
    );
    assert_eq!(carried.surfaces.0.mcp[0].env["TOKEN"], SECRET);
    let shown = format!("{carried:?} {:?} {:?}", launched.items, judged);
    assert!(!shown.contains(SECRET), "{shown}");
}

#[test]
fn test_a_server_whose_secret_is_not_in_its_file_is_not_given_and_says_which_name() {
    let dir = TestDir::new("brings-no-overlay");
    let (_, _) = gathered(dir.path());
    with_a_secret_reference(dir.path());
    for overlay in [None, Some("env:\n  OTHER: x\n")] {
        let secrets = dir
            .path()
            .join("project/.ctxloom/secrets/project/search.yaml");
        if let Some(text) = overlay {
            put(&secrets, text);
        }
        let (library, materials, mut loadout) = gathered_with_library(dir.path());
        let carried = super::carried(
            &Claude::new(),
            &library,
            &materials,
            &mut loadout,
            true,
            false,
        );
        let item = loadout
            .items
            .iter()
            .find(|i| i.kind == Kind::Server && i.name == "search")
            .expect("the item");
        assert_eq!(
            (item.state, item.reason.clone()),
            (
                State::Missing,
                Reason::SecretMissing {
                    name: "env.TOKEN".to_owned()
                }
            ),
            "{overlay:?}"
        );
        assert!(carried.surfaces.0.mcp.is_empty());
    }
}

/// The profile itself brings a hook, as today's composing gives it to an agent.
fn with_a_hook_of_the_profile(dir: &Path) {
    put(
        &dir.join("project/.ctxloom/content/bundles/v2/project/profiles/writing.yaml"),
        "bundles: [project, extra]\nhooks:\n  unified:\n    pre_shell:\n      - command: profile-check\n        type: command\n",
    );
}

#[test]
fn test_a_hook_that_a_profile_brings_is_collected_like_a_bundles_and_needs_the_same_trust() {
    let dir = TestDir::new("brings-profile-hook");
    let (_, _) = gathered(dir.path());
    with_a_hook_of_the_profile(dir.path());
    let (library, materials, mut loadout) = gathered_with_library(dir.path());
    let hook = loadout
        .items
        .iter()
        .find(|i| i.kind == Kind::Hook && i.bundle.starts_with("profile:"))
        .unwrap_or_else(|| panic!("no hook of the profile in {:?}", loadout.items))
        .clone();
    assert_eq!(
        (hook.name.as_str(), hook.source.as_str()),
        ("pre_shell/1", "profile")
    );
    let mut untrusted = loadout.clone();
    let carried = super::carried(
        &Claude::new(),
        &library,
        &materials,
        &mut loadout,
        true,
        false,
    );
    let commands: Vec<&str> = carried.surfaces.0.hooks["pre_shell"]
        .iter()
        .map(|h| h.command.as_str())
        .collect();
    assert!(commands.contains(&"profile-check"), "{commands:?}");
    // Not trusted: held back and named, like the hooks of the bundles.
    let held = super::carried(
        &Claude::new(),
        &library,
        &materials,
        &mut untrusted,
        false,
        false,
    );
    assert!(held.surfaces.0.hooks.is_empty());
    assert_eq!(
        state_of(&untrusted, Kind::Hook, "pre_shell/1"),
        State::HeldBack
    );
}
