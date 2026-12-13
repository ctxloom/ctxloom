//! A project's places as the daemon's destroy reaches them, under a
//! temporary root (never the real home).

use daemon_api::Places;

use super::{ProjectPlaces, ProjectScratches};
use crate::fixtures;

/// A run record that proves nothing of any session: its run ended by a lapse, or it never had one.
struct Unproven;

impl crate::board_liveness::RunRecord for Unproven {
    fn run_open(&self, _: &str, _: &str) -> Option<bool> {
        None
    }

    fn unsettled(&self, _: &str) -> Vec<String> {
        Vec::new()
    }
}

/// A run record in which every session has no run open.
struct Idle;

impl crate::board_liveness::RunRecord for Idle {
    fn run_open(&self, _: &str, _: &str) -> Option<bool> {
        Some(false)
    }

    fn unsettled(&self, _: &str) -> Vec<String> {
        Vec::new()
    }
}

fn places(root: &file_system::Rooted) -> std::sync::Arc<ProjectPlaces> {
    ProjectPlaces::at(
        (
            &fixtures::fs(),
            &root.root().join("home"),
            &root.root().join("tmp"),
        ),
        std::sync::Arc::new(Idle),
    )
}

/// A project's purge age is read from the configuration at its registered root, whatever the
/// daemon's own directory (owner ruling 2026-11-12).
#[test]
fn the_purge_age_is_read_from_the_registered_root() {
    let root = fixtures::root();
    let project = root.root().join("work/calm");
    fixtures::mkdirs(project.join(".ctxloom"));
    fixtures::put_mode(
        project.join(".ctxloom/config.yaml"),
        "schema_version: 8\nsession_purge_age: 45d\n",
        0o644,
    );
    fixtures::mkdirs(root.root().join("home"));
    let mut settings = places(&root).settings(&project.display().to_string(), &[]);
    assert_eq!(settings.purge_age().unwrap(), Some("45d".to_string()));
}

/// A session's files live in the ctxloom home under its project's id, not in the project, so the
/// survey of its files finds them there (landlock design 8A).
#[test]
fn a_sessions_files_are_its_projects_in_the_home() {
    let root = fixtures::root();
    let home = root.root().join("home");
    let dir = session_ports::session_dir(&home, "calm-otter", "amber-swift-owl");
    fixtures::mkdirs(dir.join("native"));
    fixtures::put_mode(dir.join("design-notes.md"), "notes", 0o644);
    let mut files = places(&root).files("calm-otter");
    let rels: Vec<String> = files
        .survey("amber-swift-owl")
        .unwrap()
        .into_iter()
        .map(|item| item.rel)
        .collect();
    assert_eq!(rels, ["design-notes.md"]);
}

/// The places' notion of now is the real clock's, after the epoch and not a fixed instant.
#[test]
fn now_is_the_clocks() {
    let root = fixtures::root();
    assert!(places(&root).now().seconds > 1_700_000_000);
}

fn scratches(root: &file_system::Rooted) -> std::sync::Arc<ProjectScratches> {
    scratches_over(root, std::sync::Arc::new(Idle))
}

fn scratches_over(
    root: &file_system::Rooted,
    record: std::sync::Arc<dyn crate::board_liveness::RunRecord>,
) -> std::sync::Arc<ProjectScratches> {
    ProjectScratches::at(
        (
            &fixtures::fs(),
            &root.root().join("home"),
            &root.root().join("tmp"),
        ),
        record,
    )
}

