//! What a box is given of the machine: by name, from the command's environment, and what ctxloom gives it, which wins; the home and the
//! companions' programs it has. Over fake runtimes and a real git of a temporary project.
#![allow(
    clippy::disallowed_methods,
    reason = "the tests plant links, files and directories as the box could, with the system's own calls, which the file-system seam would follow or refuse"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use container_app::{Containers, WayPorts, WaySettings};
use container_ports::fakes::{
    FakeAddresses, FakeOwners, FakeProject, FakeRecordedImages, FakeReleases, FakeRunFiles,
    FakeRuntimes,
};
use container_ports::{Proxies, Runtime};
use engine_ports::TurnCommand;
use file_system::{Fs, Perms};
use git_cli::{Invocation, Runner};
use os::Mode;
use process_env::EnvSnapshot;
use proxy_smokescreen::Smokescreen;
use test_dir::TestDir;
use tree_ports::{IgnoredRule, WorkerSite};

use super::super::launcher::BoxStart;
use super::OneOffBox;
use crate::container::test_world::host_second_box;

struct Rig {
    root: TestDir,
    start: OneOffBox,
    fake: Arc<container_ports::fakes::FakeRuntime>,
}

fn rig() -> Rig {
    let root = TestDir::new("one-off-box");
    let os = os::host();
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os, Path::new(os::host().flavor().top())).unwrap());
    let home = root.path().join("home");
    fs.create_dir_all(&home, Mode::DIR).unwrap();
    let process = EnvSnapshot::from_process();
    let vars: Vec<(std::ffi::OsString, std::ffi::OsString)> = vec![
        (
            "PATH".into(),
            process.var("PATH").unwrap_or_default().to_os_string(),
        ),
        ("HOME".into(), home.into_os_string()),
        ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
        ("GIT_CONFIG_SYSTEM".into(), "/dev/null".into()),
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
    ];
    let env = Arc::new(EnvSnapshot::from_parts(
        os::Flavor::Unix,
        Ok(root.path().to_path_buf()),
        root.path().to_path_buf(),
        vars,
    ));
    let git = Runner::new("git", Duration::from_secs(30), env);
    let project = root.path().join("proj");
    fs.create_dir_all(&project, Mode::DIR).unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.name", "Ada Lovelace"],
        vec!["config", "user.email", "ada@example.invalid"],
    ] {
        git.run(&Invocation::new(Some(&project), &args)).unwrap();
    }
    fs.write_atomic(&project.join("a"), b"a", Perms::Exact(Mode::FILE))
        .unwrap();
    let trees: Arc<dyn tree_ports::WorkerTrees + Send + Sync> =
        Arc::new(worker_tree::GitWorkerTrees::new(git.clone(), fs.clone()));
    let runtimes = Arc::new(FakeRuntimes::podman());
    let containers = Containers {
        runtimes: runtimes.clone(),
        owners: Arc::new(FakeOwners::default()),
        project: Arc::new(FakeProject {
            folder: project.clone(),
            devcontainer: None,
            trusted: true,
        }),
        addresses: Arc::new(FakeAddresses(vec![])),
        way: WayPorts {
            proxies: Proxies::new(vec![Arc::new(Smokescreen)], "smokescreen"),
            files: Arc::new(FakeRunFiles::default()),
            releases: Arc::new(FakeReleases::default()),
            images: Arc::new(FakeRecordedImages::default()),
            image_prefix: "p".to_owned(),
            base_tag: "b".to_owned(),
            settings: WaySettings::default(),
        },
    };
    let runtime = containers.runtimes.open(Runtime::Podman);
    let fake = runtimes.fake(Runtime::Podman);
    host_second_box(&fake, root.path().join("scratch"), Arc::default());
    let start = OneOffBox::new(
        Arc::new(containers),
        runtime,
        "sha256:image".to_owned(),
        (fs, trees, git),
        (
            WorkerSite {
                worker: "swift-otter".to_owned(),
                orchestrator_dir: project,
                trees_dir: root.path().join("trees"),
            },
            IgnoredRule::default(),
        ),
        root.path().join("agent-home"),
        vec![("taskloom".to_owned(), PathBuf::from("/opt/bin/taskloom"))],
    )
    .expect("a start");
    Rig { root, start, fake }
}

