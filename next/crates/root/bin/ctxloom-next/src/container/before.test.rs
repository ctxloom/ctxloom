//! ISO-WALL-003 for the command: what a one-off request in a container finds missing is said together, before a daemon is asked.

#![allow(
    clippy::disallowed_methods,
    reason = "a test writes a library and a data directory to its own directory"
)]

use std::path::Path;
use std::sync::Arc;

use container_app::{Containers, WayPorts, WaySettings};
use container_ports::fakes::{
    FakeAddresses, FakeOwners, FakeProject, FakeRecordedImages, FakeRecords, FakeReleases,
    FakeRunFiles, FakeRuntimes,
};
use container_ports::Proxies;
use file_system::Fs;
use process_env::EnvSnapshot;
use proxy_smokescreen::Smokescreen;
use test_dir::TestDir;

use super::*;

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    std::fs::write(path, text).expect("a file");
}

/// A project with the role `boxed`, which runs in a container, and the role `plain`, which runs on the host.
fn project(root: &Path) -> std::path::PathBuf {
    let project = root.join("project");
    let app = project.join(".ctxloom");
    let bundle = app.join("content/bundles/v2/project");
    let role = |runtime: &str| {
        format!("    engine: claude-code\n    profiles: [writing]\n    runtime: {runtime}\n    engines:\n      claude-code:\n        model: haiku\n        permissions:\n          defaultMode: acceptEdits\n")
    };
    put(
        &app.join("config.yaml"),
        &format!(
            "schema_version: 10\nagents:\n  boxed:\n{}  plain:\n{}",
            role("\n      use: container-rootless"),
            role("host")
        ),
    );
    put(
        &bundle.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(
        &bundle.join("profiles/writing.yaml"),
        "bundles: [project]\n",
    );
    put(&bundle.join("fragments/tone.md"), "TONE\n");
    project
}

fn containers(runtimes: FakeRuntimes) -> Containers {
    Containers {
        runtimes: Arc::new(runtimes),
        owners: Arc::new(FakeOwners::default()),
        project: Arc::new(FakeProject {
            folder: "/work".into(),
            devcontainer: None,
            trusted: true,
        }),
        addresses: Arc::new(FakeAddresses(vec![])),
        way: WayPorts {
            proxies: Proxies::new(vec![Arc::new(Smokescreen)], "smokescreen"),
            files: Arc::new(FakeRunFiles::default()),
            releases: Arc::new(FakeReleases::default()),
            records: Arc::new(FakeRecords::default()),
            images: Arc::new(FakeRecordedImages::default()),
            settings: WaySettings::default(),
            image_prefix: "ctxloom-next-test-proxy".into(),
            base_tag: container_app::OWN_BASE_TAG.into(),
        },
    }
}

fn lacks(dir: &Path, role: &str, runtimes: FakeRuntimes, token: bool) -> Vec<String> {
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("fs"));
    let env = EnvSnapshot::of([("HOME", "/nonexistent")]);
    let project = project(dir);
    std::fs::create_dir_all(dir.join("data")).unwrap();
    lacks_of(
        role,
        &project,
        (&fs, &dir.join("data"), &env),
        &containers(runtimes),
        token,
    )
    .lines
}

/// What is missing for the person's own role `mine`, which runs in a container and names `EDITION` (read from `OUTSIDE_EDITION`), when
/// the command's environment is `vars`. The person's own library is not held back by trust, as a project's `env` is.
fn lacks_for_env(dir: &Path, vars: &[(&str, &str)]) -> Vec<String> {
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("fs"));
    let home = dir.join("home");
    let home_text = home.display().to_string();
    let env = EnvSnapshot::of(vars.iter().copied().chain([("HOME", home_text.as_str())]));
    let project = project(dir);
    put(
        &home.join(".ctxloom/library/config.yaml"),
        "schema_version: 10\nagents:\n  mine:\n    engine: claude-code\n    profiles: [writing]\n    runtime:\n      use: container-rootless\n    env:\n      EDITION: ${env:OUTSIDE_EDITION}\n    engines:\n      claude-code:\n        model: haiku\n        permissions:\n          defaultMode: acceptEdits\n",
    );
    std::fs::create_dir_all(dir.join("data")).unwrap();
    lacks_of(
        "mine",
        &project,
        (&fs, &dir.join("data"), &env),
        &containers(FakeRuntimes::podman()),
        true,
    )
    .lines
}

#[test]
fn a_name_of_the_role_that_cannot_be_filled_is_said_before_the_start_with_the_others_that_are_missing(
) {
    let dir = TestDir::new("before-env");
    // Nothing is set: the image and the proxy's program are missing, and so is the name, said together.
    let lacking = lacks_for_env(dir.path(), &[]);
    let said = lacking.join("\n");
    assert!(
        said.contains("EDITION") && said.contains("OUTSIDE_EDITION"),
        "{said}"
    );
    assert!(lacking.len() > 1, "{said}");
    // Set in the command's environment: it is not missing, and its value is said nowhere.
    let dir = TestDir::new("before-env-set");
    let said = lacks_for_env(dir.path(), &[("OUTSIDE_EDITION", "test-blue")]).join("\n");
    assert!(
        !said.contains("EDITION") && !said.contains("test-blue"),
        "{said}"
    );
}