/// git in `dir` with a clean identity and none of the caller's environment.
fn git(dir: &std::path::Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", path())
        .env("HOME", dir)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The host's `PATH`, which finds git.
fn path() -> String {
    ctxloom_compose::fixtures::host_snapshot()
        .utf8("PATH")
        .unwrap_or_default()
        .to_string()
}

/// A session's checkouts are under the account's ctxloom home by its project's id, so the daemon's
/// destroy finds them there, and a checkout holding uncommitted work is spared and keeps its
/// session (merge item 1; owner ruling 2026-11-12, Q1).
#[test]
fn a_sessions_checkout_under_the_account_home_is_found_and_spared() {
    let root = fixtures::root();
    let home = root.root().join("home");
    let project = root.root().join("work/calm");
    fixtures::mkdirs(&project);
    fixtures::mkdirs(session_ports::session_dir(
        &home,
        "calm-otter",
        "amber-swift-owl",
    ));
    let lock = session_ports::lock_path(&home, "calm-otter", "amber-swift-owl");
    fixtures::mkdirs(lock.parent().unwrap());
    fixtures::put_mode(lock, "", 0o644);
    fixtures::put_mode(project.join("README.md"), "calm", 0o644);
    git(&project, &["init", "-q"]);
    git(&project, &["add", "README.md"]);
    git(&project, &["commit", "-q", "-m", "first"]);
    let checkout =
        isolation_ports::session_worktrees(&home, "calm-otter", "amber-swift-owl").join("dev");
    fixtures::mkdirs(checkout.parent().unwrap());
    git(
        &project,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "ctxloom/amber-swift-owl/dev",
            &checkout.display().to_string(),
        ],
    );
    fixtures::put_mode(checkout.join("wip.txt"), "unsaved", 0o644);
    use daemon_api::Scratches;
    let mut worktrees = scratches(&root).worktrees(
        &project.display().to_string(),
        "calm-otter",
        &[("PATH".to_string(), path())],
    );
    let report = worktrees.worktrees(Some("amber-swift-owl"), false).unwrap();
    assert_eq!(report.worktrees.len(), 1, "{report:?}");
    assert_eq!(report.spared, 1, "{report:?}");
}

