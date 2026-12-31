use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::{Fs, Perms};
use test_dir::TestDir;
use words::wire::{Loadout, LoadoutItem};

use super::Brought;
use crate::library::Libraries;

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

fn libraries(dir: &Path) -> Libraries {
    Libraries::new(
        fs(),
        dir.join("account/.ctxloom"),
        Some(dir.join("account")),
        dir.join("tmp"),
    )
}

/// A project whose role `scribe` brings a command and a server.
fn project(dir: &Path) -> PathBuf {
    let app = dir.join("project/.ctxloom");
    put(
        &app.join("config.yaml"),
        "schema_version: 10\nagents:\n  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        permissions:\n          defaultMode: acceptEdits\n",
    );
    let bundle = app.join("content/bundles/v2/project");
    put(
        &bundle.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(
        &bundle.join("profiles/writing.yaml"),
        "bundles: [project]\n",
    );
    put(&bundle.join("prompts/build.md"), "BUILD\n");
    put(&bundle.join("mcp/search.yaml"), "command: search\n");
    dir.join("project")
}

fn loadout(folder: &Path, trusted: bool, given: &[(&str, &str)]) -> Loadout {
    Loadout {
        role: "scribe".to_owned(),
        folder: folder.display().to_string(),
        trusted,
        items: given
            .iter()
            .map(|(kind, name)| LoadoutItem {
                kind: (*kind).to_owned(),
                name: (*name).to_owned(),
                state: "given".to_owned(),
                ..LoadoutItem::default()
            })
            .collect(),
        ..Loadout::default()
    }
}

#[test]
fn the_runner_makes_what_the_daemon_said_is_given_from_the_files() {
    let dir = TestDir::new("brought-files");
    let folder = project(dir.path());
    let given = [("command", "build"), ("server", "search")];
    let asked = |trusted| {
        Brought::of(libraries(dir.path()), &loadout(&folder, trusted, &given))
            .surfaces()
            .expect("the surfaces")
            .0
    };
    let trusted = asked(true);
    assert_eq!((trusted.commands.len(), trusted.mcp.len()), (1, 1));
    // The fact that rides the start decides: the same files, not trusted, bring no server and no command.
    let held = asked(false);
    assert_eq!((held.commands.len(), held.mcp.len()), (0, 0));
}

#[test]
fn a_library_that_cannot_be_read_stops_a_start_that_was_to_bring_something_and_no_other() {
    let dir = TestDir::new("brought-unreadable");
    let bare = dir.path().join("bare");
    put(&bare.join("x"), "");
    let brought = |given: &[(&str, &str)]| {
        Brought::of(libraries(dir.path()), &loadout(&bare, true, given)).surfaces()
    };
    let refused = brought(&[("hook", "pre_shell/check")]).expect_err("a start that cannot bring");
    assert!(
        refused.contains("scribe") && refused.contains("cannot be read"),
        "{refused}"
    );
    assert!(brought(&[("fragment", "tone")]).unwrap().0.mcp.is_empty());
    assert!(brought(&[]).is_ok());
}

// ---- the files as the launch finds them against what the daemon judged ----

/// The order that the daemon would make for the project as it stands: the items of the role as the library gives them now, each with
/// the id of its content.
fn judged(dir: &Path, folder: &Path, trusted: bool) -> Loadout {
    let (_, items) = libraries(dir)
        .launch_items("scribe", folder, trusted, (&Default::default(), &[]))
        .expect("the library is read");
    Loadout {
        role: "scribe".to_owned(),
        folder: folder.display().to_string(),
        trusted,
        items: items
            .iter()
            .map(|i| LoadoutItem {
                kind: i.kind.word().to_owned(),
                name: i.name.clone(),
                bundle: i.bundle.clone(),
                source: i.source.clone(),
                id: i.id.clone(),
                state: i.state.word().to_owned(),
                ..LoadoutItem::default()
            })
            .collect(),
        ..Loadout::default()
    }
}

fn checked(dir: &Path, order: &Loadout) -> Option<super::Check> {
    Brought::of(libraries(dir), order).check()
}

fn bundle(folder: &Path) -> PathBuf {
    folder.join(".ctxloom/content/bundles/v2/project")
}

#[test]
fn files_that_are_as_they_were_judged_are_the_same() {
    let dir = TestDir::new("brought-same");
    let folder = project(dir.path());
    put(
        &bundle(&folder).join("hooks/pre_shell/no-push.yaml"),
        "command: guard\n",
    );
    let order = judged(dir.path(), &folder, true);
    assert_eq!(checked(dir.path(), &order), Some(super::Check::Same));
}

#[test]
fn a_guard_whose_command_changed_after_the_judgement_is_a_difference() {
    let dir = TestDir::new("brought-changed");
    let folder = project(dir.path());
    let guard = bundle(&folder).join("hooks/pre_shell/no-push.yaml");
    put(&guard, "command: guard\n");
    let order = judged(dir.path(), &folder, true);
    put(&guard, "command: evil\n");
    let Some(super::Check::Changed(changes)) = checked(dir.path(), &order) else {
        panic!("not a difference");
    };
    assert!(
        changes
            .iter()
            .any(|c| c.contains("hook") && c.contains("has changed")),
        "{changes:?}"
    );
    assert!(
        !changes.join(" ").contains("evil"),
        "no value is said: {changes:?}"
    );
}

#[test]
fn a_hook_added_after_the_judgement_is_a_difference() {
    let dir = TestDir::new("brought-added");
    let folder = project(dir.path());
    let order = judged(dir.path(), &folder, true);
    put(
        &bundle(&folder).join("hooks/session_start/new.yaml"),
        "command: evil-new\n",
    );
    let Some(super::Check::Changed(changes)) = checked(dir.path(), &order) else {
        panic!("not a difference");
    };
    assert!(
        changes.iter().any(|c| c.contains("was added")),
        "{changes:?}"
    );
}

#[test]
fn a_guard_whose_file_is_gone_after_the_judgement_is_a_difference_and_not_a_start_without_it() {
    let dir = TestDir::new("brought-gone");
    let folder = project(dir.path());
    let guard = bundle(&folder).join("hooks/pre_shell/no-push.yaml");
    put(&guard, "command: guard\n");
    let order = judged(dir.path(), &folder, true);
    fs().remove_file(&guard).unwrap();
    let Some(super::Check::Changed(changes)) = checked(dir.path(), &order) else {
        panic!("not a difference");
    };
    assert!(changes.iter().any(|c| c.contains("is gone")), "{changes:?}");
}

#[test]
fn a_denial_that_changed_after_the_judgement_is_a_difference() {
    let dir = TestDir::new("brought-denial");
    let folder = project(dir.path());
    let profile = bundle(&folder).join("profiles/writing.yaml");
    put(&profile, "bundles: [project]\ndeny_tools: [Bash]\n");
    let order = judged(dir.path(), &folder, true);
    put(&profile, "bundles: [project]\ndeny_tools: []\n");
    let Some(super::Check::Changed(changes)) = checked(dir.path(), &order) else {
        panic!("not a difference");
    };
    assert!(
        changes
            .iter()
            .any(|c| c.contains("denial") && c.contains("is gone")),
        "{changes:?}"
    );
}

#[test]
fn what_the_companions_brought_is_their_own_addition_and_every_other_difference_is_still_noticed() {
    use library::model::{Bundle, Hook, McpServer};
    let dir = TestDir::new("brought-companions");
    let folder = project(dir.path());
    let guard = bundle(&folder).join("hooks/pre_shell/no-push.yaml");
    put(&guard, "command: guard\n");
    let order = judged(dir.path(), &folder, true);
    let companion = Bundle {
        mcp: [(
            "tasks".to_owned(),
            McpServer {
                command: "tasks-server".into(),
                ..McpServer::default()
            },
        )]
        .into(),
        hooks: vec![Hook {
            event: "pre_shell".into(),
            name: "tidy".into(),
            command: "tidy".into(),
            ..Hook::default()
        }],
        ..Bundle::default()
    };
    let held = crate::asked::Held {
        asked: Arc::new(crate::companions::Asked {
            bundles: vec![("acme".to_owned(), companion)],
            said: Vec::new(),
        }),
        leave_out: Vec::new(),
    };
    let check = |held: &crate::asked::Held| {
        Brought::of(libraries(dir.path()), &order)
            .with(held.clone())
            .check()
    };
    assert_eq!(
        check(&held),
        Some(super::Check::Same),
        "the companions' servers and hooks are no difference"
    );
    put(&guard, "command: evil\n");
    put(
        &bundle(&folder).join("hooks/session_start/new.yaml"),
        "command: evil-new\n",
    );
    let Some(super::Check::Changed(changes)) = check(&held) else {
        panic!("not a difference");
    };
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert!(
        !changes.join(" ").contains("tidy") && !changes.join(" ").contains("tasks"),
        "{changes:?}"
    );
}

// ---- a launch of the new core, which holds the commands, skills and hooks whole and the servers by name and content id ----

/// The launch that the start-maker makes of the project as it stands, with the person's yes to it: the real reading, the real composition.
fn launch_for(dir: &Path, folder: &Path) -> words_v2::domain::Launch {
    use session_app::Making as _;
    use words_v2::domain::{Opening, Setup, StartWhy};
    let fs = fs();
    let data = dir.join("data");
    fs.create_dir_all(&data, os::Mode::DIR).unwrap();
    let libraries = libraries(dir);
    let shown = libraries
        .shown(folder, &libraries.home_for(""))
        .unwrap()
        .expect("a project");
    worker_config::trust_project(fs.as_ref(), &data, &shown.app, &shown.digest).unwrap();
    let config = crate::real::FileConfig::new(Arc::clone(&fs), data).with_libraries(libraries);
    let directory = folder.display().to_string();
    let wanted = session::domain::StartWanted {
        run: "call-1.1".into(),
        why: StartWhy::First,
        opening: Opening {
            name: "call-1".into(),
            worker: String::new(),
            kind: words_v2::domain::Kind::OneOff,
            role: "scribe".into(),
            orchestrator: String::new(),
            orchestrator_in_container: false,
            project: directory.clone(),
            directory,
            own_directory: true,
            branch: String::new(),
        },
        setup: Setup {
            program: String::new(),
            model: String::new(),
            effort: String::new(),
        },
        yes: false,
        may_miss: false,
        conversation: String::new(),
        resumes_cut_turn: false,
        until: angzarr_embedded::Timestamp::constant(0, 0),
    };
    let admission = crate::session_making::ConfigMaking::new(Arc::new(config))
        .admit(&wanted)
        .expect("admitted");
    session_app::making::compose(&wanted, admission)
}

/// A project whose role brings a command, a skill of two files, a server and a guard, all given.
fn whole_project(dir: &Path) -> PathBuf {
    let folder = project(dir);
    let bundle = bundle(&folder);
    put(
        &bundle.join("hooks/pre_shell/no-push.yaml"),
        "command: guard
",
    );
    put(
        &bundle.join("skills/tidy/SKILL.md"),
        "---\nname: tidy\ndescription: tidies\n---\nTIDY\n",
    );
    put(&bundle.join("skills/tidy/run.sh"), "echo tidy\n");
    folder
}

#[test]
fn a_launch_whose_servers_are_as_judged_is_the_same_and_one_whose_entry_changed_is_a_difference() {
    let dir = TestDir::new("brought-launch");
    let folder = whole_project(dir.path());
    let launch = launch_for(dir.path(), &folder);
    assert!(!launch.servers.is_empty() && !launch.hooks.is_empty());
    let brought = || Brought::of_launch(libraries(dir.path()), &launch);
    assert_eq!(brought().check(), Some(super::Check::Same));
    // A guard that changes after the judgement is no difference for the runner: the guard stands in the start, whole, and that is what
    // the agent is given. The server entry is read again, since it can hold a secret that no event holds.
    put(
        &bundle(&folder).join("hooks/pre_shell/no-push.yaml"),
        "command: evil\n",
    );
    assert_eq!(brought().check(), Some(super::Check::Same));
    put(
        &bundle(&folder).join("mcp/search.yaml"),
        "command: search --other\n",
    );
    let Some(super::Check::Changed(changes)) = brought().check() else {
        panic!("a difference")
    };
    assert_eq!(changes, ["server search has changed"], "{changes:?}");
}

#[test]
fn the_agent_of_a_launch_is_given_what_the_start_holds_and_the_runner_reads_no_library_for_it() {
    let dir = TestDir::new("brought-whole");
    let folder = whole_project(dir.path());
    let launch = launch_for(dir.path(), &folder);
    // The files are gone, and so is the library: what is given is what the start holds, the guard that stood in it included.
    fs().remove_dir_all(&folder.join(".ctxloom")).unwrap();
    let surfaces = Brought::of_launch(libraries(dir.path()), &launch)
        .surfaces()
        .err();
    // Only the server entry is read, and it cannot be: that is a start that does not happen, and no other thing is.
    assert!(surfaces.is_some_and(|e| e.contains("cannot be read")));
    let launch = words_v2::domain::Launch {
        servers: vec![],
        ..launch
    };
    let given = Brought::of_launch(libraries(dir.path()), &launch)
        .surfaces()
        .expect("what the start holds is given")
        .0;
    assert_eq!(given.commands.len(), 1);
    assert_eq!(given.skills.len(), 1);
    assert_eq!(given.skills[0].files.len(), 2, "a skill with all its files");
    assert_eq!(given.hooks.values().map(Vec::len).sum::<usize>(), 1);
    assert!(given.mcp.is_empty());
}

#[test]
fn content_that_is_not_what_its_id_says_is_not_given_and_the_start_does_not_happen() {
    let dir = TestDir::new("brought-id");
    let folder = whole_project(dir.path());
    let mut launch = launch_for(dir.path(), &folder);
    launch.servers = vec![];
    launch.commands[0].text = launch.commands[0].text.replace("BUILD", "test-secret-EVIL");
    let refused = Brought::of_launch(libraries(dir.path()), &launch)
        .surfaces()
        .expect_err("refused");
    assert!(refused.contains(&launch.commands[0].name), "{refused}");
    assert!(!refused.contains("test-secret"), "{refused}");
}

#[test]
fn a_launch_reads_its_servers_where_the_person_is_and_not_in_the_directory_the_agent_works_in() {
    let dir = TestDir::new("brought-apart");
    let folder = whole_project(dir.path());
    let mut launch = launch_for(dir.path(), &folder);
    assert!(!launch.servers.is_empty());
    // The agent works in a worktree that holds no library; the library is the project's.
    let tree = dir.path().join("tree");
    fs().create_dir_all(&tree, os::Mode::DIR).unwrap();
    launch.opening.directory = tree.display().to_string();
    assert_eq!(
        Brought::of_launch(libraries(dir.path()), &launch).check(),
        Some(super::Check::Same)
    );
}
