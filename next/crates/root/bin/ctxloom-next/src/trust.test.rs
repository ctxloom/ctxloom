//! What a project would run, and whether the person agreed to it as it is. Each test writes its own project into its own directory.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::{Fs, Perms};
use test_dir::TestDir;
use worker_config::TrustedProject;

use super::digest_of;
use crate::library::{Found, Libraries};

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

/// The permissions that a role of the project says: prompts off, which is what only a yes may bring.
const ROLE: &str = "  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        model: haiku\n        permissions:\n          defaultMode: bypassPermissions\n";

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

fn home(dir: &Path) -> PathBuf {
    dir.join("account/.ctxloom")
}

fn entry(libraries: &Libraries, dir: &Path, folder: &Path) -> TrustedProject {
    let shown = libraries
        .shown(folder, &home(dir))
        .unwrap()
        .expect("a project");
    TrustedProject {
        path: shown.app,
        digest: shown.digest,
    }
}

fn admit(
    libraries: &Libraries,
    dir: &Path,
    folder: &Path,
    role: &str,
    trusted: &[TrustedProject],
) -> Box<daemon_app::ports::Admitted> {
    match libraries.admit(role, folder, true, "", trusted) {
        Ok(Found::Yes(admitted)) => {
            let _ = dir;
            admitted
        }
        Ok(Found::No { roles }) => panic!("no role among {roles:?}"),
        Err(refusal) => panic!("{refusal:?}"),
    }
}

#[test]
fn the_permissions_of_a_project_that_is_not_trusted_do_not_count_and_the_start_says_so_naming_the_command(
) {
    let dir = TestDir::new("trust-untrusted");
    let folder = project(dir.path(), ROLE);
    let got = admit(&libraries(dir.path()), dir.path(), &folder, "scribe", &[]);
    assert_eq!(
        got.role.settings, None,
        "what the project says of them is not given"
    );
    assert!(
        !got.prompts_off,
        "the role does not run with its prompts off"
    );
    let said = got.notes.join("\n");
    assert!(
        said.contains("not trusted") && said.contains("ctxloom-next project trust"),
        "{said}"
    );
}

#[test]
fn the_permissions_of_a_trusted_project_count() {
    let dir = TestDir::new("trust-trusted");
    let folder = project(dir.path(), ROLE);
    let libraries = libraries(dir.path());
    let yes = entry(&libraries, dir.path(), &folder);
    let got = admit(&libraries, dir.path(), &folder, "scribe", &[yes]);
    assert!(got.prompts_off);
    assert!(got
        .role
        .settings
        .as_deref()
        .unwrap()
        .contains("bypassPermissions"));
    assert!(
        !got.notes.join("\n").contains("not trusted"),
        "{:?}",
        got.notes
    );
}

#[test]
fn a_project_that_changed_since_the_yes_is_not_trusted_until_the_next_yes() {
    let dir = TestDir::new("trust-changed");
    let folder = project(dir.path(), ROLE);
    let libraries = libraries(dir.path());
    let yes = entry(&libraries, dir.path(), &folder);
    // A server comes into the project: what it would run is not what was shown.
    put(
        &folder.join(".ctxloom/content/bundles/v2/project/mcp/search.yaml"),
        "command: search-server\nargs: [--stdio]\n",
    );
    let got = admit(&libraries, dir.path(), &folder, "scribe", &[yes]);
    assert_eq!(got.role.settings, None);
    assert!(got.notes.join("\n").contains("project trust"));
    // The next yes is to what it is now.
    let again = entry(&libraries, dir.path(), &folder);
    let got = admit(&libraries, dir.path(), &folder, "scribe", &[again]);
    assert!(got.prompts_off);
}