fn command() -> TurnCommand {
    let mut command = TurnCommand::new("claude");
    command.env = BTreeMap::from([
        (
            "CLAUDE_CODE_OAUTH_TOKEN".to_owned(),
            "token-by-name".to_owned(),
        ),
        ("HOME".to_owned(), "/agent/home".to_owned()),
        ("ROLE_VARIABLE".to_owned(), "from-the-role".to_owned()),
        ("PATH".to_owned(), "/host/bin".to_owned()),
        ("CTXLOOM_DOOR".to_owned(), "/host/door".to_owned()),
        ("HTTPS_PROXY".to_owned(), "http://outside:1".to_owned()),
        ("ANTHROPIC_API_KEY".to_owned(), "persons-key".to_owned()),
        ("TMPDIR".to_owned(), "/persons/tmp".to_owned()),
        ("NO_PROXY".to_owned(), "persons.internal".to_owned()),
        ("SAME_AS_THE_PERSONS".to_owned(), "same".to_owned()),
    ]);
    command
}

fn value<'a>(env: &'a [(String, String)], name: &str) -> Option<&'a str> {
    env.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

#[test]
fn the_box_is_lent_the_login_and_what_the_role_names_and_nothing_of_the_machine_s_own() {
    let mut rig = rig();
    rig.start.role_variables = vec!["ROLE_VARIABLE".to_owned(), "SAME_AS_THE_PERSONS".to_owned()];
    rig.start.login = vec!["CLAUDE_CODE_OAUTH_TOKEN".to_owned()];
    // What the adapter copied from the person's own environment, and what the role names that happens to be the same.
    let mut person: Vec<(String, String)> = [
        ("ANTHROPIC_API_KEY", "persons-key"),
        ("TMPDIR", "/persons/tmp"),
        ("NO_PROXY", "persons.internal"),
        ("SAME_AS_THE_PERSONS", "same"),
    ]
    .map(|(n, v)| (n.to_owned(), v.to_owned()))
    .into();
    person.push(("HOME".to_owned(), "/persons/home".to_owned()));
    rig.start.person_env = person;
    let env = rig.start.environment(&command(), "http://10.9.0.2:4750");
    assert_eq!(
        value(&env, "CLAUDE_CODE_OAUTH_TOKEN"),
        Some("token-by-name")
    );
    assert_eq!(value(&env, "ROLE_VARIABLE"), Some("from-the-role"));
    assert_eq!(value(&env, "HOME"), Some("/agent/home"));
    assert_eq!(value(&env, "SAME_AS_THE_PERSONS"), Some("same"));
    for copied in ["ANTHROPIC_API_KEY", "TMPDIR", "NO_PROXY"] {
        assert_eq!(value(&env, copied), None, "{copied} reached the box");
    }
    // The machine's path and ctxloom's door are not in it.
    assert_eq!(value(&env, "PATH"), None);
    assert_eq!(value(&env, "CTXLOOM_DOOR"), None);
    assert_eq!(
        value(&env, "GIT_CONFIG_COUNT"),
        None,
        "git inside is told nothing by variables"
    );
}

#[test]
fn what_ctxloom_gives_wins_over_the_same_name_and_is_there_once() {
    let rig = rig();
    let env = rig.start.environment(&command(), "http://10.9.0.2:4750");
    for name in ["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"] {
        assert_eq!(value(&env, name), Some("http://10.9.0.2:4750"), "{name}");
        assert_eq!(env.iter().filter(|(n, _)| n == name).count(), 1, "{name}");
    }
}

#[test]
fn commits_inside_are_made_with_the_name_and_the_e_mail_of_the_project() {
    let rig = rig();
    let env = rig.start.environment(&command(), "http://p:1");
    for who in ["GIT_AUTHOR", "GIT_COMMITTER"] {
        assert_eq!(value(&env, &format!("{who}_NAME")), Some("Ada Lovelace"));
        assert_eq!(
            value(&env, &format!("{who}_EMAIL")),
            Some("ada@example.invalid")
        );
    }
}

#[test]
fn the_home_is_writable_and_the_companions_programs_are_read_only_where_the_box_finds_them() {
    let rig = rig();
    let mounts = rig.start.more_mounts();
    let home = rig.root.path().join("agent-home");
    let of_home = mounts.iter().find(|m| m.inside == home).expect("a home");
    assert!(of_home.write);
    let program = mounts
        .iter()
        .find(|m| m.inside == Path::new("/usr/local/bin/taskloom"))
        .expect("a program");
    assert!(!program.write);
    assert_eq!(program.outside, PathBuf::from("/opt/bin/taskloom"));
}

