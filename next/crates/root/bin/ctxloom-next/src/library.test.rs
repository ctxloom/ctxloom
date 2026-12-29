use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::{Fs, Perms};
use test_dir::TestDir;
use worker_ports::{Place, Refusal};

use super::{Found, Libraries};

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

/// A project whose `agents:` are `agents` (YAML, indented under `agents:`), with one bundle holding the profile `writing`.
fn project(dir: &Path, agents: &str) -> PathBuf {
    let app = dir.join("project/.ctxloom");
    put(
        &app.join("config.yaml"),
        &format!("schema_version: 10\nagents:\n{agents}"),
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
    put(&bundle.join("fragments/tone.md"), "TONE-BODY\n");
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

const SCRIBE: &str = "  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        model: haiku\n        permissions:\n          defaultMode: acceptEdits\n";

fn admitted(
    libraries: &Libraries,
    role: &str,
    folder: &Path,
    allow: bool,
) -> Result<Found, Refusal> {
    libraries.admit(role, folder, allow)
}

#[test]
fn test_a_role_of_agents_is_admitted_with_the_guidance_of_its_profiles() {
    let dir = TestDir::new("library-admit");
    let folder = project(dir.path(), SCRIBE);
    let got = match admitted(&libraries(dir.path()), "scribe", &folder, false) {
        Ok(Found::Yes(got)) => got,
        Ok(Found::No { roles }) => panic!("not found among {roles:?}"),
        Err(refused) => panic!("{refused:?}"),
    };
    assert!(got.guidance.contains("TONE-BODY"), "{}", got.guidance);
    assert_eq!(
        (got.role.program.as_str(), got.role.model.as_str()),
        ("claude", "haiku")
    );
    assert_eq!(got.role.place, Place::Host);
    assert!(!got.role.same_folder);
    assert!(!got.prompts_off);
    assert!(got
        .role
        .settings
        .as_deref()
        .unwrap()
        .contains("acceptEdits"));
}

#[test]
fn test_an_edit_of_a_fragment_counts_at_the_next_admission() {
    let dir = TestDir::new("library-edit");
    let folder = project(dir.path(), SCRIBE);
    let libraries = libraries(dir.path());
    let _ = admitted(&libraries, "scribe", &folder, false);
    put(
        &folder.join(".ctxloom/content/bundles/v2/project/fragments/tone.md"),
        "TONE-EDITED\n",
    );
    let Ok(Found::Yes(got)) = admitted(&libraries, "scribe", &folder, false) else {
        panic!("not admitted");
    };
    assert!(
        got.guidance.contains("TONE-EDITED") && !got.guidance.contains("TONE-BODY"),
        "{}",
        got.guidance
    );
}

#[test]
fn test_a_role_that_is_not_in_the_library_is_not_found_and_the_roles_there_are_named() {
    let dir = TestDir::new("library-no-role");
    let folder = project(dir.path(), SCRIBE);
    let Ok(Found::No { roles }) = admitted(&libraries(dir.path()), "editor", &folder, false) else {
        panic!("found");
    };
    assert_eq!(roles, vec!["scribe".to_string()]);
    // A folder without a library has no roles.
    let bare = dir.path().join("bare");
    put(&bare.join("x"), "");
    let Ok(Found::No { roles }) = admitted(&libraries(dir.path()), "scribe", &bare, false) else {
        panic!("found");
    };
    assert!(roles.is_empty());
}

fn refused(agents: &str) -> Refusal {
    let dir = TestDir::new("library-refuse");
    let folder = project(dir.path(), agents);
    match admitted(&libraries(dir.path()), "scribe", &folder, false) {
        Err(refusal) => refusal,
        Ok(_) => panic!("admitted"),
    }
}

#[test]
fn test_what_a_role_says_that_ctxloom_next_cannot_do_is_refused_by_its_key() {
    let with = |extra: &str| {
        format!("  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n{extra}")
    };
    // An engine that ctxloom-next does not drive is not declared to the library, which refuses it.
    let Refusal::RoleInvalid { problem, .. } =
        refused("  scribe:\n    engine: opencode\n    profiles: [writing]\n    runtime: host\n")
    else {
        panic!("not refused as a role that is wrong");
    };
    assert!(problem.contains("opencode"), "{problem}");
    // A key that today's schema does not know (`env`, `command`...) is refused by the library, naming it.
    let Refusal::RoleInvalid { problem, .. } = refused(&with(
        "    engines:\n      claude-code:\n        command: other\n",
    )) else {
        panic!("not refused as a role that is wrong");
    };
    assert!(
        problem.contains("agents.scribe.engine.claude-code.command"),
        "{problem}"
    );
}

#[test]
fn test_a_role_of_a_container_is_refused_as_one() {
    let dir = TestDir::new("library-container");
    let folder = project(dir.path(), "  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime:\n      use: container-rootless\n");
    let got = admitted(&libraries(dir.path()), "scribe", &folder, false);
    assert!(
        matches!(got, Err(Refusal::NoContainer { .. })),
        "{:?}",
        got.err()
    );
}

#[test]
fn test_a_role_with_its_prompts_off_needs_the_setting() {
    let dir = TestDir::new("library-prompts");
    let agents = SCRIBE.replace("acceptEdits", "bypassPermissions");
    let folder = project(dir.path(), &agents);
    assert!(matches!(
        admitted(&libraries(dir.path()), "scribe", &folder, false),
        Err(Refusal::PromptsOff { .. })
    ));
    let Ok(Found::Yes(got)) = admitted(&libraries(dir.path()), "scribe", &folder, true) else {
        panic!("not admitted");
    };
    assert!(got.prompts_off);
}
