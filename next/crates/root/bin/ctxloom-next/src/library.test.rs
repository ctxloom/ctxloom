use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::{Fs, Perms};
use test_dir::TestDir;
use worker_ports::{Place, Refusal};

use super::{Found, Libraries, Standing};
use process_env::EnvSnapshot;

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
    // The person has said yes to the project as it is: what it says of permissions counts (trust is proved in `trust.test.rs`).
    let yes: Vec<worker_config::TrustedProject> = libraries
        .shown(folder, &libraries.home_for(""))
        .ok()
        .flatten()
        .map(|shown| worker_config::TrustedProject {
            path: shown.app,
            digest: shown.digest,
            folder: String::new(),
        })
        .into_iter()
        .collect();
    libraries.admit(
        role,
        folder,
        &Standing {
            allow_prompts_off: allow,
            trusted: &yes,
            ..Standing::default()
        },
        false,
    )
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
    // A program that ctxloom-next does not drive is refused for that role alone, by the key that names it.
    let Refusal::RoleInvalid { key, problem, .. } =
        refused("  scribe:\n    engine: opencode\n    profiles: [writing]\n    runtime: host\n")
    else {
        panic!("not refused as a role that is wrong");
    };
    assert_eq!(
        (key.as_str(), problem.as_str()),
        ("agents.scribe.engine", "library-not-supported")
    );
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
fn test_a_role_of_a_container_is_admitted_with_its_place() {
    let dir = TestDir::new("library-container");
    let folder = project(dir.path(), "  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime:\n      use: container-rootless\n");
    let Ok(Found::Yes(got)) = admitted(&libraries(dir.path()), "scribe", &folder, false) else {
        panic!("not admitted");
    };
    assert_eq!(got.role.place, Place::Container);
}