#[test]
fn the_start_names_the_role_the_runtime_the_login_and_the_way_out_and_a_path_under_the_home_is_told_with_a_tilde(
) {
    let mut rig = rig();
    rig.start.role = "developer-container".to_owned();
    assert_eq!(
        rig.start.header(),
        "developer-container: podman, plan token, whole internet"
    );
    rig.start.user_home = Some(PathBuf::from("/home/ada"));
    assert_eq!(
        rig.start.told("kept: branch ctxloom/swift-otter in /home/ada/.ctxloom-next/trees/swift-otter, 1 commit"),
        "kept: branch ctxloom/swift-otter in ~/.ctxloom-next/trees/swift-otter, 1 commit"
    );
    assert_eq!(rig.start.told("in /elsewhere/x"), "in /elsewhere/x");
}

// A request that is broken off (Ctrl-C, a closed command) at each step of its start: what was made is ended, nothing is started after
// it, and no record or directory of the request stays.

struct BreaksAt {
    at: &'static str,
    the_box: std::sync::OnceLock<Arc<OneOffBox>>,
}

impl worker_ports::Moments for BreaksAt {
    fn reached(&self, moment: worker_ports::Moment) {
        if moment.name() == self.at {
            self.the_box.get().expect("the box").break_off();
        }
    }
}

/// The box over a project with a commit, whose start is broken off at the moment `at`, if one is named.
fn broken_at(at: Option<&'static str>) -> (TestDir, Arc<OneOffBox>) {
    let (root, start, _) = broken_at_with(at);
    (root, start)
}

/// The same, and the runtime that its boxes are made on.
fn broken_at_with(
    at: Option<&'static str>,
) -> (
    TestDir,
    Arc<OneOffBox>,
    Arc<container_ports::fakes::FakeRuntime>,
) {
    let Rig {
        root,
        mut start,
        fake,
    } = rig();
    let project = start.site.orchestrator_dir.clone();
    for args in [
        vec!["add", "a"],
        vec!["-c", "commit.gpgsign=false", "commit", "-q", "-m", "first"],
    ] {
        start
            .git
            .run(&Invocation::new(Some(&project), &args))
            .unwrap();
    }
    let breaker = at.map(|at| {
        Arc::new(BreaksAt {
            at,
            the_box: std::sync::OnceLock::new(),
        })
    });
    if let Some(breaker) = &breaker {
        start.moments = breaker.clone();
    }
    let start = Arc::new(start);
    if let Some(breaker) = &breaker {
        let _ = breaker.the_box.set(Arc::clone(&start));
    }
    (root, start, fake)
}

