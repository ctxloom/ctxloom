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
    let held = super::super::asked::Held {
        asked: Arc::new(crate::companions::Asked {
            bundles: vec![("acme".to_owned(), companion)],
            said: Vec::new(),
        }),
        leave_out: Vec::new(),
    };
    let check = |held: &super::super::asked::Held| {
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

// ---- a launch of the new core, which names what the role brings by name and content id and no bundle ----

fn launch_of(order: &Loadout) -> words_v2::domain::Launch {
    use words_v2::domain::{Opening, Piece, Server};
    let pieces = |kind: &str| -> Vec<Piece> {
        order
            .items
            .iter()
            .filter(|i| i.kind == kind && i.state == "given")
            .map(|i| Piece {
                name: i.name.clone(),
                id: i.id.clone(),
                text: String::new(),
            })
            .collect()
    };
    words_v2::domain::Launch {
        run: "call-1.1".to_owned(),
        why: words_v2::domain::StartWhy::First,
        conversation: String::new(),
        owed: vec![],
        given_before: vec![],
        guidance: vec![],
        commands: pieces("command"),
        skills: pieces("skill"),
        hooks: pieces("hook"),
        denied: pieces("denial"),
        servers: order
            .items
            .iter()
            .filter(|i| i.kind == "server" && i.state == "given")
            .map(|i| Server {
                name: i.name.clone(),
                id: i.id.clone(),
            })
            .collect(),
        program: "claude".to_owned(),
        model: String::new(),
        effort: String::new(),
        permissions: String::new(),
        resumes_cut_turn: false,
        program_titles: false,
        model_for_titles: false,
        place: words_v2::domain::Place::default(),
        waits: words_v2::domain::Waits {
            start: 1,
            stop: 1,
            settle: 1,
            first_retry: 1,
            longest_retry: 1,
            give_up_after: 1,
            ask: 0,
        },
        missing: vec![],
        ways: vec![],
        titled: false,
        trusted: true,
        project_gave: vec![],
        opening: Opening {
            name: "call-1".to_owned(),
            worker: String::new(),
            kind: words_v2::domain::Kind::OneOff,
            role: "scribe".to_owned(),
            orchestrator: String::new(),
            orchestrator_in_container: false,
            project: order.folder.clone(),
            directory: order.folder.clone(),
            own_directory: true,
            branch: String::new(),
        },
    }
}

#[test]
fn a_launch_whose_servers_and_guards_are_as_judged_is_the_same_and_one_whose_entry_changed_is_a_difference(
) {
    let dir = TestDir::new("brought-launch");
    let folder = project(dir.path());
    let guard = bundle(&folder).join("hooks/pre_shell/no-push.yaml");
    put(&guard, "command: guard\n");
    let order = judged(dir.path(), &folder, true);
    let launch = launch_of(&order);
    assert!(!launch.servers.is_empty() && !launch.hooks.is_empty());
    let brought = || Brought::of_launch(libraries(dir.path()), &launch);
    assert_eq!(brought().check(), Some(super::Check::Same));
    // The files change after the judgement: the entry is not the one that was judged, and the launch says which.
    put(
        &bundle(&folder).join("mcp/search.yaml"),
        "command: search --other\n",
    );
    put(&guard, "command: guard --other\n");
    let Some(super::Check::Changed(changes)) = brought().check() else {
        panic!("a difference")
    };
    assert!(
        changes.iter().any(|c| c.contains("server search")),
        "{changes:?}"
    );
    assert!(changes.iter().any(|c| c.contains("hook")), "{changes:?}");
}