#[test]
fn what_is_shown_names_the_servers_and_hooks_and_not_ctxlooms_own_callbacks() {
    let dir = TestDir::new("trust-shown");
    let folder = project(dir.path(), ROLE);
    let bundle = folder.join(".ctxloom/content/bundles/v2/project");
    put(
        &bundle.join("mcp/search.yaml"),
        "command: search-server\nargs: [--stdio]\n",
    );
    put(
        &bundle.join("hooks/pre_shell/check.yaml"),
        "command: ./check.sh\nargs: [now]\n",
    );
    let shown = libraries(dir.path())
        .shown(&folder, &home(dir.path()))
        .unwrap()
        .unwrap();
    let text = shown.lines.join("\n");
    assert!(text.contains("role scribe"), "{text}");
    assert!(
        text.contains("server search: search-server --stdio"),
        "{text}"
    );
    assert!(text.contains("hook pre_shell: ./check.sh now"), "{text}");
    assert!(text.contains("permissions the project sets"), "{text}");
    assert!(text.contains("bypassPermissions"), "{text}");
    assert!(
        !text.contains("hook session_start"),
        "ctxloom's own callbacks: {text}"
    );
    assert_eq!(shown.digest, digest_of(&shown.lines));
    // What the role brings that this version does not give is said at the start, one thing to a line.
    let got = admit(&libraries(dir.path()), dir.path(), &folder, "scribe", &[]);
    let said = got.notes.join("\n");
    assert!(
        said.contains("does not give them to the agent yet"),
        "{said}"
    );
    assert!(
        said.contains("server search") && said.contains("hook pre_shell"),
        "{said}"
    );
}

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test makes a link in its own directory"
)]
fn the_path_that_is_compared_is_the_resolved_one_so_a_link_is_the_project_and_a_copy_is_not() {
    let dir = TestDir::new("trust-paths");
    let folder = project(dir.path(), ROLE);
    let libraries = libraries(dir.path());
    let yes = entry(&libraries, dir.path(), &folder);
    // A link to the folder is the same project.
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&folder, &link).unwrap();
    let got = admit(
        &libraries,
        dir.path(),
        &link,
        "scribe",
        std::slice::from_ref(&yes),
    );
    assert!(got.prompts_off, "a link to a trusted project is it");
    // The same files at another path (a moved folder, a copy, another worktree of the repository): asked again.
    let copy = project(&dir.path().join("elsewhere"), ROLE);
    let got = admit(&libraries, dir.path(), &copy, "scribe", &[yes]);
    assert_eq!(got.role.settings, None, "another path is another project");
}

#[test]
fn the_permissions_of_a_role_that_the_persons_own_library_has_count_without_a_yes() {
    let dir = TestDir::new("trust-own-library");
    // The profile is the project's; the role and its permissions are the person's own, in the home layer.
    let folder = project(
        dir.path(),
        "  other:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n",
    );
    put(
        &home(dir.path()).join("library/config.yaml"),
        &format!(
            "schema_version: 10\nagents:\n{}",
            ROLE.replace("scribe", "mine")
        ),
    );
    let got = admit(&libraries(dir.path()), dir.path(), &folder, "mine", &[]);
    assert!(got.prompts_off, "the person's own words need no yes");
    assert!(
        got.notes.iter().all(|n| !n.contains("not trusted")),
        "{:?}",
        got.notes
    );
}

#[test]
fn a_folder_that_is_in_no_project_has_nothing_to_show() {
    let dir = TestDir::new("trust-none");
    let bare = dir.path().join("bare");
    put(&bare.join("x"), "");
    assert_eq!(
        libraries(dir.path())
            .shown(&bare, &home(dir.path()))
            .unwrap(),
        None
    );
}

/// What a role says that ctxloom-next does not do yet (`env`, `command`) is refused by its key: never passed over. Found by looking, in step 1b.
#[test]
fn an_env_or_a_command_of_a_role_is_refused_by_its_key_and_never_passed_over() {
    for (extra, key) in [
        ("    env:\n      FOO: bar\n", "agents.mine.env"),
        ("    command: /opt/another-claude\n", "agents.mine.command"),
    ] {
        let dir = TestDir::new("trust-env");
        let folder = project(
            dir.path(),
            "  other:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n",
        );
        // The person's own library: a role with an env, or with another program.
        put(
            &home(dir.path()).join("library/config.yaml"),
            &format!("schema_version: 10\nagents:\n  mine:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n{extra}"),
        );
        let got = libraries(dir.path()).admit("mine", &folder, true, "", &[]);
        match got {
            Err(worker_ports::Refusal::RoleInvalid {
                key: said, problem, ..
            }) => {
                assert_eq!(
                    (said.as_str(), problem.as_str()),
                    (key, "library-not-supported")
                );
            }
            Err(other) => panic!("{key}: {other:?}"),
            Ok(_) => panic!("{key} was passed over"),
        }
    }
}