fn nothing_of_the_request_stays(root: &TestDir, start: &OneOffBox) {
    let trees = root.path().join("trees");
    let left: Vec<String> = std::fs::read_dir(&trees)
        .map(|d| {
            d.filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    assert!(left.is_empty(), "left in the trees' directory: {left:?}");
    let boxes = std::fs::read_dir(root.path().join("boxes"))
        .map(|d| d.filter_map(Result::ok).count())
        .unwrap_or(0);
    assert_eq!(boxes, 0, "a repository of the request stays");
    assert!(!start.home.exists(), "the home");
    let branches = start
        .git
        .run(&Invocation::new(
            Some(&start.site.orchestrator_dir),
            &["branch", "--list", "ctxloom/*"],
        ))
        .unwrap();
    assert!(
        String::from_utf8_lossy(&branches.stdout).trim().is_empty(),
        "a branch stays"
    );
}

#[test]
fn a_request_broken_off_before_its_start_starts_nothing() {
    let (root, start) = broken_at(None);
    start.break_off();
    let started = start.start(&command());
    assert!(started.is_err());
    assert_eq!(start.end(), Vec::<String>::new());
    nothing_of_the_request_stays(&root, &start);
}

#[test]
fn a_request_broken_off_once_its_tree_is_made_ends_the_tree_and_starts_no_way() {
    let (root, start) = broken_at(Some("box-tree-made"));
    let started = start.start(&command());
    assert!(started.is_err(), "the start goes on past the break");
    // Judged by the end only after the start has left its step, and found: it is the tree that was made.
    assert_eq!(start.end(), Vec::<String>::new());
    nothing_of_the_request_stays(&root, &start);
    // A second end (the second Ctrl-C) finds nothing and does no harm.
    assert_eq!(start.end(), Vec::<String>::new());
    nothing_of_the_request_stays(&root, &start);
}

#[test]
fn the_end_of_a_request_waits_for_a_step_of_its_start_and_judges_the_tree_only_after() {
    let (root, start) = broken_at(None);
    start.begin().expect("a start begins");
    let ender = {
        let start = Arc::clone(&start);
        std::thread::spawn(move || start.end())
    };
    // The end breaks the request off first, which is the event that the test waits for, and then cannot go on while a step of the
    // start is under way: only `settle` lets it.
    {
        let state = start.state();
        let (state, waited) = start
            .shared
            .changed
            .wait_timeout_while(state, std::time::Duration::from_secs(60), |s| !s.broken)
            .unwrap();
        assert!(
            !waited.timed_out() && state.broken,
            "the end did not break the request off"
        );
    }
    assert!(!ender.is_finished(), "the end did not wait for the start");
    start.settle();
    ender.join().unwrap();
    nothing_of_the_request_stays(&root, &start);
}

#[test]
fn a_runtime_that_cannot_say_whether_the_box_runs_keeps_the_tree_and_the_record_for_the_next_start()
{
    let Rig { root, start, fake } = rig();
    let project = start.site.orchestrator_dir.clone();
    for args in [
        vec!["add", "a"],
        vec!["-c", "commit.gpgsign=false", "commit", "-q", "-m", "first"],
    ] {
        start
            .git
            .run(&Invocation::new(Some(&project), &args))
            .unwrap();
    }
    // The way out cannot be made here (no proxy program): the tree and the home are there all the same.
    let _ = start.start(&command());
    fake.state().cannot_say = Some("Error: cannot connect to Podman socket".to_owned());
    let lines = start.end();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("could not be shown to be gone")),
        "{lines:?}"
    );
    let trees = std::fs::read_dir(root.path().join("trees"))
        .map(|d| d.count())
        .unwrap_or(0);
    assert!(trees > 0, "the tree and the record stay");
    // A box that is not shown to be gone is not read: nothing is brought in, and its repository stays for the next start.
    assert!(fake.state().streams.is_empty(), "no second box was made");
    let boxes = std::fs::read_dir(root.path().join("boxes"))
        .map(|d| d.count())
        .unwrap_or(0);
    assert_eq!(boxes, 1, "its repository stays");
}

/// A commit inside the box, into its own repository.
fn commit_inside(start: &OneOffBox, name: &str) {
    let state = start.state();
    let tree = state.tree.as_ref().expect("a tree");
    std::fs::write(tree.work_dir().join(name), name).unwrap();
    let extra: Vec<(std::ffi::OsString, std::ffi::OsString)> = vec![
        ("GIT_DIR".into(), tree.repository().path().into_os_string()),
        ("GIT_WORK_TREE".into(), tree.folder().as_os_str().to_owned()),
    ];
    for args in [
        vec!["add", name],
        vec!["-c", "commit.gpgsign=false", "commit", "-q", "-m", name],
    ] {
        start
            .git
            .run(&Invocation {
                extra_env: &extra,
                ..Invocation::new(Some(tree.work_dir()), &args)
            })
            .unwrap();
    }
}

/// The end shows the box gone, then brings in what it committed, then judges the tree; the repository and the ref of ours go.
#[test]
fn the_end_brings_in_what_the_box_committed_before_it_judges_the_tree_and_the_repository_goes() {
    let (root, start) = broken_at(None);
    let _ = start.start(&command());
    commit_inside(&start, "b.txt");
    let lines = start.end();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("kept: branch ctxloom/") && l.contains("1 commit")),
        "{lines:?}"
    );
    let branch = start
        .git
        .run(&Invocation::new(
            Some(&start.site.orchestrator_dir),
            &["branch", "--list", "ctxloom/*", "--format=%(refname:short)"],
        ))
        .unwrap();
    let branch = String::from_utf8_lossy(&branch.stdout).trim().to_owned();
    let shown = start
        .git
        .run(&Invocation::new(
            Some(&start.site.orchestrator_dir),
            &["show", &format!("{branch}:b.txt")],
        ))
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&shown.stdout), "b.txt");
    let boxes = std::fs::read_dir(root.path().join("boxes"))
        .map(|d| d.count())
        .unwrap_or(0);
    assert_eq!(boxes, 0, "the repository goes");
    let refs = start
        .git
        .run(&Invocation::new(
            Some(&start.site.orchestrator_dir),
            &["for-each-ref", "refs/ctxloom/"],
        ))
        .unwrap();
    assert!(refs.stdout.is_empty());
}

