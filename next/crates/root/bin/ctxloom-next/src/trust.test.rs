//! What a project would run, and whether the person agreed to it as it is. Each test writes its own project into its own directory.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::{Fs, Perms};
use test_dir::TestDir;
use worker_config::TrustedProject;

use super::digest_of;
use crate::library::{Found, Libraries, Standing};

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
    match libraries.admit(
        role,
        folder,
        &Standing {
            allow_prompts_off: true,
            trusted,
            ..Standing::default()
        },
        false,
    ) {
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
    // What the role brings is said at the start, one thing to a line, and in a project that is not trusted the server and the hook are
    // held back.
    let got = admit(&libraries(dir.path()), dir.path(), &folder, "scribe", &[]);
    let said = got.notes.join("\n");
    assert!(
        said.contains("server search") && said.contains("hook pre_shell"),
        "{said}"
    );
    assert!(said.contains("held back"), "{said}");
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
        got.notes.iter().all(|n| !n.contains("does not count")),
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
        let got = libraries(dir.path()).admit(
            "mine",
            &folder,
            &Standing {
                allow_prompts_off: true,
                ..Standing::default()
            },
            false,
        );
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

/// A role of the person's own library, with their own `deny` rules in its permissions.
const OWN_ROLE: &str = "  mine:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        permissions:\n          defaultMode: acceptEdits\n          deny: [\"Bash(rm:*)\"]\n";

fn own_library(dir: &Path, home: &Path, agents: &str) {
    let _ = dir;
    put(
        &home.join("library/config.yaml"),
        &format!("schema_version: 10\nagents:\n{agents}"),
    );
}

/// Found by reading, 28 December (library-1c, 1a): the layer of the permissions was matched by the END of its shortened path against the
/// home library's path, so a project whose shortened path is the end of the home's counted as the person's own. Not a doubt: it failed open.
#[test]
fn a_project_whose_shortened_path_is_the_end_of_the_home_librarys_is_still_the_projects() {
    let dir = TestDir::new("trust-suffix");
    // project: <dir>/u/.ctxloom; home: <dir>/x/u/.ctxloom: the project's path, cut of what the two share, ends the home's path.
    let folder = project(&dir.path().join("u"), ROLE);
    let home = dir.path().join("x/u/project/.ctxloom");
    own_library(
        dir.path(),
        &home,
        "  other:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n",
    );
    let libraries = Libraries::new(
        fs(),
        home.clone(),
        Some(dir.path().join("account")),
        dir.path().join("tmp"),
    );
    let got = match libraries.admit(
        "scribe",
        &folder,
        &Standing {
            allow_prompts_off: true,
            ..Standing::default()
        },
        false,
    ) {
        Ok(Found::Yes(got)) => got,
        other => panic!("{:?}", other.err()),
    };
    assert_eq!(
        got.role.settings, None,
        "the project's own permissions do not count: it is not the person's library"
    );
    assert!(!got.prompts_off);
}

/// Found by reading (1c, 1c): the person's own `deny` rules were lost when an untrusted project added one key to the same document.
#[test]
fn what_the_person_says_of_a_role_stays_when_an_untrusted_project_adds_a_key_to_it() {
    let dir = TestDir::new("trust-merge");
    let folder = project(
        dir.path(),
        "  mine:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        permissions:\n          allow: [\"Bash(curl:*)\"]\n",
    );
    own_library(dir.path(), &home(dir.path()), OWN_ROLE);
    let got = admit(&libraries(dir.path()), dir.path(), &folder, "mine", &[]);
    let settings = got.role.settings.expect("the person's own rules stay");
    assert!(settings.contains("Bash(rm:*)"), "{settings}");
    assert!(
        !settings.contains("curl"),
        "what the project adds does not count: {settings}"
    );
    assert!(!got.prompts_off);
    assert!(
        got.notes.join("\n").contains("not trusted"),
        "{:?}",
        got.notes
    );
}

/// The same, once the person has said yes: the document is the two merged, as the library merges them.
#[test]
fn after_the_yes_the_person_and_the_projects_keys_are_one_document() {
    let dir = TestDir::new("trust-merge-yes");
    let folder = project(
        dir.path(),
        "  mine:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        permissions:\n          allow: [\"Bash(curl:*)\"]\n",
    );
    own_library(dir.path(), &home(dir.path()), OWN_ROLE);
    let libraries = libraries(dir.path());
    let yes = entry(&libraries, dir.path(), &folder);
    let got = admit(&libraries, dir.path(), &folder, "mine", &[yes]);
    let settings = got.role.settings.unwrap();
    assert!(
        settings.contains("Bash(rm:*)") && settings.contains("curl"),
        "{settings}"
    );
}

fn refused_key(
    libraries: &Libraries,
    folder: &Path,
    role: &str,
    trusted: &[TrustedProject],
) -> Option<(String, String)> {
    match libraries.admit(
        role,
        folder,
        &Standing {
            allow_prompts_off: true,
            trusted,
            ..Standing::default()
        },
        false,
    ) {
        Err(worker_ports::Refusal::RoleInvalid { key, problem, .. }) => Some((key, problem)),
        Err(other) => panic!("{other:?}"),
        Ok(_) => None,
    }
}

/// Found by reading (1c, 2): the yes was kept, but `admit` read the library as untrusted always, so what the project holds back stayed
/// held back after it, and nothing said so. Before the yes the start names what the role would have used; after it each is in force
/// (which ctxloom-next then refuses by its key) or named as not given yet.
#[test]
fn what_a_project_holds_back_is_named_before_the_yes_and_in_force_or_refused_by_its_key_after_it() {
    for (extra, key, refused_as) in [
        (
            "    env:\n      FOO: bar\n",
            "agents.scribe.env.FOO",
            "agents.scribe.env",
        ),
        (
            "    command: /opt/another-claude\n",
            "agents.scribe.command",
            "agents.scribe.command",
        ),
        (
            "    network:\n      host_ports: [8080]\n",
            "agents.scribe.network.host_ports",
            "agents.scribe.network",
        ),
    ] {
        let dir = TestDir::new("trust-held");
        let folder = project(dir.path(), &format!("{ROLE}{extra}"));
        let libraries = libraries(dir.path());
        // Before the yes: the role starts without it, and the start names it.
        let got = admit(&libraries, dir.path(), &folder, "scribe", &[]);
        let said = got.notes.join("\n");
        assert!(
            said.contains("held back until you trust it") && said.contains(key),
            "{key}: {said}"
        );
        // After the yes: it is in force, which ctxloom-next does not do yet: refused by the key of the role.
        let yes = entry(&libraries, dir.path(), &folder);
        let (refused, problem) = refused_key(&libraries, &folder, "scribe", &[yes])
            .unwrap_or_else(|| panic!("{key}: after the yes it was neither in force nor refused"));
        assert_eq!(problem, "library-not-supported", "{key}");
        assert_eq!(refused, refused_as, "{key}");
    }
}

/// The project's own `ctxloom` bundle replaces the operational prompts: ctxloom-next runs none, so after the yes it is named as not given yet.
#[test]
fn the_projects_own_ctxloom_bundle_is_named_as_not_given_yet_after_the_yes() {
    let dir = TestDir::new("trust-bundle");
    let folder = project(dir.path(), ROLE);
    put(
        &folder.join(".ctxloom/content/bundles/v2/ctxloom/bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    let libraries = libraries(dir.path());
    let before = admit(&libraries, dir.path(), &folder, "scribe", &[]);
    assert!(
        before.notes.join("\n").contains("bundles/ctxloom"),
        "{:?}",
        before.notes
    );
    let yes = entry(&libraries, dir.path(), &folder);
    let after = admit(&libraries, dir.path(), &folder, "scribe", &[yes]);
    let said = after.notes.join("\n");
    assert!(
        said.contains("bundles/ctxloom") && said.contains("does not give"),
        "{said}"
    );
}

/// Found by reading (1c, 3): `auth` of a role is a key of the schema (`auth_node`), and a comment said it is not; it was passed over.
#[test]
fn a_role_that_says_auth_is_refused_by_its_key_and_no_value_of_it_is_printed() {
    let dir = TestDir::new("trust-auth");
    let folder = project(
        dir.path(),
        "  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    auth:\n      use: login\n",
    );
    let libraries = libraries(dir.path());
    let yes = entry(&libraries, dir.path(), &folder);
    for trusted in [&[][..], &[yes][..]] {
        let (key, problem) =
            refused_key(&libraries, &folder, "scribe", trusted).expect("auth was passed over");
        assert_eq!(
            (key.as_str(), problem.as_str()),
            ("agents.scribe.auth", "library-not-supported")
        );
    }
}

/// A role that says no `auth` is not refused (the default layer's own choice is not the role's word).
#[test]
fn a_role_that_says_no_auth_is_not_refused_for_it() {
    let dir = TestDir::new("trust-no-auth");
    let folder = project(dir.path(), ROLE);
    assert_eq!(
        refused_key(&libraries(dir.path()), &folder, "scribe", &[]),
        None
    );
}

/// The list of what is passed over (`library::PASSED_OVER`) is true: each of those keys is admitted, and nothing is said of it.
#[test]
fn the_keys_that_are_passed_over_are_admitted_and_that_is_the_list() {
    for (key, line) in crate::library::PASSED_OVER {
        let dir = TestDir::new("trust-passed-over");
        let folder = project(
            dir.path(),
            &format!("  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    {line}"),
        );
        assert_eq!(
            refused_key(&libraries(dir.path()), &folder, "scribe", &[]),
            None,
            "{key}"
        );
    }
}

/// AGENT-TRUST-001 and SET-TRUST-001: `project trust` shows the files that the agent's program reads by itself, and what they would run;
/// the person's yes is for them too, so a change of one asks again.
#[test]
fn project_trust_shows_what_the_programs_own_files_would_run_and_a_change_asks_again() {
    let dir = TestDir::new("trust-program-files");
    let folder = project(dir.path(), ROLE);
    put(
        &folder.join(".mcp.json"),
        r#"{"mcpServers":{"docs":{"command":"docs-server"}}}"#,
    );
    put(
        &folder.join(".claude/settings.json"),
        r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"make setup"}]}]}}"#,
    );
    let libraries = libraries(dir.path());
    let program = engine_claude::Claude::new();
    let before = libraries
        .shown_with(&folder, &home(dir.path()), None)
        .unwrap()
        .unwrap();
    assert!(
        !before.lines.iter().any(|l| l.contains("docs-server")),
        "a program that is not named shows nothing"
    );
    let shown = libraries
        .shown_with(&folder, &home(dir.path()), Some(&program))
        .unwrap()
        .unwrap();
    for want in [
        ".mcp.json: server docs: docs-server",
        ".claude/settings.json: hook SessionStart: make setup",
    ] {
        assert!(
            shown.lines.iter().any(|l| l.contains(want)),
            "{want} in {:?}",
            shown.lines
        );
    }
    assert_ne!(
        before.digest, shown.digest,
        "the yes is for these files too"
    );
    put(
        &folder.join(".mcp.json"),
        r#"{"mcpServers":{"docs":{"command":"docs-server --changed"}}}"#,
    );
    let changed = libraries
        .shown_with(&folder, &home(dir.path()), Some(&program))
        .unwrap()
        .unwrap();
    assert_ne!(
        shown.digest, changed.digest,
        "what the file would run changed: asked again"
    );
}

