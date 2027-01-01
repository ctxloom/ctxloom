use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::{Fs, Perms};
use test_dir::TestDir;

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

// ---- the files as the launch finds them against what the daemon judged ----

fn bundle(folder: &Path) -> PathBuf {
    folder.join(".ctxloom/content/bundles/v2/project")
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
        again: false,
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
        for_message: false,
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

#[test]
fn a_role_that_names_its_environment_is_not_started_without_it_when_the_library_cannot_be_read() {
    let dir = TestDir::new("brought-env-unreadable");
    let folder = whole_project(dir.path());
    let launch = launch_for(dir.path(), &folder);
    // The library is read now as it is: while it is there, the role's environment is made.
    assert!(Brought::of_launch(libraries(dir.path()), &launch)
        .role_env(vec![])
        .is_ok());
    fs().remove_dir_all(&folder.join(".ctxloom")).unwrap();
    let refused = Brought::of_launch(libraries(dir.path()), &launch)
        .role_env(vec![])
        .expect_err("a start that does not happen");
    assert!(refused.contains("cannot be read"), "{refused}");
    assert!(refused.contains("scribe"), "{refused}");
}

#[test]
fn a_library_that_is_there_and_cannot_be_read_is_no_start_whatever_else_the_start_holds() {
    let dir = TestDir::new("brought-env-broken");
    let folder = whole_project(dir.path());
    let launch = words_v2::domain::Launch {
        servers: vec![],
        ..launch_for(dir.path(), &folder)
    };
    put(&folder.join(".ctxloom/config.yaml"), "agents: [unfinished");
    let refused = Brought::of_launch(libraries(dir.path()), &launch)
        .role_env(vec![])
        .expect_err("a start that does not happen");
    assert!(refused.contains("cannot be read"), "{refused}");
    // Where there is no library at all and the start holds nothing of one, the role names nothing there.
    fs().remove_dir_all(&folder.join(".ctxloom")).unwrap();
    assert!(Brought::of_launch(libraries(dir.path()), &launch)
        .role_env(vec![])
        .is_ok());
}