/// The daemon's context assembly holds a premised fragment back and answers the index as data,
/// leaving its wording to the MCP tool and the CLI at their presentation (E2, owner 2026-11-17;
/// step 10a U2).
#[test]
fn an_assembly_answers_what_its_premises_held_back_as_data() {
    use daemon_api::Libraries;
    let root = fixtures::root();
    let project = root.root().join("work/calm");
    let bundle = project.join(".ctxloom/content/bundles/v2/demo");
    fixtures::mkdirs(bundle.join("fragments"));
    fixtures::put_mode(
        bundle.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
        0o644,
    );
    fixtures::put_mode(
        bundle.join("fragments/later.md"),
        "---\ndescription: about to do the later thing\n---\nLATER-BODY\n",
        0o644,
    );
    fixtures::put_mode(bundle.join("fragments/rules.md"), "RULES-BODY\n", 0o644);
    let profiles = project.join(".ctxloom/content/bundles/v2/project/profiles");
    fixtures::mkdirs(&profiles);
    fixtures::put_mode(
        project.join(".ctxloom/content/bundles/v2/project/bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
        0o644,
    );
    fixtures::put_mode(profiles.join("dev.yaml"), "bundles: [demo]\n", 0o644);
    fixtures::put_mode(
        project.join(".ctxloom/config.yaml"),
        "schema_version: 9\n",
        0o644,
    );
    fixtures::mkdirs(root.root().join("home"));
    fixtures::mkdirs(root.root().join("tmp"));
    let libraries = super::ProjectLibraries {
        home: root.root().join("home"),
        temp: root.root().join("tmp"),
    };
    let request = daemon_proto::v1::AssembleContextRequest {
        profiles: vec!["dev".to_string()],
        ..daemon_proto::v1::AssembleContextRequest::default()
    };
    let mut answered = None;
    libraries
        .read(&project.display().to_string(), &[], &mut |library| {
            let flags = client_args::Flags::default();
            let read = library_api::reads::assemble_context(library, &flags, "users/me", &request);
            answered = Some(read.result.expect("assembled"));
        })
        .expect("read");
    let assembled = answered.expect("read");
    // E2 (owner 2026-11-17): the index is answered as data, never
    // rendered here; the edge that shows the context renders it.
    let premised = assembled.premised.clone();
    let context = assembled.context;
    assert!(context.contains("RULES-BODY"), "{context}");
    assert!(!context.contains("LATER-BODY"), "held back: {context}");
    assert!(!context.contains("Conditional guidance"), "{context}");
    assert_eq!(premised.len(), 1, "{premised:?}");
    assert!(premised[0].fragment.ends_with("later"), "{premised:?}");
    assert_eq!(premised[0].premise, "about to do the later thing");
}

/// A read's checkout is named once, in its tree's `state/checkout`, and read back after (step 10a
/// U2).
#[test]
fn a_checkouts_harp_is_minted_once_into_its_tree() {
    use library_station::CheckoutHarps;
    let root = fixtures::root();
    let tree = root.root().join("work/calm/.ctxloom");
    fixtures::mkdirs(&tree);
    let harps = super::TreeHarps(fixtures::fs());
    let first = harps.harp(&tree.display().to_string()).unwrap();
    let again = harps.harp(&tree.display().to_string()).unwrap();
    assert_eq!(first, again);
    let kept = fixtures::fs()
        .read_to_string(&tree.join("state/checkout"))
        .unwrap();
    assert_eq!(kept.trim(), first);
}

/// The home's library is observed as a tree only where the home (the data directory) is there
/// (step 10a U2), and it is the home's `library` directory (D-layout), made when it is not there
/// yet: a write into it must find it observed.
#[test]
fn a_reads_home_is_ctxloom_s_own() {
    use library_station::Observers;
    let root = fixtures::root();
    let home = root.root().join("home").join(".ctxloom");
    fixtures::mkdirs(home.parent().unwrap());
    let gits = super::CallerGits {
        fs: fixtures::fs(),
        home: home.clone(),
        vcs: std::sync::Arc::new(worktree_git::GitLibraryVcs::new(
            fixtures::fs(),
            worktree_git::Git::on(
                fixtures::fs(),
                std::sync::Arc::new(process_env::EnvSnapshot::from_process()),
            ),
        )),
        scanner: std::sync::Arc::new(super::TreeScanner::new(fixtures::fs())),
    };
    assert_eq!(gits.home_tree(), None, "no data directory, no tree");
    fixtures::mkdirs(&home);
    let library = home.join("library");
    assert_eq!(gits.home_tree(), Some(library.display().to_string()));
    assert!(
        fixtures::fs().metadata(&library).is_ok(),
        "made where it was not"
    );
}

/// A home that still holds its files at its root (the layout before D-layout) has no tree made
/// beside them: nothing is created under a home that has not been migrated.
#[test]
fn a_home_not_yet_migrated_is_not_given_a_library() {
    use library_station::Observers;
    let root = fixtures::root();
    let home = root.root().join("home").join(".ctxloom");
    fixtures::mkdirs(&home);
    fixtures::put_mode(home.join("config.yaml"), "schema_version: 9\n", 0o644);
    let gits = super::CallerGits {
        fs: fixtures::fs(),
        home: home.clone(),
        vcs: std::sync::Arc::new(worktree_git::GitLibraryVcs::new(
            fixtures::fs(),
            worktree_git::Git::on(
                fixtures::fs(),
                std::sync::Arc::new(process_env::EnvSnapshot::from_process()),
            ),
        )),
        scanner: std::sync::Arc::new(super::TreeScanner::new(fixtures::fs())),
    };
    assert_eq!(gits.home_tree(), None);
    assert!(fixtures::fs().metadata(&home.join("library")).is_err());
}

/// A library read opens the nearest `.ctxloom` above the caller's directory as a process there
/// would, and none outside a project (E1; step 10a U2).
#[test]
fn a_reads_library_is_the_one_its_callers_directory_finds() {
    use daemon_api::Libraries;
    let root = fixtures::root();
    let project = root.root().join("work/calm");
    fixtures::mkdirs(project.join(".ctxloom/content/bundles/v2/project/profiles"));
    fixtures::mkdirs(project.join("src/deep"));
    fixtures::put_mode(
        project.join(".ctxloom/config.yaml"),
        "schema_version: 9\n",
        0o644,
    );
    fixtures::put_mode(
        project.join(".ctxloom/content/bundles/v2/project/bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
        0o644,
    );
    fixtures::put_mode(
        project.join(".ctxloom/content/bundles/v2/project/profiles/dev.yaml"),
        "description: the dev one\n",
        0o644,
    );
    fixtures::mkdirs(root.root().join("home"));
    fixtures::mkdirs(root.root().join("tmp"));
    fixtures::mkdirs(root.root().join("elsewhere"));
    let libraries = super::ProjectLibraries {
        home: root.root().join("home"),
        temp: root.root().join("tmp"),
    };
    let deep = project.join("src/deep").display().to_string();
    assert_eq!(
        libraries.root(&deep, &[]),
        Some(project.display().to_string())
    );
    let elsewhere = root.root().join("elsewhere").display().to_string();
    assert_eq!(libraries.root(&elsewhere, &[]), None);
    assert_eq!(libraries.root("", &[]), None);
    let mut profiles = Vec::new();
    libraries
        .read(&deep, &[], &mut |library| {
            let listed = library
                .profile_list(&client_args::Flags::default())
                .result
                .unwrap();
            profiles = listed.rows.iter().map(|r| r.display_name.clone()).collect();
        })
        .unwrap();
    assert_eq!(profiles, ["dev"]);
}
/// A fresh checkout harp is a minted name, never empty and never a constant.
#[test]
fn a_fresh_checkout_harp_is_minted_each_time() {
    use library_station::CheckoutHarps;
    let harps = super::TreeHarps(fixtures::fs());
    let (one, two) = (harps.fresh(), harps.fresh());
    assert!(!one.is_empty() && one != two, "{one} {two}");
}

/// A root's recorded project is the id its project-id marker holds, and none where no marker is
/// written.
#[test]
fn a_roots_recorded_project_is_the_id_its_marker_holds() {
    use daemon_api::Libraries;
    let root = fixtures::root();
    let project = root.root().join("work/calm");
    fixtures::mkdirs(project.join(".ctxloom"));
    fixtures::mkdirs(root.root().join("home"));
    fixtures::mkdirs(root.root().join("tmp"));
    let libraries = super::ProjectLibraries {
        home: root.root().join("home"),
        temp: root.root().join("tmp"),
    };
    let at = project.display().to_string();
    assert_eq!(libraries.recorded_project(&at, &[]), None);
    fixtures::put_mode(
        project.join(".ctxloom/project"),
        "deflected-sultry-viability\n",
        0o644,
    );
    assert_eq!(
        libraries.recorded_project(&at, &[]),
        Some("deflected-sultry-viability".to_string())
    );
}

/// A session whose run record proves neither a run open nor an end (its run lapsed while its
/// terminal may still run in the checkout) keeps its scratch worktree: the removal skips it and
/// names the liveness it could not prove.
#[test]
fn a_scratch_worktree_of_a_session_whose_run_lapsed_is_not_removed() {
    let root = fixtures::root();
    let home = root.root().join("home");
    let project = root.root().join("work/calm");
    fixtures::mkdirs(&project);
    fixtures::mkdirs(session_ports::session_dir(
        &home,
        "calm-otter",
        "amber-swift-owl",
    ));
    fixtures::put_mode(project.join("README.md"), "calm", 0o644);
    git(&project, &["init", "-q"]);
    git(&project, &["add", "README.md"]);
    git(&project, &["commit", "-q", "-m", "first"]);
    let checkout =
        isolation_ports::session_worktrees(&home, "calm-otter", "amber-swift-owl").join("dev");
    fixtures::mkdirs(checkout.parent().unwrap());
    git(
        &project,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "ctxloom/amber-swift-owl/dev",
            &checkout.display().to_string(),
        ],
    );
    use daemon_api::Scratches;
    let mut worktrees = scratches_over(&root, std::sync::Arc::new(Unproven)).worktrees(
        &project.display().to_string(),
        "calm-otter",
        &[("PATH".to_string(), path())],
    );
    let report = worktrees.worktrees(Some("amber-swift-owl"), true).unwrap();
    assert_eq!(report.skipped, 1, "{report:?}");
    assert_eq!(report.reaped, 0, "{report:?}");
    assert!(fixtures::exists(&checkout), "the checkout is still there");
}

/// A read of a home that has not been migrated is refused with the code that names the verb,
/// where it used to observe no home and answer from an empty library.
#[test]
fn a_reads_unmigrated_home_is_refused_not_observed_as_empty() {
    use library_station::Observers;
    let root = fixtures::root();
    let home = root.root().join("home").join(".ctxloom");
    fixtures::mkdirs(&home);
    fixtures::put_mode(home.join("config.yaml"), "schema_version: 9\n", 0o644);
    let gits = super::CallerGits {
        fs: fixtures::fs(),
        home: home.clone(),
        vcs: std::sync::Arc::new(worktree_git::GitLibraryVcs::new(
            fixtures::fs(),
            worktree_git::Git::on(
                fixtures::fs(),
                std::sync::Arc::new(process_env::EnvSnapshot::from_process()),
            ),
        )),
        scanner: std::sync::Arc::new(super::TreeScanner::new(fixtures::fs())),
    };
    let refused = gits.home_layout().expect_err("refused");
    assert_eq!(
        coded_diagnostic::Diagnostic::code(refused.as_ref()),
        "config-files-home-not-migrated"
    );
}