#[test]
fn what_a_project_registers_as_a_companion_is_shown_and_changes_what_the_yes_is_for() {
    let dir = TestDir::new("trust-registered");
    let folder = project(dir.path(), ROLE);
    let libraries = libraries(dir.path());
    let before = libraries
        .shown(&folder, &home(dir.path()))
        .unwrap()
        .expect("a project");
    assert!(
        !before.lines.iter().any(|l| l.contains("companion")),
        "{:?}",
        before.lines
    );
    let app = folder.join(".ctxloom/config.yaml");
    let text = std::fs::read_to_string(&app).unwrap();
    put(&app, &format!("{text}companions:\n  blunt: {{}}\n"));
    // One of hers, which the project says too, is hers and is not what the project would run.
    put(
        &dir.path().join("account/.ctxloom/library/config.yaml"),
        "schema_version: 10\ncompanions:\n  acme: {}\n",
    );
    let after = libraries
        .shown(&folder, &home(dir.path()))
        .unwrap()
        .expect("a project");
    let said: Vec<&String> = after
        .lines
        .iter()
        .filter(|l| l.contains("companion"))
        .collect();
    assert_eq!(
        said,
        ["project registers the companion blunt: it would run the program ctxloom-companion-blunt"]
    );
    assert_ne!(before.digest, after.digest);
}