/// A bring-in that fails at the end says so with the place of the repository and why, keeps the tree and the repository, and the
/// command goes on to its end: the lines are all that it says.
#[test]
fn a_bring_in_that_fails_at_the_end_keeps_the_repository_and_the_tree_and_names_them() {
    let (root, start, fake) = broken_at_with(None);
    let _ = start.start(&command());
    commit_inside(&start, "b.txt");
    let repository = start
        .state()
        .tree
        .as_ref()
        .unwrap()
        .repository()
        .path()
        .display()
        .to_string();
    fake.state().on_stream = Some(Box::new(|_, _| {
        Err(container_ports::RuntimeError::Refused {
            runtime: "podman".to_owned(),
            asked: "make a box".to_owned(),
            last: "Error: no such image".to_owned(),
        })
    }));
    let lines = start.end();
    assert!(
        lines.iter().any(|l| l.contains(&repository)
            && l.contains("no such image")
            && l.contains("kept: branch ctxloom/")),
        "{lines:?}"
    );
    assert!(std::path::Path::new(&repository).exists());
    assert!(
        std::fs::read_dir(root.path().join("trees"))
            .unwrap()
            .count()
            > 0
    );
}

#[test]
fn a_tree_that_could_not_be_made_whole_is_taken_back_with_its_branch_by_the_end_of_the_request() {
    let (root, start) = broken_at(None);
    let project = start.site.orchestrator_dir.clone();
    // A link where the project's own directory is expected: the tree is made, and cannot be protected.
    std::os::unix::fs::symlink("/tmp", project.join(".ctxloom")).unwrap();
    for args in [vec!["add", ".ctxloom"], vec!["commit", "-q", "-m", "link"]] {
        start
            .git
            .run(&Invocation::new(Some(&project), &args))
            .unwrap();
    }
    let started = start.start(&command());
    assert!(
        started.is_err(),
        "a tree that cannot be protected starts nothing"
    );
    let trees = root.path().join("trees");
    assert!(
        std::fs::read_dir(&trees).unwrap().count() > 0,
        "the tree and the record are there until the end: {started:?}",
        started = started.as_ref().err()
    );
    start.end();
    nothing_of_the_request_stays(&root, &start);
}

#[test]
fn a_record_of_the_intent_is_there_before_the_tree_is() {
    let (root, start) = broken_at(None);
    let project = start.site.orchestrator_dir.clone();
    std::os::unix::fs::symlink("/tmp", project.join(".ctxloom")).unwrap();
    for args in [vec!["add", ".ctxloom"], vec!["commit", "-q", "-m", "link"]] {
        start
            .git
            .run(&Invocation::new(Some(&project), &args))
            .unwrap();
    }
    let _ = start.start(&command());
    let record = std::fs::read_dir(root.path().join("trees"))
        .unwrap()
        .filter_map(Result::ok)
        .find(|e| e.file_name().to_string_lossy().ends_with(".request"))
        .expect("the record of the request");
    let text = std::fs::read_to_string(record.path()).unwrap();
    assert!(text.contains("\"intent\""), "{text}");
    start.end();
}

#[test]
fn the_persons_plugins_folder_is_mounted_read_only_at_the_same_path() {
    let mut rig = rig();
    let plugins = rig.root.path().join("persons-claude/plugins");
    std::fs::create_dir_all(&plugins).unwrap();
    rig.start.plugins = Some(plugins.clone());
    let mounts = rig.start.plugin_mounts();
    assert_eq!(mounts.len(), 1);
    assert_eq!(mounts[0].outside, plugins);
    assert_eq!(mounts[0].inside, plugins);
    assert!(!mounts[0].write);
    // A folder that is not there mounts nothing; no folder, nothing.
    rig.start.plugins = Some("/no/such/plugins".into());
    assert!(rig.start.plugin_mounts().is_empty());
    rig.start.plugins = None;
    assert!(rig.start.plugin_mounts().is_empty());
}