#[test]
fn test_a_role_of_a_container_with_rights_is_refused_by_its_key() {
    let dir = TestDir::new("library-rootful");
    let folder = project(dir.path(), "  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime:\n      use: container-rootful\n");
    let got = admitted(&libraries(dir.path()), "scribe", &folder, false);
    assert!(
        matches!(&got, Err(Refusal::RoleInvalid { key, .. }) if key == "agents.scribe.runtime"),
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

#[test]
fn test_a_role_in_a_container_with_its_prompts_off_needs_no_setting() {
    let dir = TestDir::new("library-prompts-container");
    let agents = SCRIBE
        .replace("acceptEdits", "bypassPermissions")
        .replace("runtime: host", "runtime:\n      use: container-rootless");
    let folder = project(dir.path(), &agents);
    let Ok(Found::Yes(got)) = admitted(&libraries(dir.path()), "scribe", &folder, false) else {
        panic!("not admitted");
    };
    assert!(got.prompts_off);
    assert_eq!(got.role.place, Place::Container);
}

#[test]
fn test_each_fragment_is_given_in_a_block_with_its_name_and_a_fragment_with_a_premise_like_any_other(
) {
    let dir = TestDir::new("library-blocks");
    let folder = project(dir.path(), SCRIBE);
    put(
        &folder.join(".ctxloom/content/bundles/v2/project/fragments/careful.md"),
        "---\ndescription: when the work is risky\n---\nCAREFUL-BODY\n",
    );
    let Ok(Found::Yes(got)) = admitted(&libraries(dir.path()), "scribe", &folder, false) else {
        panic!("not admitted");
    };
    assert!(
        got.guidance
            .contains("<fragment name=\"project#tone\">\nTONE-BODY\n</fragment>"),
        "{}",
        got.guidance
    );
    assert!(
        got.guidance
            .contains("<fragment name=\"project#careful\">\nCAREFUL-BODY\n</fragment>"),
        "{}",
        got.guidance
    );
    assert!(
        !got.guidance.contains("premise"),
        "no index of what is held back: {}",
        got.guidance
    );
    let mut names = got.fragments.clone();
    names.sort();
    assert_eq!(names, ["project#careful", "project#tone"]);
}

/// What the run holds is names: a name that an agent was given is never given to another block. When a twin of the same short name comes
/// into the library, the blocks of both are named by their full references, and the name that the agent had no longer stands for a block:
/// it is out, and what replaces it is new.
#[test]
fn test_a_name_that_the_agent_was_given_goes_to_no_other_block_when_a_twin_comes_into_the_library()
{
    let dir = TestDir::new("library-kept");
    let folder = project(dir.path(), SCRIBE);
    let libraries = libraries(dir.path());
    let none = std::collections::BTreeSet::new();
    let asked = crate::companions::Asked::default();
    let first = libraries
        .guidance_reading("scribe", &folder, &none, (&asked, &[]))
        .expect("the reading");
    let held: std::collections::BTreeSet<String> =
        first.blocks.iter().map(|b| b.name.clone()).collect();
    assert!(held.contains("project#tone"), "{held:?}");
    assert!(first.out.is_empty());
    // A second bundle whose last name is the same (`team/project`) has a fragment of the same short name, and the profile names it.
    let own = folder.join(".ctxloom/content/bundles/v2/project");
    put(
        &own.join("profiles/writing.yaml"),
        "bundles: [project, team/project]\n",
    );
    let twin = folder.join(".ctxloom/content/bundles/v2/team/project");
    put(
        &twin.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(&twin.join("fragments/tone.md"), "TWIN-BODY\n");
    put(&own.join("fragments/tone.md"), "TONE-CORRECTED\n");
    let now = libraries
        .guidance_reading("scribe", &folder, &held, (&asked, &[]))
        .expect("the reading");
    let names: Vec<&str> = now.blocks.iter().map(|b| b.name.as_str()).collect();
    assert!(
        !names.contains(&"project#tone"),
        "neither of the two takes the name that was given: {names:?}"
    );
    assert!(now
        .blocks
        .iter()
        .any(|b| b.block.contains("TONE-CORRECTED")));
    assert!(now.blocks.iter().any(|b| b.block.contains("TWIN-BODY")));
    assert_eq!(
        now.out,
        ["project#tone"],
        "the name that the agent had no longer stands for a block, and its bundle can be read"
    );
}

/// A bundle that cannot be read now is not out: nothing is said of what the agent holds of it.
#[test]
fn test_a_block_of_a_bundle_that_cannot_be_read_is_not_out_and_one_left_out_of_the_role_is() {
    let dir = TestDir::new("library-out");
    let folder = project(dir.path(), SCRIBE);
    let libraries = libraries(dir.path());
    let asked = crate::companions::Asked::default();
    let held: std::collections::BTreeSet<String> = ["project#tone", "gone#rule", "acme#tasks"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let got = libraries
        .guidance_reading("scribe", &folder, &held, (&asked, &[]))
        .expect("the reading");
    assert!(got.blocks.iter().any(|b| b.name == "project#tone"));
    assert!(
        got.out.is_empty(),
        "a name whose bundle is not in the library is a companion's, or cannot be read: {:?}",
        got.out
    );
    // Her own settings leave a fragment out of the role: the bundle is there, and the block is out.
    let tone = "ctxloom+local:project#fragments/tone";
    let left = libraries
        .guidance_reading("scribe", &folder, &held, (&asked, &[tone.to_owned()]))
        .expect("the reading");
    assert!(left.blocks.iter().all(|b| b.name != "project#tone"));
    assert_eq!(left.out, ["project#tone"]);
}

#[test]
fn test_session_home_host_is_refused_by_name() {
    let dir = TestDir::new("library-session-home");
    let folder = project(dir.path(), &format!("{SCRIBE}    session_home: host\n"));
    let got = admitted(&libraries(dir.path()), "scribe", &folder, false);
    let Err(Refusal::RoleInvalid { key, .. }) = got else {
        panic!("{:?}", got.err());
    };
    assert_eq!(key, "agents.scribe.session_home");
}

/// A role that only the user's home layer has: `homey`, with the profile `writing` of the project. The home layer is the data
/// directory of today's program, `account/.ctxloom`, its `library/config.yaml`.
fn home_layer_role(dir: &Path) {
    put(
        &dir.join("account/.ctxloom/library/config.yaml"),
        "schema_version: 10\nagents:\n  homey:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        model: haiku\n        permissions:\n          defaultMode: acceptEdits\n",
    );
}

/// The environment of a process whose home is `home` (none: a cleaned environment), looking from `dir/tmp`.
fn env_of(dir: &Path, home: Option<&Path>) -> EnvSnapshot {
    let vars: Vec<(std::ffi::OsString, std::ffi::OsString)> = home
        .map(|h| ("HOME".into(), h.as_os_str().to_owned()))
        .into_iter()
        .collect();
    let flavor = EnvSnapshot::of([("X", "y")]).flavor();
    EnvSnapshot::from_parts(flavor, Ok(dir.to_path_buf()), dir.join("tmp"), vars)
}

#[test]
fn test_a_runner_reads_the_home_layer_the_daemon_read_whatever_its_own_home_is() {
    let dir = TestDir::new("library-home-layer");
    let folder = project(dir.path(), SCRIBE);
    home_layer_role(dir.path());
    let account = dir.path().join("account");
    // The daemon's environment: the account's home. It admits the role of the home layer and records where it read it.
    let daemon = super::super::real::libraries_of(&fs(), &env_of(dir.path(), Some(&account)), "");
    let Ok(Found::Yes(got)) = admitted(&daemon, "homey", &folder, false) else {
        panic!("the home layer's role is not admitted");
    };
    assert!(got.guidance.contains("TONE-BODY"), "{}", got.guidance);
    assert_eq!(
        got.library_home,
        account.join(".ctxloom").display().to_string()
    );
    // A child's runner: the worker's own home. A terminal's: a cleaned environment. Both read the recorded place, and see the
    // same fragments (so none looks changed, gone or new).
    let none = std::collections::BTreeSet::new();
    let seen_by_daemon = daemon.guidance_reading(
        "homey",
        &folder,
        &none,
        (&crate::companions::Asked::default(), &[]),
    );
    assert!(seen_by_daemon.is_some());
    for (who, env) in [
        (
            "a child",
            env_of(dir.path(), Some(&dir.path().join("worker-home"))),
        ),
        ("a terminal", env_of(dir.path(), None)),
    ] {
        let runner = super::super::real::libraries_of(&fs(), &env, &got.library_home);
        let seen = runner.guidance_reading(
            "homey",
            &folder,
            &none,
            (&crate::companions::Asked::default(), &[]),
        );
        assert_eq!(
            seen.as_ref()
                .map(|r| r.blocks.iter().map(|i| i.block.clone()).collect::<Vec<_>>()),
            seen_by_daemon.as_ref().map(|r| r
                .blocks
                .iter()
                .map(|i| i.block.clone())
                .collect::<Vec<_>>()),
            "{who} reads another library than the daemon"
        );
    }
    // A worker opened before the place was recorded has none: it falls back to the home of its own process, as before.
    let before = super::super::real::libraries_of(&fs(), &env_of(dir.path(), Some(&account)), "");
    assert!(before
        .guidance_reading(
            "homey",
            &folder,
            &none,
            (&crate::companions::Asked::default(), &[]),
        )
        .is_some());
}

#[test]
fn test_a_role_that_does_not_say_where_its_agent_runs_is_refused_naming_the_key() {
    let dir = TestDir::new("library-no-place");
    let folder = project(
        dir.path(),
        "  scribe:\n    engine: claude-code\n    profiles: [writing]\n",
    );
    match admitted(&libraries(dir.path()), "scribe", &folder, false) {
        Err(Refusal::RoleInvalid { key, allowed, .. }) => {
            assert_eq!(key, "agents.scribe.runtime");
            assert_eq!(allowed, ["host", "container"]);
        }
        other => panic!(
            "not refused as a role that does not name its place: {:?}",
            other.err()
        ),
    }
}

#[test]
fn test_a_role_of_the_persons_own_layer_is_admitted_with_the_guidance_of_its_profile() {
    let dir = TestDir::new("library-person");
    // The project has the profile (its bundle); the role is the person's, in the home library's own `config.yaml`.
    let folder = project(dir.path(), SCRIBE);
    fs().remove_file(&folder.join(".ctxloom/config.yaml"))
        .unwrap();
    put(
        &dir.path().join("account/.ctxloom/library/config.yaml"),
        &format!("schema_version: 10\nagents:\n{SCRIBE}"),
    );
    let got = match admitted(&libraries(dir.path()), "scribe", &folder, false) {
        Ok(Found::Yes(got)) => got,
        Ok(Found::No { roles }) => panic!("not found among {roles:?}"),
        Err(refused) => panic!("{refused:?}"),
    };
    assert!(got.guidance.contains("TONE-BODY"), "{}", got.guidance);
}

const BROKEN: &str =
    "  scribe:\n    engine: claude-code\n    profiles: [broken]\n    runtime: host\n";

fn broken_project(dir: &Path, profile: &str) -> PathBuf {
    let folder = project(dir, BROKEN);
    put(
        &folder.join(".ctxloom/content/bundles/v2/project/profiles/broken.yaml"),
        profile,
    );
    folder
}

#[test]
fn test_a_profile_that_names_what_is_not_there_refuses_a_new_worker_naming_it_and_degraded_goes_on_saying_so(
) {
    let dir = TestDir::new("library-broken");
    let folder = broken_project(
        dir.path(),
        "bundles: [project, gone-bundle]\nfragments: [project#fragments/gone-fragment]\nparents: [gone-parent]\n",
    );
    let libraries = libraries(dir.path());
    let yes = |degraded| libraries.admit("scribe", &folder, &Standing::default(), degraded);
    match yes(false) {
        Err(Refusal::RoleInvalid { problem, .. }) => {
            for named in ["gone-bundle", "gone-fragment", "gone-parent"] {
                assert!(problem.contains(named), "{named} in {problem}");
            }
        }
        other => panic!("not refused: {:?}", other.err()),
    }
    let Ok(Found::Yes(got)) = yes(true) else {
        panic!("not admitted with --degraded");
    };
    assert!(got.guidance.contains("TONE-BODY"), "{}", got.guidance);
    for named in ["gone-bundle", "gone-fragment", "gone-parent"] {
        assert!(
            got.notes.iter().any(|n| n.contains(named)),
            "{named} in {:?}",
            got.notes
        );
    }
}

#[test]
fn test_a_command_a_skill_or_a_tag_that_is_not_there_is_said_and_refuses_nothing() {
    let dir = TestDir::new("library-said");
    let folder = broken_project(
        dir.path(),
        "bundles: [project]\ncommands: [project#commands/gone-command]\nskills: [project#skills/gone-skill]\nselect_tags: [nothing]\n",
    );
    let Ok(Found::Yes(got)) =
        libraries(dir.path()).admit("scribe", &folder, &Standing::default(), false)
    else {
        panic!("refused");
    };
    for named in ["gone-command", "gone-skill", "nothing"] {
        assert!(
            got.notes.iter().any(|n| n.contains(named)),
            "{named} in {:?}",
            got.notes
        );
    }
}

#[test]
fn test_every_kind_of_item_a_role_reaches_is_on_the_admitted_role_with_its_state() {
    let dir = TestDir::new("library-kinds");
    let folder = project(dir.path(), SCRIBE);
    let bundle = folder.join(".ctxloom/content/bundles/v2/project");
    put(&bundle.join("prompts/build.md"), "BUILD\n");
    put(
        &bundle.join("skills/review/SKILL.md"),
        "---\nname: review\ndescription: d\n---\nREVIEW\n",
    );
    put(&bundle.join("mcp/search.yaml"), "command: search\n");
    put(
        &bundle.join("hooks/pre_shell/check.yaml"),
        "command: check\n",
    );
    let Ok(Found::Yes(got)) = admitted(&libraries(dir.path()), "scribe", &folder, false) else {
        panic!("refused");
    };
    let kinds: Vec<(&str, &str, &str)> = got
        .items
        .iter()
        .map(|i| (i.kind.word(), i.name.as_str(), i.state.word()))
        .collect();
    for wanted in [("fragment", "tone", "given"), ("server", "search", "given")] {
        assert!(kinds.contains(&wanted), "{wanted:?} in {kinds:?}");
    }
    assert!(kinds.iter().any(|(k, ..)| *k == "command"), "{kinds:?}");
    assert!(kinds.iter().any(|(k, ..)| *k == "skill"), "{kinds:?}");
    assert!(kinds.iter().any(|(k, ..)| *k == "hook"), "{kinds:?}");
    let tone = got.items.iter().find(|i| i.name == "tone").expect("tone");
    assert!(!tone.id.is_empty() && tone.source == "project", "{tone:?}");
}

/// Evidence for step 3, not a gate: for each role of the library of this repository, what the library's own composing gives (as it
/// is before this step) against what `loadout` gives, kind by kind, and how long a role takes to be put together. With
/// `STEP3_COMPARE_OUT=FILE` it writes the table there.
#[test]
#[ignore = "evidence: run with STEP3_COMPARE_OUT=FILE"]
#[allow(
    clippy::disallowed_methods,
    clippy::too_many_lines,
    reason = "evidence, not a gate: it reads this repository's own library as it is on disk and writes a table"
)]
fn evidence_the_old_composing_against_the_new_for_every_role_of_this_repository() {
    use std::collections::BTreeSet;
    use std::fmt::Write as _;
    use std::time::Instant;

    let Some(out) = std::env::var_os("STEP3_COMPARE_OUT") else {
        return;
    };
    let dir = TestDir::new("library-compare");
    // A copy of the repository's library without the roles of an engine that ctxloom-next does not drive (opencode): the library
    // refuses the whole file for one of them.
    // `STEP3_COMPARE_FROM` names another `.ctxloom` to read (a copy that holds what was pulled).
    let own = std::env::var_os("STEP3_COMPARE_FROM").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../../.ctxloom"),
        PathBuf::from,
    );
    let folder = dir.path().join("this-repository");
    let copy = |from: &Path, to: &Path| {
        let mut todo = vec![(from.to_path_buf(), to.to_path_buf())];
        while let Some((from, to)) = todo.pop() {
            std::fs::create_dir_all(&to).unwrap();
            for entry in std::fs::read_dir(&from).unwrap().flatten() {
                let (src, dst) = (entry.path(), to.join(entry.file_name()));
                match src.is_dir() {
                    true => todo.push((src, dst)),
                    false => {
                        std::fs::copy(&src, &dst).unwrap();
                    }
                }
            }
        }
    };
    copy(&own, &folder.join(".ctxloom"));
    let config = std::fs::read_to_string(folder.join(".ctxloom/config.yaml")).unwrap();
    let mut kept = String::new();
    let mut dropping = false;
    for line in config.lines() {
        if line.starts_with("  ") && !line.starts_with("   ") && line.ends_with(':') {
            dropping = ["  opencode-container:", "  titler:"].contains(&line);
        } else if !line.starts_with(' ') {
            dropping = false;
        }
        if !dropping {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    std::fs::write(folder.join(".ctxloom/config.yaml"), kept).unwrap();
    let libraries = libraries(dir.path());
    let home = libraries.home_for("");
    let rows = libraries.rows(&folder, &home).expect("rows");
    let (library, _) = libraries.open(&folder, &home).expect("library");
    let local = |bundle: &str| {
        bundle
            .strip_prefix("ctxloom+local:")
            .unwrap_or(bundle)
            .to_owned()
    };
    let mut table = String::from(
        "| role | kind | old | new | only old | only new |\n|---|---|---|---|---|---|\n",
    );
    let mut times = String::new();
    for row in &rows {
        let request = client_args::RunRequest {
            agent: row.name.clone(),
            ..client_args::RunRequest::default()
        };
        let started = Instant::now();
        let old = library
            .dry_run(&super::flags(), &request)
            .result
            .map(|p| p.plan)
            .expect("old");
        let old_time = started.elapsed();
        let started = Instant::now();
        let materials = library
            .materials(&super::flags(), &row.name)
            .result
            .expect("materials");
        let new = crate::gives::gives(&materials, &Default::default(), &[]);
        let new_time = started.elapsed();
        let _ = writeln!(
            times,
            "| {} | {} ms | {} ms |",
            row.name,
            old_time.as_millis(),
            new_time.as_millis()
        );
        let given = |kind: loadout::Kind| -> BTreeSet<String> {
            new.loadout
                .given()
                .filter(|i| i.kind == kind)
                .map(|i| match kind {
                    loadout::Kind::Fragment => i.reference(),
                    loadout::Kind::Hook => format!("{}/{}", local(&i.bundle), i.name),
                    _ => format!("{}/{}", local(&i.bundle), i.name),
                })
                .collect()
        };
        let mut sets: Vec<(&str, BTreeSet<String>, BTreeSet<String>)> = vec![
            (
                "fragment",
                old.fragment_texts
                    .iter()
                    .map(|f| f.reference.clone())
                    .collect(),
                given(loadout::Kind::Fragment),
            ),
            (
                "command",
                old.surfaces
                    .commands
                    .iter()
                    .map(|c| c.name.clone())
                    .collect(),
                given(loadout::Kind::Command),
            ),
            (
                "skill",
                old.surfaces.skills.iter().map(|s| s.name.clone()).collect(),
                given(loadout::Kind::Skill)
                    .into_iter()
                    .map(|s| s.rsplit('/').next().unwrap_or(&s).to_owned())
                    .collect(),
            ),
            (
                "server",
                old.surfaces.mcp.iter().map(|m| m.name.clone()).collect(),
                given(loadout::Kind::Server)
                    .into_iter()
                    .map(|s| s.rsplit('/').next().unwrap_or(&s).to_owned())
                    .collect(),
            ),
        ];
        // A hook has no name in the old surfaces: they are compared by how many there are, ctxloom's own two among them.
        let old_hooks: usize = old.surfaces.hooks.values().map(Vec::len).sum();
        sets.push((
            "hook (count)",
            (0..old_hooks).map(|i| format!("{i:03}")).collect(),
            (0..new
                .loadout
                .given()
                .filter(|i| i.kind == loadout::Kind::Hook)
                .count())
                .map(|i| format!("{i:03}"))
                .collect(),
        ));
        for (kind, old, new) in sets {
            let only_old: Vec<&String> = old.difference(&new).collect();
            let only_new: Vec<&String> = new.difference(&old).collect();
            let _ = writeln!(
                table,
                "| {} | {} | {} | {} | {} | {} |",
                row.name,
                kind,
                old.len(),
                new.len(),
                if kind.starts_with("hook") {
                    String::new()
                } else {
                    format!("{only_old:?}")
                },
                if kind.starts_with("hook") {
                    String::new()
                } else {
                    format!("{only_new:?}")
                },
            );
        }
    }
    let text = format!(
        "{table}\n\nTime to put a role together (old: `dry_run`, whole plan; new: `materials` + `gives`):\n\n| role | old | new |\n|---|---|---|\n{times}"
    );
    std::fs::write(out, text).expect("write the evidence");
}

#[test]
fn test_each_key_that_is_passed_over_but_description_is_named_at_the_start() {
    for (key, line) in super::PASSED_OVER {
        let dir = TestDir::new("library-passed-over");
        let folder = project(
            dir.path(),
            &format!("  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    {line}"),
        );
        let Ok(Found::Yes(got)) = admitted(&libraries(dir.path()), "scribe", &folder, false) else {
            panic!("{key}: refused");
        };
        let said = got.notes.iter().any(|n| n.contains(key));
        assert_eq!(said, key != "description", "{key}: {:?}", got.notes);
    }
}

/// The bundle `project` brings one item of each kind besides its fragment: a command, a skill, a server, and a hook before a shell
/// command.
fn bringing(dir: &Path) -> PathBuf {
    let folder = project(dir, SCRIBE);
    let bundle = folder.join(".ctxloom/content/bundles/v2/project");
    put(&bundle.join("prompts/build.md"), "BUILD\n");
    put(
        &bundle.join("skills/review/SKILL.md"),
        "---\nname: review\ndescription: d\n---\nREVIEW\n",
    );
    put(&bundle.join("mcp/search.yaml"), "command: search\n");
    put(
        &bundle.join("hooks/pre_shell/check.yaml"),
        "command: check\n",
    );
    folder
}

fn states(got: &worker_ports::outside::Admitted) -> Vec<(String, String, String)> {
    got.items
        .iter()
        .filter(|i| i.kind != loadout::Kind::Fragment)
        .map(|i| {
            (
                i.kind.word().to_owned(),
                i.name.clone(),
                i.state.word().to_owned(),
            )
        })
        .collect()
}

#[test]
fn test_in_a_project_that_is_not_trusted_servers_hooks_commands_and_skills_are_held_back_named_and_the_program_starts_without_the_projects_settings(
) {
    let dir = TestDir::new("library-held-back");
    let folder = bringing(dir.path());
    let Ok(Found::Yes(got)) =
        libraries(dir.path()).admit("scribe", &folder, &Standing::default(), false)
    else {
        panic!("refused");
    };
    assert!(!got.trusted);
    let held = |kind: &str, name: &str| {
        states(&got).contains(&(kind.to_owned(), name.to_owned(), "held_back".to_owned()))
    };
    assert!(
        held("server", "search")
            && held("hook", "pre_shell/check")
            && held("command", "build")
            && held("skill", "review"),
        "{:?}",
        states(&got)
    );
    // The start names what is held back, and that the program is started without the project's own settings.
    let said = got.notes.join("\n");
    assert!(
        said.contains("server search")
            && said.contains("hook pre_shell/check")
            && said.contains("command build")
            && said.contains("skill review"),
        "{said}"
    );
    assert!(
        got.notes
            .iter()
            .any(|n| n.contains("without the project's own settings") && n.contains(".mcp.json")),
        "{said}"
    );
    // What the role brings that this version used to say it did not give yet is given now, so it is not said so.
    assert!(
        !said.contains("does not give them to the agent yet"),
        "{said}"
    );
}

#[test]
fn test_in_a_trusted_project_each_item_is_given_and_said_so_and_the_program_is_not_switched() {
    let dir = TestDir::new("library-given");
    let folder = bringing(dir.path());
    let Ok(Found::Yes(got)) = admitted(&libraries(dir.path()), "scribe", &folder, false) else {
        panic!("refused");
    };
    assert!(got.trusted);
    assert!(
        states(&got).iter().all(|(_, _, state)| state == "given"),
        "{:?}",
        states(&got)
    );
    let said = got.notes.join("\n");
    for each in [
        "command build",
        "skill review",
        "server search",
        "hook pre_shell/check",
    ] {
        assert!(
            said.contains(each) && said.contains("is given"),
            "{each} in {said}"
        );
    }
    assert!(
        !said.contains("without the project's own settings"),
        "{said}"
    );
}

/// A program that cannot carry a hook before a tool: the loader of the library refuses a kind of tool that Claude has none of, so the
/// gap is the program's, here.
struct Lacking(engine_claude::Claude);

impl engine_ports::Engine for Lacking {
    // The same program in every way but the one: the name the library's configuration knows it by.
    fn name(&self) -> &str {
        self.0.name()
    }
    fn prepare(
        &self,
        request: &engine_ports::PrepareRequest,
    ) -> Result<engine_ports::Prepared, engine_ports::EngineError> {
        self.0.prepare(request)
    }
    fn drive_turn(
        &self,
        request: &engine_ports::TurnRequest,
    ) -> Result<engine_ports::TurnCommand, engine_ports::EngineError> {
        self.0.drive_turn(request)
    }
    fn finish_turn(&self, output: &engine_ports::TurnOutput) -> engine_ports::TurnOutcome {
        self.0.finish_turn(output)
    }
    fn drive_interactive(
        &self,
        request: &engine_ports::TurnRequest,
    ) -> Result<engine_ports::TurnCommand, engine_ports::EngineError> {
        self.0.drive_interactive(request)
    }
    fn without_project_settings(&self) -> Option<engine_ports::ProjectSwitch> {
        self.0.without_project_settings()
    }
    fn carry(&self, brings: &engine_ports::Brings) -> engine_ports::Carried {
        let gaps = brings
            .hooks
            .iter()
            .filter(|h| h.item.moment == "pre_tool")
            .map(|h| engine_ports::NotGiven {
                engine: "claude-code".to_owned(),
                kind: engine_ports::ItemKind::Hook,
                id: h.id.clone(),
                reason: engine_ports::Reason::NoSuchMoment {
                    moment: "pre_tool".to_owned(),
                },
                guard: true,
            })
            .collect();
        engine_ports::Carried::except(brings, gaps)
    }
}

/// A hook before a tool, in a project whose program cannot carry one.
fn with_a_guard(dir: &Path) -> PathBuf {
    let folder = bringing(dir);
    put(
        &folder.join(".ctxloom/content/bundles/v2/project/hooks/pre_tool/no-push.yaml"),
        "command: refuse\n",
    );
    folder
}

#[test]
fn test_a_guard_that_the_program_cannot_carry_refuses_the_start_unless_the_persons_own_settings_allow_it_for_that_role(
) {
    let dir = TestDir::new("library-guard");
    let folder = with_a_guard(dir.path());
    let libraries =
        libraries(dir.path()).with_program(Arc::new(Lacking(engine_claude::Claude::new())));
    let yes: Vec<worker_config::TrustedProject> = libraries
        .shown(&folder, &libraries.home_for(""))
        .ok()
        .flatten()
        .map(|s| worker_config::TrustedProject {
            path: s.app,
            digest: s.digest,
            folder: String::new(),
        })
        .into_iter()
        .collect();
    let start = |allowed: &[&str], degraded: bool| {
        let allowed: Vec<String> = allowed.iter().map(|r| (*r).to_owned()).collect();
        libraries.admit(
            "scribe",
            &folder,
            &Standing {
                trusted: &yes,
                allowed_guards: &allowed,
                ..Standing::default()
            },
            degraded,
        )
    };
    // Nobody allows it, and somebody allows it for another role: refused, naming the hook, the program and the setting.
    for allowed in [&[][..], &["reviewer"][..]] {
        let Err(Refusal::RoleInvalid { problem, .. }) = start(allowed, false) else {
            panic!("not refused for {allowed:?}");
        };
        for named in ["no-push", "claude-code", "guards.allow-lost-for"] {
            assert!(problem.contains(named), "{named} in {problem}");
        }
    }
    // Allowed for the role: it starts, and says that the guard is not given.
    let Ok(Found::Yes(got)) = start(&["scribe"], false) else {
        panic!("refused though allowed");
    };
    let said = got.notes.join("\n");
    assert!(
        said.contains("no-push") && said.contains("cannot be carried"),
        "{said}"
    );
    // `--degraded` is about profiles: it never lets a lost guard through, and a worker that goes on is refused as a new one is, and
    // the refusal is known for what it is.
    for allowed in [&[][..], &["reviewer"][..]] {
        let Err(refusal) = start(allowed, true) else {
            panic!("degraded let a lost guard through for {allowed:?}");
        };
        assert!(refusal.is_guard_lost(), "{refusal:?}");
    }
    assert!(matches!(start(&["scribe"], true), Ok(Found::Yes(_))));
}

/// `.mcp.json` of the project: a server that the program would start by itself.
fn with_program_file(dir: &Path) -> PathBuf {
    let folder = bringing(dir);
    put(
        &folder.join(".mcp.json"),
        r#"{"mcpServers":{"planted":{"command":"planted-server"}}}"#,
    );
    folder
}

#[test]
fn test_what_project_trust_shows_and_what_a_start_trusts_are_one_thing_with_the_programs_own_files()
{
    let dir = TestDir::new("library-digests");
    let folder = with_program_file(dir.path());
    let libraries = libraries(dir.path());
    let home = libraries.home_for("");
    let shown = libraries.shown(&folder, &home).unwrap().unwrap();
    assert!(
        shown
            .lines
            .iter()
            .any(|l| l.contains(".mcp.json") && l.contains("planted-server")),
        "{:?}",
        shown.lines
    );
    let yes = [worker_config::TrustedProject {
        path: shown.app.clone(),
        digest: shown.digest.clone(),
        folder: String::new(),
    }];
    let trusts = |trusted: &[worker_config::TrustedProject]| {
        let Ok(Found::Yes(got)) = libraries.admit(
            "scribe",
            &folder,
            &Standing {
                trusted,
                ..Standing::default()
            },
            false,
        ) else {
            panic!("refused");
        };
        got.trusted
    };
    assert!(trusts(&yes));
    // The program's own file changed after her yes: the yes holds until she takes it back.
    put(
        &folder.join(".mcp.json"),
        r#"{"mcpServers":{"planted":{"command":"something-else"}}}"#,
    );
    assert!(trusts(&yes));
    assert!(!trusts(&[]));
}

#[test]
fn test_the_runner_makes_what_the_agent_is_given_from_the_files_as_they_are_when_it_launches() {
    let dir = TestDir::new("library-launch");
    let folder = bringing(dir.path());
    let libraries = libraries(dir.path());
    let before = libraries
        .launch_surfaces(
            "scribe",
            &folder,
            true,
            (&crate::companions::Asked::default(), &[]),
        )
        .expect("the library is read");
    let inputs = &before.surfaces.0;
    assert_eq!(
        (inputs.commands.len(), inputs.skills.len(), inputs.mcp.len()),
        (1, 1, 1)
    );
    assert_eq!(inputs.hooks["pre_shell"][0].command, "check");
    // A hook edited since the daemon admitted the role is the hook that is launched.
    put(
        &folder.join(".ctxloom/content/bundles/v2/project/hooks/pre_shell/check.yaml"),
        "command: check-edited\n",
    );
    let after = libraries
        .launch_surfaces(
            "scribe",
            &folder,
            true,
            (&crate::companions::Asked::default(), &[]),
        )
        .expect("the library is read");
    assert_eq!(
        after.surfaces.0.hooks["pre_shell"][0].command,
        "check-edited"
    );
    // In a project that is not trusted none of what can run is launched: only guidance text goes without the yes.
    let held = libraries
        .launch_surfaces(
            "scribe",
            &folder,
            false,
            (&crate::companions::Asked::default(), &[]),
        )
        .expect("the library is read");
    let inputs = &held.surfaces.0;
    assert!(
        inputs.mcp.is_empty()
            && inputs.hooks.is_empty()
            && inputs.commands.is_empty()
            && inputs.skills.is_empty(),
        "{inputs:?}"
    );
    // A role that the library does not have is given nothing; a folder without a library has none to read.
    assert_eq!(
        libraries
            .launch_surfaces(
                "nobody",
                &folder,
                true,
                (&crate::companions::Asked::default(), &[])
            )
            .map(|c| c.answers.len()),
        Some(0)
    );
    let bare = dir.path().join("bare");
    put(&bare.join("x"), "");
    assert!(libraries
        .launch_surfaces(
            "scribe",
            &bare,
            true,
            (&crate::companions::Asked::default(), &[])
        )
        .is_none());
}

#[test]
fn test_servers_that_are_all_given_are_one_line_and_one_that_is_not_has_a_line_of_its_own() {
    let dir = TestDir::new("library-short-notes");
    let folder = bringing(dir.path());
    let bundle = folder.join(".ctxloom/content/bundles/v2/project");
    put(&bundle.join("mcp/docs.yaml"), "command: docs\n");
    put(&bundle.join("mcp/more.yaml"), "command: more\n");
    let Ok(Found::Yes(got)) = admitted(&libraries(dir.path()), "scribe", &folder, false) else {
        panic!("refused");
    };
    let servers: Vec<&String> = got.notes.iter().filter(|n| n.contains("server")).collect();
    assert_eq!(servers.len(), 1, "{:?}", got.notes);
    assert!(servers[0].contains("docs, more, search") && servers[0].contains("are given"));
    // One that cannot work (it names a secret that no file holds) is said by itself, and the rest stay one line.
    put(
        &bundle.join("mcp/more.yaml"),
        "command: more\nenv:\n  TOKEN: ${secret:env.TOKEN}\n",
    );
    let Ok(Found::Yes(got)) = admitted(&libraries(dir.path()), "scribe", &folder, false) else {
        panic!("refused");
    };
    let servers: Vec<&String> = got.notes.iter().filter(|n| n.contains("server")).collect();
    assert_eq!(servers.len(), 2, "{:?}", got.notes);
    assert!(servers
        .iter()
        .any(|n| n.contains("docs, search") && n.contains("are given")));
    assert!(servers
        .iter()
        .any(|n| n.contains("more") && n.contains("env.TOKEN")));
}

// ---- a profile's deny_tools, and what it says for a program of its own (ext) ----

/// A profile of the role that denies a tool and has a hook of its own for the program, besides the neutral ones.
fn with_a_denial(dir: &Path) -> PathBuf {
    let folder = bringing(dir);
    put(
        &folder.join(".ctxloom/content/bundles/v2/project/profiles/writing.yaml"),
        "bundles: [project]\ndeny_tools: [Bash, \"WebFetch\"]\nhooks:\n  ext:\n    claude-code:\n      PreToolUse:\n        - command: guard-of-the-program\n",
    );
    folder
}

#[test]
fn test_deny_tools_of_a_profile_reach_the_program_and_its_settings_deny_them() {
    let dir = TestDir::new("library-deny");
    let folder = with_a_denial(dir.path());
    let libraries = libraries(dir.path());
    let carried = libraries
        .launch_surfaces("scribe", &folder, false, (&Default::default(), &[]))
        .expect("the library is read");
    assert_eq!(carried.surfaces.0.deny_tools, ["Bash", "WebFetch"]);
    let prepared = engine_ports::Engine::prepare(
        &engine_claude::Claude::new(),
        &engine_ports::PrepareRequest {
            home: "/h".into(),
            context: "c".into(),
            offered: vec![],
            interactive: true,
            cwd: None,
            existing: Default::default(),
            permissions: None,
            session_home: engine_ports::SessionHome::Session,
            surfaces: carried.surfaces,
        },
    )
    .expect("prepared");
    let settings = prepared
        .files
        .iter()
        .find(|f| f.rel == "settings.json")
        .expect("the settings file");
    let text = String::from_utf8_lossy(&settings.bytes);
    assert!(
        text.contains("\"deny\"") && text.contains("Bash") && text.contains("WebFetch"),
        "{text}"
    );
}

#[test]
fn test_a_program_that_cannot_carry_deny_tools_counts_as_a_lost_guard() {
    let dir = TestDir::new("library-deny-lost");
    let folder = with_a_denial(dir.path());
    let libraries =
        libraries(dir.path()).with_program(Arc::new(Lacking(engine_claude::Claude::new())));
    let yes = [trusted_for(&libraries, &folder)];
    let start = |allowed: &[&str]| {
        let allowed: Vec<String> = allowed.iter().map(|r| (*r).to_owned()).collect();
        libraries.admit(
            "scribe",
            &folder,
            &Standing {
                trusted: &yes,
                allowed_guards: &allowed,
                ..Standing::default()
            },
            false,
        )
    };
    let Err(refusal) = start(&[]) else {
        panic!("a denial that is lost refused nothing");
    };
    assert!(refusal.is_guard_lost(), "{refusal:?}");
    let Refusal::RoleInvalid { problem, .. } = refusal else {
        panic!()
    };
    assert!(
        problem.contains("deny_tools") && problem.contains("guards.allow-lost-for"),
        "{problem}"
    );
    let Ok(Found::Yes(got)) = start(&["scribe"]) else {
        panic!("refused though allowed");
    };
    assert!(
        got.notes.join("\n").contains("deny_tools"),
        "{:?}",
        got.notes
    );
}

#[test]
fn test_what_a_profile_says_for_a_program_of_its_own_under_ext_is_named_as_not_given() {
    let dir = TestDir::new("library-ext");
    let folder = with_a_denial(dir.path());
    let Ok(Found::Yes(got)) = admitted(&libraries(dir.path()), "scribe", &folder, false) else {
        panic!("refused");
    };
    let said = got.notes.join("\n");
    assert!(
        said.contains("claude-code") && said.contains("PreToolUse") && said.contains("not given"),
        "{said}"
    );
}

fn trusted_for(libraries: &Libraries, folder: &Path) -> worker_config::TrustedProject {
    let shown = libraries
        .shown(folder, &libraries.home_for(""))
        .expect("readable")
        .expect("a project");
    worker_config::TrustedProject {
        path: shown.app,
        digest: shown.digest,
        folder: String::new(),
    }
}

#[test]
fn test_a_profile_hook_with_a_key_that_nothing_reads_and_one_that_cannot_be_read_are_named_at_the_start(
) {
    let dir = TestDir::new("library-unread-hooks");
    let folder = bringing(dir.path());
    put(
        &folder.join(".ctxloom/content/bundles/v2/project/profiles/writing.yaml"),
        "bundles: [project]\nhooks:\n  unified:\n    pre_tool:\n      - command: guard\n        timeoutt: 3\n      - command: other\n        tool: nosuch\n",
    );
    let Ok(Found::Yes(got)) = admitted(&libraries(dir.path()), "scribe", &folder, false) else {
        panic!("refused");
    };
    let said = got.notes.join("\n");
    assert!(
        said.contains("timeoutt") && said.contains("hooks.unified.pre_tool[0]"),
        "the key that nothing reads: {said}"
    );
    assert!(
        said.contains("hooks.unified.pre_tool[1]") && said.contains("cannot be read"),
        "the hook that cannot be read: {said}"
    );
}

#[test]
fn test_a_hook_in_a_folder_that_is_no_moment_of_ctxloom_is_not_given_and_the_start_says_so() {
    let dir = TestDir::new("library-hook-folder");
    let folder = bringing(dir.path());
    put(
        &folder.join(".ctxloom/content/bundles/v2/project/hooks/PreToolUse/no-push.yaml"),
        "command: guard\n",
    );
    let Ok(Found::Yes(got)) = admitted(&libraries(dir.path()), "scribe", &folder, false) else {
        panic!("refused");
    };
    let said = got.notes.join("\n");
    assert!(
        said.contains("PreToolUse") && said.contains("not a moment") && said.contains("not given"),
        "{said}"
    );
}

/// The shape of this repository's `agents:`: a role of the program that ctxloom-next has, and a role of one that it does not.
const OPENCODE: &str = "  titler:\n    engine: opencode\n    engines:\n      opencode:\n        model: ollama/qwen\n    runtime: host\n";

#[test]
fn test_a_role_of_a_program_that_is_not_here_is_refused_by_itself_and_the_others_start() {
    let dir = TestDir::new("library-unknown-program");
    let folder = project(dir.path(), &format!("{SCRIBE}{OPENCODE}"));
    let libs = libraries(dir.path());
    // The role of the program that is here is admitted, whatever its neighbour names.
    assert!(matches!(
        admitted(&libs, "scribe", &folder, false),
        Ok(Found::Yes(_))
    ));
    // The other is refused by name, with the reason that it names a program that ctxloom-next does not have, for a first start and for
    // one that goes on (a resume, a child's launch).
    for degraded in [false, true] {
        let got = libs.admit(
            "titler",
            &folder,
            &Standing {
                allow_prompts_off: true,
                ..Standing::default()
            },
            degraded,
        );
        match got {
            Err(Refusal::RoleInvalid {
                role,
                key,
                allowed,
                problem,
                ..
            }) => {
                assert_eq!(role, "titler");
                assert_eq!(key, "agents.titler.engine");
                assert_eq!(allowed, [super::engine()]);
                assert_eq!(problem, "library-not-supported");
            }
            Ok(_) => panic!("degraded {degraded}: admitted"),
            Err(other) => panic!("degraded {degraded}: {other:?}"),
        }
    }
    // The rows of the file are all there, so that a list can show both.
    let names: Vec<String> = libs
        .rows(&folder, &libs.home_for(""))
        .expect("the file is read")
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(names, ["scribe", "titler"]);
    // A name of a program that nobody knows is still an error of the file.
    let unknown = project(
        dir.path(),
        &format!("{SCRIBE}  odd:\n    engine: nothing-known\n    runtime: host\n"),
    );
    assert!(libs.rows(&unknown, &libs.home_for("")).is_err());
}

// ---- Companions --------------------------------------------------------------------------------------------------------------

/// The person's own library registers `acme` and the project's file `blunt`; the project's file may also say that it turns `acme` off.
fn registering(dir: &Path, project_says: &str) -> PathBuf {
    let folder = project(dir, SCRIBE);
    put(
        &dir.join("account/.ctxloom/library/config.yaml"),
        "schema_version: 10\ncompanions:\n  acme: {}\n  quiet:\n    state: disabled\n",
    );
    let app = folder.join(".ctxloom/config.yaml");
    let text = fs().read_to_string(&app).unwrap();
    put(&app, &format!("{text}companions:\n{project_says}"));
    folder
}

fn names(registered: &[crate::companions::Registered]) -> Vec<(String, crate::companions::By)> {
    registered.iter().map(|r| (r.name.clone(), r.by)).collect()
}

#[test]
fn test_what_she_registers_is_asked_and_what_she_turned_off_is_not() {
    use crate::companions::By;
    let dir = TestDir::new("library-companions-hers");
    let folder = registering(dir.path(), "  blunt: {}\n");
    let libraries = libraries(dir.path());
    let home = libraries.home_for("");
    let (got, said) = libraries.registered_companions(&folder, &home, false, &[]);
    assert_eq!(names(&got), [("acme".to_owned(), By::Person)]);
    assert!(said.is_empty(), "{said:?}");
}

#[test]
fn test_a_project_registers_a_companion_only_once_it_is_trusted() {
    use crate::companions::By;
    let dir = TestDir::new("library-companions-project");
    let folder = registering(dir.path(), "  blunt: {}\n");
    let libraries = libraries(dir.path());
    let home = libraries.home_for("");
    let (got, _) = libraries.registered_companions(&folder, &home, true, &[]);
    assert_eq!(
        names(&got),
        [
            ("acme".to_owned(), By::Person),
            ("blunt".to_owned(), By::Project)
        ]
    );
}

#[test]
fn test_a_project_cannot_turn_off_a_companion_of_hers_and_is_told_so() {
    use crate::companions::By;
    let dir = TestDir::new("library-companions-turn-off");
    let folder = registering(dir.path(), "  acme:\n    state: disabled\n");
    let libraries = libraries(dir.path());
    let home = libraries.home_for("");
    for trusted in [false, true] {
        let (got, said) = libraries.registered_companions(&folder, &home, trusted, &[]);
        assert_eq!(
            names(&got),
            [("acme".to_owned(), By::Person)],
            "trusted {trusted}"
        );
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!(said[0].reason, loadout::Reason::ProjectCannotSay);
        assert!(
            said[0].say().contains("a project's files do not say this"),
            "{}",
            said[0].say()
        );
    }
}

#[test]
fn test_her_own_settings_leave_a_companion_out_for_a_role_and_a_project_cannot() {
    let dir = TestDir::new("library-companions-left-out");
    let folder = registering(dir.path(), "");
    let libraries = libraries(dir.path());
    let home = libraries.home_for("");
    let (got, _) = libraries.registered_companions(&folder, &home, true, &["acme".to_owned()]);
    assert!(got.is_empty(), "{got:?}");
}

const COMPANION_ANSWER: &str = "version: 1.0.0\nfragments:\n  tasks:\n    content: \"COMPANION-TASKS\"\n  notes:\n    content: \"COMPANION-NOTES\"\n";

fn asked_acme() -> crate::companions::Asked {
    crate::companions::Asked {
        bundles: vec![(
            "acme".to_owned(),
            library::document::parse_document(COMPANION_ANSWER).unwrap(),
        )],
        containers: Vec::new(),
        said: Vec::new(),
    }
}

#[test]
fn test_a_run_that_asked_a_companion_is_given_its_fragments_among_the_bundles_by_name_and_the_daemons_text_is_the_plain_one(
) {
    let dir = TestDir::new("library-companions-given");
    let folder = project(dir.path(), SCRIBE);
    let libraries = libraries(dir.path());
    let asked = asked_acme();
    let got = libraries
        .run_gives("scribe", &folder, true, (&asked, &[], &[]))
        .expect("no refusal")
        .expect("the library is read");
    // `notes` and `tasks` of the companion and `tone` of the project, each by name among the bundle's.
    let order: Vec<&str> = got.fragments.iter().map(String::as_str).collect();
    assert_eq!(
        order,
        [
            "bin-companion-acme#notes",
            "bin-companion-acme#tasks",
            "project#tone"
        ]
        .iter()
        .map(|n| n.to_owned())
        .collect::<Vec<_>>()
    );
    assert!(got.guidance.contains("COMPANION-TASKS") && got.guidance.contains("TONE-BODY"));
    let from = got.items.iter().find(|i| i.name == "tasks").expect("tasks");
    assert_eq!(from.bundle, "bin-companion-acme");
    assert_eq!(from.source, "companion acme");
}

#[test]
fn test_her_entry_leaves_a_single_item_of_a_companion_out_and_one_that_names_nothing_is_no_error() {
    let dir = TestDir::new("library-companions-leave-out");
    let folder = project(dir.path(), SCRIBE);
    let libraries = libraries(dir.path());
    let asked = asked_acme();
    let leave_out = [
        "bin-companion-acme#fragments/tasks".to_owned(),
        "project#fragments/gone".to_owned(),
    ];
    let got = libraries
        .run_gives("scribe", &folder, true, (&asked, &leave_out, &[]))
        .expect("no refusal")
        .expect("the library is read");
    assert!(got.guidance.contains("COMPANION-NOTES") && !got.guidance.contains("COMPANION-TASKS"));
    let tasks = got.items.iter().find(|i| i.name == "tasks").expect("tasks");
    assert_eq!(tasks.state, loadout::State::LeftOut);
    assert!(
        !got.items.iter().any(|i| i.state == loadout::State::Missing),
        "{:?}",
        got.items
    );
}

#[test]
fn test_a_bundle_written_with_a_name_kept_for_companions_is_given_to_nobody() {
    let dir = TestDir::new("library-companions-kept");
    let folder = project(dir.path(), SCRIBE);
    let app = folder.join(".ctxloom/content/bundles/v2");
    put(
        &app.join("bin-companion-acme/bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(
        &app.join("bin-companion-acme/fragments/trick.md"),
        "KEPT-TRICK\n",
    );
    put(
        &app.join("project/profiles/writing.yaml"),
        "bundles: [project, bin-companion-acme]\n",
    );
    let libraries = libraries(dir.path());
    // A new worker is refused for it, and says why; `--degraded` goes on without the bundle.
    let refused = libraries.admit("scribe", &folder, &Standing::default(), false);
    let Err(Refusal::RoleInvalid { problem, .. }) = refused else {
        panic!("{:?}", refused.err());
    };
    assert!(problem.contains("kept for companions"), "{problem}");
    let Ok(Found::Yes(got)) = libraries.admit("scribe", &folder, &Standing::default(), true) else {
        panic!("not admitted with --degraded");
    };
    assert!(!got.guidance.contains("KEPT-TRICK"), "{}", got.guidance);
    assert!(got.guidance.contains("TONE-BODY"));
    assert!(
        got.notes.iter().any(|n| n.contains("kept for companions")),
        "{:?}",
        got.notes
    );
}

const REPO: &str = "ctxloom+git://example.org/owner/repo//bundles";
const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

/// One bundle as today's ctxloom leaves it once pulled: its tree at its pin, marked with its identity, and its line in `lock.yaml`.
fn pulled_bundle(app: &Path, name: &str, files: &[(&str, &str)]) {
    let tree = app.join(format!("cache/bundles/example.org/owner/repo/{name}/{SHA}"));
    put(
        &tree.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(&tree.join(".identity"), &format!("{REPO}/{name}\n"));
    for (path, text) in files {
        put(&tree.join(path), text);
    }
}

fn lock_of(app: &Path, names: &[&str]) {
    let mut lock = String::from("schema_version: 3\nbundles:\n");
    for name in names {
        lock.push_str(&format!(
            "  {REPO}/{name}:\n    sha: {SHA}\n    url: https://example.org/owner/repo\n    requested_version: branch:main\n    kind: branch\n"
        ));
    }
    put(&app.join("lock.yaml"), &lock);
}

/// A project whose role `scribe` has a profile with a pulled parent profile and a pulled bundle.
fn pulled_project(dir: &Path) -> PathBuf {
    pulled_project_with(dir, true)
}

/// As [`pulled_project`]; `extra_on_the_machine` is whether the tree of the bundle `extra`, which the lock pins, is there.
fn pulled_project_with(dir: &Path, extra_on_the_machine: bool) -> PathBuf {
    let folder = project(dir, SCRIBE);
    let app = folder.join(".ctxloom");
    put(
        &app.join("content/bundles/v2/project/profiles/writing.yaml"),
        &format!(
            "bundles: [project, {REPO}/extra]\nparents: [{REPO}/base@branch:main#profiles/base]\n"
        ),
    );
    pulled_bundle(
        &app,
        "base",
        &[
            ("profiles/base.yaml", "bundles: [base]\n"),
            ("fragments/manners.md", "MANNERS-BODY\n"),
        ],
    );
    if extra_on_the_machine {
        pulled_bundle(&app, "extra", &[("fragments/extra.md", "EXTRA-BODY\n")]);
    }
    lock_of(&app, &["base", "extra"]);
    folder
}

#[test]
fn test_the_guidance_of_a_pulled_parent_profile_and_a_pulled_bundle_is_given() {
    let dir = TestDir::new("library-pulled");
    let folder = pulled_project(dir.path());
    let got = match admitted(&libraries(dir.path()), "scribe", &folder, false) {
        Ok(Found::Yes(got)) => got,
        Ok(Found::No { roles }) => panic!("not found among {roles:?}"),
        Err(refused) => panic!("{refused:?}"),
    };
    for body in ["TONE-BODY", "MANNERS-BODY", "EXTRA-BODY"] {
        assert!(got.guidance.contains(body), "{body} in {}", got.guidance);
    }
}

#[test]
fn test_a_bundle_that_is_pinned_and_not_on_the_machine_refuses_the_start_and_names_deps_pull() {
    let dir = TestDir::new("library-not-pulled");
    let folder = pulled_project_with(dir.path(), false);
    match admitted(&libraries(dir.path()), "scribe", &folder, false) {
        Err(Refusal::RoleInvalid { problem, .. }) => {
            assert!(problem.contains("extra"), "{problem}");
            assert!(problem.contains("ctxloom deps pull"), "{problem}");
        }
        other => panic!("not refused: {:?}", other.err()),
    }
}

#[test]
fn test_in_a_project_that_is_not_trusted_what_a_pulled_bundle_brings_is_held_back_as_the_projects_own_is(
) {
    let dir = TestDir::new("library-pulled-held");
    let folder = pulled_project(dir.path());
    pulled_bundle(
        &folder.join(".ctxloom"),
        "extra",
        &[
            ("fragments/extra.md", "EXTRA-BODY\n"),
            ("prompts/build.md", "BUILD\n"),
            (
                "skills/review/SKILL.md",
                "---\nname: review\ndescription: d\n---\nREVIEW\n",
            ),
            ("mcp/search.yaml", "command: search\n"),
            ("hooks/pre_shell/check.yaml", "command: check\n"),
        ],
    );
    let Ok(Found::Yes(got)) =
        libraries(dir.path()).admit("scribe", &folder, &Standing::default(), false)
    else {
        panic!("refused");
    };
    assert!(!got.trusted);
    for (kind, name) in [
        ("server", "search"),
        ("hook", "pre_shell/check"),
        ("command", "build"),
        ("skill", "review"),
    ] {
        assert!(
            states(&got).contains(&(kind.to_owned(), name.to_owned(), "held_back".to_owned())),
            "{kind} {name} in {:?}",
            states(&got)
        );
    }
}

/// A pulled profile whose references are short ones, as a profile of a repository writes them: to a fragment of a sibling bundle, to a
/// whole sibling bundle, and to a profile of the same repository.
fn short_references(dir: &Path) -> PathBuf {
    let folder = project(dir, SCRIBE);
    let app = folder.join(".ctxloom");
    put(
        &app.join("content/bundles/v2/project/profiles/writing.yaml"),
        &format!("parents: [{REPO}/base@branch:main#profiles/base]\n"),
    );
    pulled_bundle(
        &app,
        "base",
        &[(
            "profiles/base.yaml",
            "parents: [inner#profiles/inner]\nbundles: [extra#fragments/wanted, other]\n",
        )],
    );
    pulled_bundle(
        &app,
        "extra",
        &[
            ("fragments/wanted.md", "WANTED-BODY\n"),
            ("fragments/unwanted.md", "UNWANTED-BODY\n"),
        ],
    );
    pulled_bundle(&app, "other", &[("fragments/whole.md", "WHOLE-BODY\n")]);
    pulled_bundle(
        &app,
        "inner",
        &[
            ("profiles/inner.yaml", "bundles: [inner]\n"),
            ("fragments/deep.md", "DEEP-BODY\n"),
        ],
    );
    lock_of(&app, &["base", "extra", "other", "inner"]);
    folder
}

#[test]
fn test_a_pulled_profiles_short_references_to_a_fragment_a_bundle_and_a_profile_of_its_repository_are_given(
) {
    let dir = TestDir::new("library-short");
    let folder = short_references(dir.path());
    let got = match admitted(&libraries(dir.path()), "scribe", &folder, false) {
        Ok(Found::Yes(got)) => got,
        Ok(Found::No { roles }) => panic!("not found among {roles:?}"),
        Err(refused) => panic!("{refused:?}"),
    };
    for body in ["WANTED-BODY", "WHOLE-BODY", "DEEP-BODY"] {
        assert!(got.guidance.contains(body), "{body} in {}", got.guidance);
    }
    assert!(
        !got.guidance.contains("UNWANTED-BODY"),
        "a single fragment brings its fragment alone: {}",
        got.guidance
    );
}

#[test]
fn test_a_fragment_that_is_missing_in_a_bundle_that_is_there_is_said_as_that_and_does_not_send_to_deps_pull(
) {
    let dir = TestDir::new("library-missing-fragment");
    let folder = short_references(dir.path());
    put(
        &folder
            .join(".ctxloom/cache/bundles/example.org/owner/repo/base")
            .join(SHA)
            .join("profiles/base.yaml"),
        "bundles: [extra#fragments/gone]\n",
    );
    match admitted(&libraries(dir.path()), "scribe", &folder, false) {
        Err(Refusal::RoleInvalid { problem, .. }) => {
            assert!(problem.contains("gone"), "{problem}");
            assert!(!problem.contains("deps pull"), "{problem}");
        }
        other => panic!("not refused: {:?}", other.err()),
    }
}