/// An answer that is given, and the question that was put.
struct Answers(bool, Vec<String>);

impl Offer for Answers {
    fn ask(&mut self, question: &str) -> bool {
        self.1.push(question.to_owned());
        self.0
    }
}

/// `settle` over fake runtimes: how it ended, the questions put, and the calls that the runtime was given.
fn settled(
    dir: &Path,
    token: bool,
    offer: Option<bool>,
) -> (Result<(), String>, Vec<String>, Vec<String>) {
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("fs"));
    let env = EnvSnapshot::of([("HOME", "/nonexistent")]);
    let project = project(dir);
    std::fs::create_dir_all(dir.join("data")).unwrap();
    let runtimes = FakeRuntimes::podman();
    let podman = runtimes.fake(container_ports::Runtime::Podman);
    let containers = containers(runtimes);
    let mut answers = Answers(offer.unwrap_or(false), Vec::new());
    let ended = settle(
        "boxed",
        &project,
        (&fs, &dir.join("data"), &env),
        &containers,
        token,
        offer.map(|_| &mut answers as &mut dyn Offer),
    )
    .map_err(|failure| say(&*failure));
    let calls = podman.state().calls.clone();
    (ended, answers.1, calls)
}

#[test]
fn what_a_container_needs_and_is_missing_is_named_all_at_once() {
    let dir = TestDir::new("before-all");
    let said = lacks(dir.path(), "boxed", FakeRuntimes::podman(), false);
    assert_eq!(said.len(), 3, "{said:?}");
    assert!(
        said[0].contains("claude-code") && said[0].contains("container build"),
        "{said:?}"
    );
    assert!(said[1].contains("smokescreen"), "{said:?}");
    assert!(said[2].contains("CLAUDE_CODE_OAUTH_TOKEN"), "{said:?}");
}

#[test]
fn a_role_on_the_host_or_one_that_is_not_there_is_not_this_checks_to_judge() {
    let dir = TestDir::new("before-host");
    assert!(lacks(dir.path(), "plain", FakeRuntimes::podman(), false).is_empty());
    assert!(lacks(dir.path(), "nobody", FakeRuntimes::podman(), false).is_empty());
}

#[test]
fn the_token_is_looked_for_by_the_name_the_program_gives_and_never_its_value() {
    let dir = TestDir::new("before-token");
    let said = lacks(dir.path(), "boxed", FakeRuntimes::podman(), true);
    assert_eq!(said.len(), 2, "no token is missing: {said:?}");
}

#[test]
fn at_a_terminal_the_build_is_offered_with_what_it_fetches_and_how_and_a_yes_builds_it() {
    let dir = TestDir::new("before-offer-yes");
    let (ended, asked, calls) = settled(dir.path(), true, Some(true));
    assert_eq!(ended, Ok(()), "{asked:?}");
    let [question] = &asked[..] else {
        panic!("{asked:?}")
    };
    assert!(
        question.contains("smokescreen") && question.contains("https://"),
        "{question}"
    );
    assert!(
        question.contains("sha") || question.contains("checksum"),
        "{question}"
    );
    assert!(
        question.contains("debian") && question.contains("claude-code"),
        "{question}"
    );
    assert!(question.ends_with("[y/N] "), "{question}");
    assert!(calls.iter().any(|c| c == "build"), "{calls:?}");
}

#[test]
fn a_no_and_an_unanswered_offer_build_nothing_and_say_all_that_is_missing() {
    let dir = TestDir::new("before-offer-no");
    let (ended, asked, calls) = settled(dir.path(), true, Some(false));
    assert_eq!(asked.len(), 1);
    let said = ended.expect_err("refused");
    assert!(
        said.contains("smokescreen") && said.contains("container build"),
        "{said}"
    );
    assert!(calls.is_empty(), "{calls:?}");
}

#[test]
fn without_a_terminal_there_is_no_offer_and_nothing_is_built() {
    let dir = TestDir::new("before-offer-none");
    let (ended, asked, calls) = settled(dir.path(), true, None);
    assert!(asked.is_empty());
    assert!(ended.is_err());
    assert!(calls.is_empty(), "{calls:?}");
}

#[test]
fn a_build_is_not_offered_where_something_else_is_missing_too() {
    let dir = TestDir::new("before-offer-token");
    let (ended, asked, calls) = settled(dir.path(), false, Some(true));
    assert!(asked.is_empty(), "no build makes a token: {asked:?}");
    assert!(ended
        .expect_err("refused")
        .contains("CLAUDE_CODE_OAUTH_TOKEN"));
    assert!(calls.is_empty(), "{calls:?}");
}
