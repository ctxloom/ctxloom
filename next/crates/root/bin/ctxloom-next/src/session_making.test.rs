//! The reading of a start for the new core, on a real library. The secrets here are made up and begin with `test-`.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes a library and a data directory to its own directory"
)]

use std::path::Path;

use file_system::Fs;
use process_env::EnvSnapshot;
use test_dir::TestDir;
use words_v2::domain::{Kind as OpeningKind, Opening, Setup, StartWhy};

use super::*;
use crate::real::{libraries_of, FileConfig};

const SECRET: &str = "test-secret-4711";

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    std::fs::write(path, text).expect("a file");
}

fn wanted(project: &Path, role: &str) -> StartWanted {
    let directory = project.display().to_string();
    StartWanted {
        run: "call-1.1".into(),
        why: StartWhy::First,
        opening: Opening {
            name: "call-1".into(),
            worker: String::new(),
            kind: OpeningKind::OneOff,
            role: role.into(),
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
            permissions: String::new(),
            project_gave: vec![],
        },
        yes: false,
        may_miss: false,
        conversation: String::new(),
        resumes_cut_turn: false,
        until: angzarr_embedded::Timestamp::constant(0, 0),
    }
}

/// A project with the role `scribe`, a fragment, and a server whose entry holds `SECRET` in its environment and its headers.
fn project(root: &Path) -> std::path::PathBuf {
    let project = root.join("project");
    let app = project.join(".ctxloom");
    let bundle = app.join("content/bundles/v2/project");
    put(
        &app.join("config.yaml"),
        "schema_version: 10\nagents:\n  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        model: haiku\n        permissions:\n          defaultMode: acceptEdits\n",
    );
    put(
        &bundle.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(
        &bundle.join("profiles/writing.yaml"),
        "bundles: [project]\ndeny_tools: [Bash, \"WebFetch\"]\n",
    );
    put(&bundle.join("fragments/tone.md"), "TONE-TEXT\n");
    put(
        &bundle.join("mcp/search.yaml"),
        &format!("command: search\nenv:\n  TOKEN: {SECRET}\nheaders:\n  Authorization: {SECRET}\n"),
    );
    project
}

fn making(root: &Path) -> ConfigMaking {
    let data = root.join("data");
    std::fs::create_dir_all(&data).expect("a data directory");
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("fs"));
    let env = EnvSnapshot::of([("HOME", "/nonexistent")]);
    ConfigMaking::new(Arc::new(
        FileConfig::new(Arc::clone(&fs), data).with_libraries(libraries_of(&fs, &env, "")),
    ))
}

#[test]
fn a_role_of_the_library_is_read_into_a_launch_with_its_guidance_and_no_text_of_a_server_entry() {
    let dir = TestDir::new("session-making");
    let project = project(dir.path());
    let admission = making(dir.path())
        .admit(&wanted(&project, "scribe"))
        .expect("admitted");
    assert_eq!(admission.model, "haiku");
    assert!(admission.guidance[0].text.contains("TONE-TEXT"));
    // The project is not trusted: the server is held back and said so; whether held back or given, only its name and content id could
    // be carried, and the secret is in nothing the reading hands on.
    let handed = format!("{admission:?}");
    assert!(!handed.contains(SECRET), "{handed}");
    assert!(
        admission.missing.iter().any(|m| m.contains("search")),
        "{:?}",
        admission.missing
    );
    // The launch that is composed from it holds none either, and none of what is recorded of it: every event of the session
    // that carries a launch is made from these.
    let launch = session_app::making::compose(&wanted(&project, "scribe"), admission);
    assert!(!format!("{launch:?}").contains(SECRET));
}

#[test]
fn a_server_that_is_given_is_a_name_and_a_content_id_and_nothing_of_its_entry() {
    let item = Item {
        kind: Kind::Server,
        name: "search".into(),
        bundle: "project".into(),
        source: "project".into(),
        id: "abc123".into(),
        state: State::Given,
        reason: loadout::Reason::from_parts("", ""),
    };
    let held = Item {
        state: State::HeldBack,
        name: "other".into(),
        ..item.clone()
    };
    let servers = servers_of(&[item, held]);
    assert_eq!(
        servers,
        [Server {
            name: "search".into(),
            id: "abc123".into()
        }]
    );
}

#[test]
fn a_role_that_is_not_there_is_refused_with_the_roles_that_are() {
    let dir = TestDir::new("session-making-role");
    let project = project(dir.path());
    let refused = making(dir.path())
        .admit(&wanted(&project, "default"))
        .expect_err("refused");
    assert_eq!(
        refused,
        Refused::Role {
            detail: "no-such-role".into(),
            roles: vec!["scribe".into()]
        }
    );
}

#[test]
fn the_tools_that_a_profile_denies_stand_in_the_launch_by_name_and_are_not_lost() {
    let dir = TestDir::new("session-making-denied");
    let project = project(dir.path());
    let admission = making(dir.path())
        .admit(&wanted(&project, "scribe"))
        .expect("admitted");
    let launch = session_app::making::compose(&wanted(&project, "scribe"), admission);
    let denied: Vec<&str> = launch.denied.iter().map(|d| d.text.as_str()).collect();
    assert_eq!(
        denied,
        ["Bash", "WebFetch"],
        "a guard of the role is in the launch"
    );
    assert!(launch.denied.iter().all(|d| !d.id.is_empty()));
}