fn acme(
    by: crate::companions::By,
    variables: &[(&str, &str)],
) -> crate::container::asks::CompanionAsk {
    crate::container::asks::CompanionAsk {
        name: "acme".to_owned(),
        by,
        directories: Vec::new(),
        variables: variables
            .iter()
            .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
            .collect(),
    }
}

#[test]
fn the_variables_that_a_companion_names_are_in_the_box_and_one_that_is_set_already_is_named_and_not_replaced(
) {
    use crate::companions::By;
    let mut rig = rig();
    rig.start.asks = vec![
        acme(
            By::Person,
            &[
                ("ACME_PROJECT", "beta"),
                ("HTTPS_PROXY", "http://elsewhere:9"),
            ],
        ),
        // What only the project registers gets no variable either, as it gets no directory: the names are said, never a value.
        acme(
            By::Project,
            &[("ACME_PROJECT", "gamma"), ("ACME_MORE", "more")],
        ),
    ];
    let (env, not_set) = rig
        .start
        .environment_and_notes(&command(), "http://10.9.0.2:4750");
    assert_eq!(value(&env, "ACME_PROJECT"), Some("beta"));
    assert_eq!(value(&env, "ACME_MORE"), None);
    assert_eq!(value(&env, "HTTPS_PROXY"), Some("http://10.9.0.2:4750"));
    assert_eq!(not_set.len(), 4, "{not_set:?}");
    assert!(not_set
        .iter()
        .all(|l| !l.contains("elsewhere") && !l.contains("gamma")));
    // A variable that is set is said by its name; one that ctxloom has set already is not replaced.
    assert_eq!(not_set[0], "set: ACME_PROJECT for acme");
    assert!(not_set[1].contains("HTTPS_PROXY") && not_set[1].contains("set already"));
    for (line, name) in [(&not_set[2], "ACME_PROJECT"), (&not_set[3], "ACME_MORE")] {
        assert!(
            line.contains(name)
                && line.contains("only the project registers acme")
                && line.contains("your own settings"),
            "{line}"
        );
    }
}

#[test]
fn the_directories_of_a_companion_are_judged_against_the_tree_and_the_home_of_the_box() {
    use crate::companions::By;
    use crate::container::asks::{Asked, CompanionAsk};
    let mut rig = rig();
    let home = rig.start.home.clone();
    std::fs::create_dir_all(&home).unwrap();
    let dir = rig.root.path().join("companion-data");
    std::fs::create_dir_all(&dir).unwrap();
    rig.start.own_directories = vec![rig.root.path().join("ctxloom-own")];
    // The rig lies in the machine's temporary directory, which the box has its own of.
    rig.start.temporary = vec![rig.root.path().join("not-a-place")];
    rig.start.asks = vec![CompanionAsk {
        name: "acme".to_owned(),
        by: By::Person,
        directories: [&dir, &home]
            .iter()
            .map(|p| Asked {
                path: p.display().to_string(),
                writable: true,
            })
            .collect(),
        variables: Vec::new(),
    }];
    let given = rig.start.judge_asks(&[]);
    assert_eq!(given.mounts.len(), 1, "{:?}", given.not_mounted);
    assert_eq!(given.mounts[0].inside, dir);
    // The agent's own home is what the box is made of: a directory that is it is refused, and named.
    assert_eq!(given.not_mounted.len(), 1);
    assert!(given.not_mounted[0].contains("refused"));
}

#[test]
fn the_persons_own_checkout_and_the_worktrees_of_its_version_control_are_never_given_writable() {
    use crate::companions::By;
    use crate::container::asks::{Asked, CompanionAsk};
    let mut rig = rig();
    rig.start.temporary = vec![rig.root.path().join("not-a-place")];
    let project = rig.start.site.orchestrator_dir.clone();
    for args in [
        vec!["add", "a"],
        vec!["-c", "commit.gpgsign=false", "commit", "-q", "-m", "first"],
    ] {
        rig.start
            .git
            .run(&Invocation::new(Some(&project), &args))
            .unwrap();
    }
    let other = rig.root.path().join("other-worktree");
    rig.start
        .git
        .run(&Invocation::new(
            Some(&project),
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "other",
                other.to_str().unwrap(),
            ],
        ))
        .unwrap();
    // What the person's checkout holds that the box's own copy does not: her settings, her assistants' files, a worktree of her own.
    let asked: Vec<PathBuf> = [".ctxloom", ".claude"]
        .iter()
        .map(|n| {
            let p = project.join(n);
            std::fs::create_dir_all(&p).unwrap();
            p
        })
        .chain([
            project.clone(),
            other.clone(),
            rig.root.path().to_path_buf(),
        ])
        .collect();
    rig.start.asks = vec![CompanionAsk {
        name: "acme".to_owned(),
        by: By::Person,
        directories: asked
            .iter()
            .map(|p| Asked {
                path: p.display().to_string(),
                writable: true,
            })
            .collect(),
        variables: Vec::new(),
    }];
    let given = rig.start.judge_asks(&[]);
    assert!(given.mounts.is_empty(), "{:?}", given.mounts);
    assert_eq!(
        given.not_mounted.len(),
        asked.len(),
        "{:?}",
        given.not_mounted
    );
}

#[test]
fn the_start_says_of_each_companion_and_directory_what_became_of_it_and_a_program_that_was_not_found_is_named(
) {
    use crate::container::asks::{Given, Listed};
    let mut rig = rig();
    rig.start.programs_missing = vec!["gone".to_owned()];
    rig.start.ask_notes = vec![
        "the guidance of the companion slow is missing: its program did not end in time".to_owned(),
    ];
    rig.start.companions = vec![(
        "ctxloom-companion-acme".to_owned(),
        PathBuf::from("/opt/acme"),
    )];
    let given = Given {
        mounts: Vec::new(),
        listed: vec![Listed {
            companion: "acme".to_owned(),
            path: PathBuf::from("/data/a"),
            real: PathBuf::from("/data/a"),
            writable: false,
        }],
        not_mounted: vec!["not mounted: /x for acme, because it does not exist".to_owned()],
    };
    assert_eq!(
        rig.start.mounted_lines(&given),
        [
            "mounted: acme; for acme /data/a (read-only)",
            "not mounted: the program of gone was not found, so the agent has none of it",
            "the guidance of the companion slow is missing: its program did not end in time",
            "not mounted: /x for acme, because it does not exist",
        ]
    );
}

#[test]
fn a_box_that_the_kill_could_not_end_is_removed_by_force_and_is_gone_when_it_no_longer_runs() {
    let rig = rig();
    let name = rig.start.box_name();
    {
        let mut state = rig.fake.state();
        state.running_after_failed_start.insert(name.clone());
        state.refuse_kill = Some("conmon exited prematurely".to_owned());
    }
    assert_eq!(rig.start.box_is_gone(), Ok(()));
    let state = rig.fake.state();
    assert!(state.killed.contains(&name));
    assert!(state.removed.iter().any(|r| r.name == name));
}

#[test]
fn a_box_that_neither_the_kill_nor_the_removal_ends_is_not_said_to_be_gone() {
    let rig = rig();
    let name = rig.start.box_name();
    // The runtime says that it runs and takes no end (its own word of why is the fake's `cannot_say`, for a look that fails).
    {
        let mut state = rig.fake.state();
        state.running_after_failed_start.insert(name.clone());
        state.refuse_kill = Some("no".to_owned());
        state.cannot_say = Some("socket out of reach".to_owned());
    }
    assert!(rig.start.box_is_gone().is_err());
}

#[test]
fn a_way_that_could_not_be_taken_away_is_kept_and_taken_again_until_it_is_gone() {
    let cell = std::sync::Mutex::new(Some(7u8));
    let mut tries = 0;
    let mut end = |way: &u8| {
        tries += 1;
        assert_eq!(*way, 7);
        if tries < 3 {
            Err("not yet")
        } else {
            Ok(())
        }
    };
    assert_eq!(super::keep_until_gone(&cell, &mut end), Err("not yet"));
    assert!(cell.lock().unwrap().is_some());
    assert_eq!(super::keep_until_gone(&cell, &mut end), Err("not yet"));
    assert_eq!(super::keep_until_gone(&cell, &mut end), Ok(()));
    assert!(cell.lock().unwrap().is_none());
    assert_eq!(super::keep_until_gone(&cell, &mut end), Ok(()));
    assert_eq!(tries, 3, "a way that is gone is not ended again");
}
