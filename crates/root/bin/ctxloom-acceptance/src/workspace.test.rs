//! The workspace's own invariants: the lock holds one of each angzarr crate,
//! and no commit position is anywhere in the sources.

use crate::tests::files;
use std::path::Path;

/// Crates a lock must hold exactly once, whatever pulls them in: taskloom's
/// `tasks-lib` brings its own graph, so the pins must agree. angzarr's, then
/// rust-support's: a second source of a crate is a second type, and two
/// `Diagnostic` traits do not compose.
const ONE_OF_EACH: [&str; 13] = [
    "angzarr-proto",
    "angzarr-ports",
    "angzarr-embedded",
    "sqlite-store-opener",
    "coded-diagnostic",
    "presentation",
    "os",
    "file-system",
    "file-lock",
    "duration-text",
    "cli-support",
    "process-env",
    "exit-code",
];

/// The repositories whose every crate in the lock is at ONE commit.
const ONE_REV_REPOSITORIES: [&str; 2] = [
    "github.com/angzarr-io/angzarr",
    "github.com/benjaminabbitt/rust-support",
];

/// The lock holds each shared angzarr and rust-support crate exactly once; a second copy is a second type, and two `Diagnostic` traits do not compose.
#[test]
fn test_the_lock_holds_one_of_each_angzarr_crate() {
    let lock = include_str!("../../../../../Cargo.lock");
    let mut wrong = Vec::new();
    for name in ONE_OF_EACH {
        let held = lock
            .lines()
            .filter(|line| *line == format!("name = \"{name}\""))
            .count();
        if held != 1 {
            wrong.push(format!("{name}: {held} in the lock"));
        }
    }
    assert!(wrong.is_empty(), "one of each is required: {wrong:?}");
}

/// angzarr's embedded runner is not a dependency: `Refusal` and `Unrun` are taskloom's
/// `kernel-runner`'s.
#[test]
fn test_the_lock_holds_no_angzarr_embedded_runner() {
    let lock = include_str!("../../../../../Cargo.lock");
    assert!(
        !lock.contains("name = \"angzarr-embedded-runner\""),
        "taskloom's kernel-runner holds the refusal and the unrun reason"
    );
}

/// Every package of the lock that comes from git, by name, each with the
/// source it comes from.
fn git_packages(lock: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for block in lock.split("\n\n") {
        let field = |key: &str| {
            block
                .lines()
                .find_map(|l| l.strip_prefix(key)?.strip_prefix(" = \""))
                .and_then(|v| v.strip_suffix('"'))
        };
        if let (Some(name), Some(source)) = (field("name"), field("source")) {
            if source.starts_with("git+") {
                found.push((name.to_string(), source.to_string()));
            }
        }
    }
    found
}

/// What a lock check came to: skipped while `cargo local-pins` patches the
/// build (a path package has no `source` line, so the lock shows no git
/// crates), or run, with its verdict.
#[derive(Debug, PartialEq)]
enum Outcome {
    Skipped(&'static str),
    Checked(Result<(), String>),
}

/// Runs `check`, unless `pins` (the `.cargo/local-pins.toml`, if there is one)
/// holds a `[patch` table. No file, or one without a patch table, runs it
/// unchanged.
fn judge(pins: Option<&str>, check: impl FnOnce() -> Result<(), String>) -> Outcome {
    if pins.is_some_and(|p| p.lines().any(|l| l.trim_start().starts_with("[patch"))) {
        return Outcome::Skipped(
            "a `cargo local-pins` patch is active (`cargo local-pins clear` lifts it)",
        );
    }
    Outcome::Checked(check())
}

fn local_pins() -> Option<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../.cargo/local-pins.toml");
    files::fs().read_to_string(&path).ok()
}

fn settle(name: &str, outcome: Outcome) {
    match outcome {
        Outcome::Skipped(why) => eprintln!("SKIP {name}: {why}"),
        Outcome::Checked(verdict) => verdict.unwrap(),
    }
}

fn check_every_git_crate_once(lock: &str) -> Result<(), String> {
    let packages = git_packages(lock);
    if packages.len() <= 20 {
        return Err(format!("the lock holds git crates: {}", packages.len()));
    }
    let mut names: Vec<&str> = packages.iter().map(|(n, _)| n.as_str()).collect();
    names.sort_unstable();
    let mut twice: Vec<&str> = names
        .windows(2)
        .filter(|w| w[0] == w[1])
        .map(|w| w[0])
        .collect();
    twice.dedup();
    if twice.is_empty() {
        Ok(())
    } else {
        Err(format!("git crates held more than once: {twice:?}"))
    }
}

fn check_one_repository_each(lock: &str) -> Result<(), String> {
    let packages = git_packages(lock);
    for name in ONE_OF_EACH {
        let sources: Vec<&str> = packages
            .iter()
            .filter(|(n, _)| n == name)
            .map(|(_, s)| s.as_str())
            .collect();
        if sources.len() != 1 {
            return Err(format!("{name}: {sources:?}"));
        }
        if !(sources[0].contains("github.com/angzarr-io/")
            || sources[0].contains("github.com/benjaminabbitt/rust-support"))
        {
            return Err(format!("{name}: {}", sources[0]));
        }
    }
    Ok(())
}

/// The commits `repository`'s crates are locked at (a source reads
/// `git+<url>?rev=<pin>#<commit>`), without duplicates.
fn commits_of(lock: &str, repository: &str) -> Vec<String> {
    let mut commits: Vec<String> = git_packages(lock)
        .into_iter()
        // The repository's own url, ended by its query: `angzarr` is not
        // `angzarr-project`.
        .filter(|(_, source)| source.contains(&format!("{repository}?")))
        .filter_map(|(_, source)| source.rsplit_once('#').map(|(_, c)| c.to_string()))
        .collect();
    commits.sort_unstable();
    commits.dedup();
    commits
}

fn check_one_rev_per_repository(lock: &str) -> Result<(), String> {
    for repository in ONE_REV_REPOSITORIES {
        let commits = commits_of(lock, repository);
        if commits.len() != 1 {
            return Err(format!("{repository}: locked at {commits:?}"));
        }
    }
    Ok(())
}

/// Every crate from angzarr, and every crate from rust-support, is locked at one commit of its repository (skipped while a local-pins patch is active).
#[test]
fn test_every_crate_of_one_repository_is_locked_at_one_commit() {
    let lock = include_str!("../../../../../Cargo.lock");
    let name = "test_every_crate_of_one_repository_is_locked_at_one_commit";
    settle(
        name,
        judge(local_pins().as_deref(), || {
            check_one_rev_per_repository(lock)
        }),
    );
}

/// A repository whose crates are locked at two commits fails the one-commit check, naming it.
#[test]
fn test_a_repository_locked_at_two_commits_is_refused() {
    let lock = "[[package]]\nname = \"a\"\nsource = \"git+https://github.com/benjaminabbitt/rust-support?rev=1#1\"\n\n\
[[package]]\nname = \"b\"\nsource = \"git+https://github.com/benjaminabbitt/rust-support?rev=2#2\"\n\n\
[[package]]\nname = \"c\"\nsource = \"git+https://github.com/angzarr-io/angzarr?rev=3#3\"\n";
    let refused = check_one_rev_per_repository(lock).unwrap_err();
    assert!(refused.contains("rust-support"), "{refused}");
}

/// A repository whose name another's begins with (angzarr, angzarr-project) is
/// its own: its crates are locked at the commit its own pin names.
#[test]
fn test_a_repository_named_by_a_prefix_of_another_is_judged_apart() {
    let lock = "[[package]]\nname = \"a\"\nsource = \"git+https://github.com/angzarr-io/angzarr?rev=1#1\"\n\n\
[[package]]\nname = \"p\"\nsource = \"git+https://github.com/angzarr-io/angzarr-project?rev=2#2\"\n\n\
[[package]]\nname = \"r\"\nsource = \"git+https://github.com/benjaminabbitt/rust-support?rev=3#3\"\n";
    assert_eq!(check_one_rev_per_repository(lock), Ok(()));
}

/// No git-sourced crate is in the lock twice (skipped while a local-pins patch is active).
#[test]
fn test_every_git_pinned_crate_is_in_the_lock_once() {
    let lock = include_str!("../../../../../Cargo.lock");
    let name = "test_every_git_pinned_crate_is_in_the_lock_once";
    settle(
        name,
        judge(local_pins().as_deref(), || check_every_git_crate_once(lock)),
    );
}

/// Each one-of-each crate comes from exactly one git source, and that source is angzarr or rust-support (skipped while a local-pins patch is active).
#[test]
fn test_the_git_pins_of_the_one_of_each_crates_are_the_pins_of_one_repository_each() {
    let lock = include_str!("../../../../../Cargo.lock");
    let name = "test_the_git_pins_of_the_one_of_each_crates_are_the_pins_of_one_repository_each";
    settle(
        name,
        judge(local_pins().as_deref(), || check_one_repository_each(lock)),
    );
}

/// A lock as a local-pins patch leaves it: path packages, no `source` lines.
const PATCHED_LOCK: &str = "[[package]]\nname = \"angzarr-embedded\"\nversion = \"0.1.0\"\n";

/// The first line `cargo local-pins` writes into `.cargo/local-pins.toml`.
const LOCAL_PINS_HEADER: &str = "# Generated by local-pins. Machine-local paths: do not commit.";

/// With no local-pins file the lock checks run and fail on a patched lock, so the skip cannot hide a real failure.
#[test]
fn test_without_a_local_pins_file_the_lock_checks_still_assert() {
    for check in [check_every_git_crate_once, check_one_repository_each] {
        let outcome = judge(None, || check(PATCHED_LOCK));
        assert!(
            matches!(outcome, Outcome::Checked(Err(_))),
            "no local-pins file must still assert: {outcome:?}"
        );
    }
}

/// A local-pins file holding a `[patch` table, indented or not, skips the lock checks.
#[test]
fn test_a_local_pins_file_with_a_patch_table_skips_the_lock_checks() {
    let pins = [
        format!("{LOCAL_PINS_HEADER}\n\n[patch.\"https://github.com/angzarr-io/angzarr\"]\nangzarr-embedded = {{ path = \"/x\" }}\n"),
        "[patch.crates-io]\n".to_string(),
        format!("{LOCAL_PINS_HEADER}\n  [patch.\"x\"]\n"),
    ];
    for file in &pins {
        for check in [check_every_git_crate_once, check_one_repository_each] {
            let outcome = judge(Some(file), || check(PATCHED_LOCK));
            assert!(
                matches!(outcome, Outcome::Skipped(_)),
                "{file:?}: {outcome:?}"
            );
        }
    }
}

/// A local-pins file with no `[patch` table (empty, the header only, other tables, or `[patch` in a comment or a value) does not skip the lock checks.
#[test]
fn test_a_local_pins_file_without_a_patch_table_does_not_skip() {
    let pins = [
        String::new(),
        format!("{LOCAL_PINS_HEADER}\n"),
        "[build]\njobs = 4\n".to_string(),
        "# [patch.\"x\"]\n".to_string(),
        "x = \"[patch\"\n".to_string(),
    ];
    for file in &pins {
        let outcome = judge(Some(file), || check_every_git_crate_once(PATCHED_LOCK));
        assert!(
            matches!(outcome, Outcome::Checked(Err(_))),
            "{file:?}: {outcome:?}"
        );
    }
}

/// The four names no source may carry (the store has no commit position:
/// ctxloom reads by stream position). Spelled in pieces so this file does
/// not hold them itself, which keeps the scan free of any exclusion.
fn banned() -> [String; 4] {
    [
        concat!("commit", "_position"),
        concat!("Commit", "Position"),
        concat!("fork", "_point"),
        concat!("global", "_position"),
    ]
    .map(String::from)
}

/// Every file under `dir`, but build output and VCS state.
fn files(dir: &Path, found: &mut Vec<std::path::PathBuf>) {
    for path in files::children(dir) {
        let name = path.file_name().expect("a name");
        if name == "target" || name == ".git" {
            continue;
        }
        if files::is_dir(&path) {
            files(&path, found);
        } else {
            found.push(path);
        }
    }
}

/// The version of a `vN` directory name; none for another name.
fn version_dir(name: &str) -> Option<u32> {
    name.strip_prefix('v')?.parse().ok()
}

/// The directory under an aggregate's own that holds its snapshot state package
/// (`ctxloom.sessions.state.v1`): the state is stored, never sent, so no peer
/// negotiates it and it is no family, wherever in the tree it sits.
const STATE_DIR: &str = "state";

/// The families under `dir` (the package `prefix`'s directory) and the newest `vN` each holds:
/// a directory holding `vN` directories is a family named by its path (`ctxloom.sessions.names`),
/// and one that holds more directories besides is the family of its `vN`s and the parent of
/// the others. Packages are versioned as deep in their name as they go, so a family may sit
/// below another's directory.
fn families_under(dir: &Path, prefix: &str, found: &mut Vec<(String, u32)>) {
    let mut newest = None;
    for child in files::children(dir) {
        let name = child.file_name().unwrap().to_string_lossy().into_owned();
        if !files::is_dir(&child) {
            continue;
        }
        match version_dir(&name) {
            Some(version) => newest = newest.max(Some(version)),
            None if name == STATE_DIR => {}
            None => families_under(&child, &format!("{prefix}.{name}"), found),
        }
    }
    if let Some(newest) = newest {
        found.push((prefix.to_string(), newest));
    }
}

/// The daemon's `accepts` is a table in `daemon-api-contract`, floor and
/// current of each family: it must name every family under `proto/ctxloom/`
/// and the newest `vN` each holds as its current, so a new package cannot be
/// added without the table (and so `offer` and `accepts`) following.
///
/// A family is a directory path (`ctxloom/sessions/names` is `ctxloom.sessions.names`), the
/// versions its `vN` children: the package of `ctxloom/sessions/names/v1` is
/// `ctxloom.sessions.names.v1`.
///
/// `NOT_FAMILIES` are the packages that are imported and never offered: their
/// directories hold value types alone, with no service, so no peer negotiates
/// them (`ctxloom.type`, owner ruling 2026-12-09); likewise `ctxloom.options` (ctxloom's own
/// proto options), `ctxloom.policies` (the policy wiring's messages), `ctxloom.readmodels`
/// (the read models' projector markers, compiled for their descriptors) and `ctxloom.daemon.*`
/// (the daemon's on-disk file formats, read and written by processes of one account, never
/// sent over the API). Every `state` directory, at any depth, is an aggregate's snapshot state
/// (`ctxloom.sessions.state.v1`): stored, never sent, so it is skipped by that rule, not listed.
#[test]
fn test_the_accepted_families_are_the_proto_directories_with_their_newest_version() {
    const NOT_FAMILIES: [&str; 5] = ["type", "options", "policies", "readmodels", "daemon"];
    let proto = super::repo_root().join("proto/ctxloom");
    let mut on_disk = Vec::new();
    // `ctxloom/v1`, `ctxloom/v2`: the daemon API's own packages, version
    // directories at the root; the newest is the family's current.
    families_under_root(&proto, &NOT_FAMILIES, &mut on_disk);
    on_disk.sort();
    let mut accepted: Vec<(String, u32)> = daemon_api_contract::accepts()
        .into_iter()
        .map(|range| (range.family, range.current))
        .collect();
    accepted.sort();
    assert!(
        !on_disk.is_empty(),
        "scanned nothing under {}",
        proto.display()
    );
    assert_eq!(accepted, on_disk);
}

/// [`families_under`] for `proto/ctxloom` itself, the daemon API's `vN` directories at its root
/// and the families of its other directories, but the `skipped` ones.
fn families_under_root(proto: &Path, skipped: &[&str], found: &mut Vec<(String, u32)>) {
    let mut api = None;
    for child in files::children(proto) {
        let name = child.file_name().unwrap().to_string_lossy().into_owned();
        match version_dir(&name) {
            Some(version) => api = api.max(Some(version)),
            None if skipped.contains(&name.as_str()) => {}
            None => families_under(&child, &format!("ctxloom.{name}"), found),
        }
    }
    if let Some(newest) = api {
        found.push(("ctxloom".to_string(), newest));
    }
}

/// Exclusions, stated: `target/` and `.git/` (build output and VCS state)
/// and files that are not UTF-8 (SQLite fixtures). Nothing else: the `crates`
/// and `proto` trees, every file in them, this one included.
#[test]
fn test_no_store_wide_position_is_anywhere_in_the_workspace_sources() {
    let root = super::repo_root();
    let mut all = Vec::new();
    for tree in ["crates", "proto"] {
        files(&root.join(tree), &mut all);
    }
    assert!(!all.is_empty(), "scanned nothing under {}", root.display());
    let mut hits = Vec::new();
    for path in all {
        let Ok(text) = files::read(&path) else {
            continue;
        };
        for term in banned() {
            if text.contains(&term) {
                hits.push(format!("{}: {term}", path.display()));
            }
        }
    }
    assert!(hits.is_empty(), "a commit position is back: {hits:#?}");
}

/// The terms that spell a refusal's business status. A status exists
/// EXCLUSIVELY as the `(ctxloom.options.v1.refusal_status)` option of a message of the protos;
/// the Rust sources hold none (the generated `REFUSAL_STATUS` constant,
/// derived from the proto, is the one way to name it, and carries none of
/// these). Spelled in pieces so this file does not hold them itself.
fn statuses() -> Vec<String> {
    [
        concat!("with", "_status"),
        concat!("Business", "Status::"),
        concat!("Refusal", "Status::"),
        concat!("REFUSAL_", "STATUS_"),
        concat!("FAILED_", "PRECONDITION"),
        concat!("INVALID_", "ARGUMENT"),
        concat!("ALREADY_", "EXISTS"),
        concat!("PERMISSION_", "DENIED"),
        concat!("OUT_OF_", "RANGE"),
        concat!("NOT", "_FOUND"),
    ]
    .map(String::from)
    .to_vec()
}

/// No refusal status is spelled in any Rust source: not a constant, a table,
/// a default or a status override. This file included (its terms are
/// spelled in pieces).
#[test]
fn test_no_refusal_status_is_spelled_in_the_rust_sources() {
    let root = super::repo_root();
    let mut all = Vec::new();
    files(&root.join("crates"), &mut all);
    let mut scanned = 0;
    let mut hits = Vec::new();
    for path in all {
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let Ok(text) = files::read(&path) else {
            continue;
        };
        scanned += 1;
        for term in statuses() {
            if text.contains(&term) {
                hits.push(format!("{}: {term}", path.display()));
            }
        }
    }
    assert!(scanned > 100, "scanned only {scanned} Rust files");
    assert!(hits.is_empty(), "a status is spelled in Rust: {hits:#?}");
}

/// The one root of the infrastructure tree (owner, 2026-11-14): the one
/// source that may name a gRPC status. Its own `*.test.rs` is a test file.
const INFRASTRUCTURE_ROOT: &str = "crates/core/ports/run-ports/src/infrastructure.rs";

/// The spellings of a gRPC status in Rust: a code by name (tonic's
/// `Code`, angzarr's `Code` and the router's `GrpcCode` alike) and tonic's
/// status constructors. Built from the bare names, so this file holds none.
fn status_spellings() -> Vec<String> {
    let codes = [
        "Cancelled",
        "Unknown",
        "InvalidArgument",
        "DeadlineExceeded",
        "NotFound",
        "AlreadyExists",
        "PermissionDenied",
        "ResourceExhausted",
        "FailedPrecondition",
        "Aborted",
        "OutOfRange",
        "Unimplemented",
        "Internal",
        "Unavailable",
        "DataLoss",
        "Unauthenticated",
    ];
    let constructors = [
        "cancelled",
        "unknown",
        "invalid_argument",
        "deadline_exceeded",
        "not_found",
        "already_exists",
        "permission_denied",
        "resource_exhausted",
        "failed_precondition",
        "aborted",
        "out_of_range",
        "unimplemented",
        "internal",
        "unavailable",
        "data_loss",
        "unauthenticated",
    ];
    codes
        .iter()
        .map(|code| format!("Code::{code}"))
        .chain(constructors.iter().map(|ctor| format!("Status::{ctor}(")))
        .collect()
}

/// The spellings of a status found in `text`.
fn spelled_statuses(text: &str) -> Vec<String> {
    status_spellings()
        .into_iter()
        .filter(|term| text.contains(term.as_str()))
        .collect()
}

/// Whether `path` (relative to the repository) may spell a status: the
/// infrastructure root, or a test file (`*.test.rs`), which plays the other
/// end of the wire (a fake daemon's arbitrary answer) and asserts what it
/// reads.
fn may_spell_a_status(rel: &str) -> bool {
    rel == INFRASTRUCTURE_ROOT || rel.ends_with(".test.rs")
}

/// No Rust source but the infrastructure root spells a gRPC status (the
/// two trees: a business refusal's status is its proto's
/// `(refusal_status)`, above; an infrastructure error's is named once, at
/// `run_ports::Infrastructure`). And the root does name them, so the
/// allowance is not vacuous.
#[test]
fn test_no_status_is_spelled_in_rust_but_at_the_infrastructure_root() {
    let root = super::repo_root();
    let mut all = Vec::new();
    files(&root.join("crates"), &mut all);
    let mut scanned = 0;
    let mut hits = Vec::new();
    for path in all {
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let rel = path
            .strip_prefix(&root)
            .expect("under the root")
            .to_string_lossy()
            .replace('\\', "/");
        if may_spell_a_status(&rel) {
            continue;
        }
        let Ok(text) = files::read(&path) else {
            continue;
        };
        scanned += 1;
        for term in spelled_statuses(&text) {
            hits.push(format!("{rel}: {term}"));
        }
    }
    assert!(scanned > 100, "scanned only {scanned} Rust files");
    assert!(
        hits.is_empty(),
        "a status is spelled outside {INFRASTRUCTURE_ROOT}: {hits:#?}"
    );
    let named = spelled_statuses(&files::read(root.join(INFRASTRUCTURE_ROOT)).expect("the root"));
    assert!(
        named.contains(&format!("Code::{}", "NotFound")),
        "the root names no status: {named:?}"
    );
}

/// The gRPC status scan exempts only the infrastructure root and `*.test.rs` files, not a lookalike path or a backup of the root.
#[test]
fn test_the_status_scan_allows_the_root_and_test_files_alone() {
    assert!(may_spell_a_status(INFRASTRUCTURE_ROOT));
    assert!(may_spell_a_status(
        "crates/adapters/driven/hook-sink-grpc/src/lib.test.rs"
    ));
    for elsewhere in [
        "crates/adapters/driven/hook-sink-grpc/src/lib.rs",
        "crates/core/ports/run-ports/src/sink.rs",
        "crates/core/ports/run-ports/src/infrastructure.rs.bak",
        "crates/other/run-ports/src/infrastructure.rs",
    ] {
        assert!(!may_spell_a_status(elsewhere), "{elsewhere}");
    }
}

/// The status scan finds a code by name and a tonic constructor, and does not flag status-adjacent calls such as `Status::new` or `ExitCode::FAILURE`.
#[test]
fn test_the_status_scan_finds_each_spelling() {
    let stray = format!("let code = tonic::Code::{};", "NotFound");
    assert_eq!(
        spelled_statuses(&stray),
        vec![format!("Code::{}", "NotFound")]
    );
    let grpc = format!("GrpcCode::{}", "Aborted");
    assert_eq!(
        spelled_statuses(&grpc),
        vec![format!("Code::{}", "Aborted")]
    );
    let built = format!("Err(Status::{}(\"x\"))", "internal");
    assert_eq!(
        spelled_statuses(&built),
        vec![format!("Status::{}(", "internal")]
    );
    for clean in [
        "Code::from_i32(error.status())",
        "Status::new(code, message)",
        "Status::with_details(code, message, details)",
        "ExitCode::FAILURE",
        "RpcStatus::decode(bytes)",
    ] {
        assert!(spelled_statuses(clean).is_empty(), "{clean}");
    }
}

/// A test that spawns the binary in a directory of its own, with a cleared
/// environment, must hand it the temporary root it made that directory under
/// (`TMPDIR`). The binary finds its project by walking up from the working
/// directory and stops at its temporary root; without it, it stops at `/tmp`,
/// so a temporary directory made anywhere else (a `TMPDIR` below the real
/// home, as the closeout's mutation run sets one) lets the walk climb out of
/// the test and find the real `~/.ctxloom` as its project.
#[test]
fn test_every_spawn_in_a_directory_hands_the_child_its_temporary_root() {
    let src = super::repo_root().join("crates/root/bin/ctxloom-acceptance/src");
    let mut missing = Vec::new();
    let mut spawners = 0;
    for path in files::children(&src) {
        if !path.to_string_lossy().ends_with(".test.rs") || path.ends_with("workspace.test.rs") {
            continue;
        }
        let text = files::read(&path).expect("a test file");
        if text.contains(".env_clear()") && text.contains(".current_dir(") {
            spawners += 1;
            if !text.contains("\"TMPDIR\"") {
                missing.push(path.display().to_string());
            }
        }
    }
    assert!(spawners >= 5, "found only {spawners} spawning test files");
    assert!(missing.is_empty(), "no TMPDIR handed on: {missing:#?}");
}

/// A test that spawns the binary with a cleared environment hands it this
/// test process's lifeline (`tests::lifeline`, `CTXLOOM_TEST_LIFELINE`), so
/// a daemon it starts, or its command starts, exits once the test is gone,
/// killed or not, and ends what it hosts.
#[test]
fn test_every_spawn_with_a_cleared_environment_hands_the_child_its_lifeline() {
    let src = super::repo_root().join("crates/root/bin/ctxloom-acceptance/src");
    let mut missing = Vec::new();
    let mut spawners = 0;
    for path in files::children(&src) {
        if !path.to_string_lossy().ends_with(".test.rs") || path.ends_with("workspace.test.rs") {
            continue;
        }
        let text = files::read(&path).expect("a test file");
        if text.contains(".env_clear()") && text.contains(".current_dir(") {
            spawners += 1;
            if !text.contains("crate::tests::lifeline()") {
                missing.push(path.display().to_string());
            }
        }
    }
    assert!(spawners >= 5, "found only {spawners} spawning test files");
    assert!(missing.is_empty(), "no lifeline handed on: {missing:#?}");
}

/// No `annals` package is in the cargo graph any more.
#[test]
fn test_annals_has_left_the_workspace() {
    let meta = super::cargo_metadata();
    let annals: Vec<&str> = meta["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .filter_map(|p| p["name"].as_str())
        .filter(|name| name.starts_with("annals"))
        .collect();
    assert!(annals.is_empty(), "still in the graph: {annals:?}");
}

/// The crates a daemon and runner built beside angzarr reuse. They stay free of angzarr with everything they pull in;
/// `arch-lint` reads direct edges only, and `cargo deny` bans a crate for the whole workspace.
const FREE: [&str; 6] = [
    "engine-ports",
    "agent-feed-port",
    "engine-claude",
    "host-launcher",
    "surface-ports",
    "broker-pin",
];

/// A crate is angzarr's when it is named so.
fn is_angzarr(name: &str) -> bool {
    name.starts_with("angzarr")
}

/// The package names reachable from `root` over normal and build edges, with the first path that reaches each.
fn reached_from(
    meta: &serde_json::Value,
    root: &str,
) -> std::collections::BTreeMap<String, Vec<String>> {
    let names: std::collections::BTreeMap<&str, &str> = meta["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .map(|p| (p["id"].as_str().unwrap(), p["name"].as_str().unwrap()))
        .collect();
    let edges: std::collections::BTreeMap<&str, Vec<&str>> = meta["resolve"]["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .map(|n| {
            let to = n["deps"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|d| {
                    d["dep_kinds"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|k| k["kind"].is_null() || k["kind"] == "build")
                })
                .map(|d| d["pkg"].as_str().unwrap())
                .collect();
            (n["id"].as_str().unwrap(), to)
        })
        .collect();
    let start = names
        .iter()
        .find(|(_, name)| **name == root)
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("{root} is not in the workspace"));
    let mut paths: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    let mut seen = std::collections::BTreeSet::from([start]);
    let mut queue = vec![(start, vec![root.to_string()])];
    while let Some((id, path)) = queue.pop() {
        for next in &edges[id] {
            if seen.insert(next) {
                let mut through = path.clone();
                through.push(names[next].to_string());
                paths.insert(names[next].to_string(), through.clone());
                queue.push((next, through));
            }
        }
    }
    paths
}

/// None of the crates a daemon and runner beside angzarr reuse reaches an angzarr crate by a normal or a build dependency.
#[test]
fn test_no_reused_crate_reaches_angzarr() {
    let meta = super::cargo_metadata();
    let mut found = Vec::new();
    for root in FREE {
        for (name, path) in reached_from(&meta, root) {
            if is_angzarr(&name) {
                found.push(path.join(" -> "));
            }
        }
    }
    assert!(
        found.is_empty(),
        "angzarr is reached:\n{}",
        found.join("\n")
    );
}

/// The sources that may call `engine_ports::hook_environment`: its own module
/// and that module's tests. It is KEPT for M10b's container arrival (OD-13),
/// and no host run calls it (slice 4 U7: the per-run listener is gone, and
/// with it the endpoint, bearer and certificate a host engine was told).
/// M10b's container launcher joins this list when it lands; a review of
/// M10b flags the function as dead code if it lands without calling it.
const HOOK_ENVIRONMENT_CALLERS: [&str; 2] = [
    "crates/core/ports/engine-ports/src/hook.rs",
    "crates/core/ports/engine-ports/src/hook.test.rs",
];

/// Nothing outside M10b's kept list calls `hook_environment` (U7, OD-13).
#[test]
fn test_nothing_but_the_m10b_kept_list_calls_hook_environment() {
    let root = super::repo_root();
    let mut all = Vec::new();
    files(&root.join("crates"), &mut all);
    // Spelled in pieces so this file does not hold the call itself.
    let call = concat!("hook_", "environment(");
    let mut scanned = 0;
    let mut callers = Vec::new();
    for path in all {
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let Ok(text) = files::read(&path) else {
            continue;
        };
        scanned += 1;
        let relative = path
            .strip_prefix(&root)
            .expect("under the repository")
            .to_string_lossy()
            .replace('\\', "/");
        // A call, not a longer name ending in it (this test's own name).
        let calls = text.match_indices(call).any(|(at, _)| {
            !text[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
        });
        if calls && !HOOK_ENVIRONMENT_CALLERS.contains(&relative.as_str()) {
            callers.push(relative);
        }
    }
    assert!(scanned > 100, "scanned only {scanned} Rust files");
    assert!(
        callers.is_empty(),
        "hook_environment is M10b's alone (OD-13): {callers:#?}"
    );
}

/// The `Ctxloom` RPCs whose request carries no [`daemon_proto::v1::Caller`]
/// (owner, 2026-11-18): the reads by name (a run, a session, its transcript,
/// an approval, a trust, the project, a worktree listing, a tree's state) and the user-wide home write set's two (`ListHomeWrites`, `UpdateHomeWrite`) and
/// the daemon's own lifecycle (`GetDaemon`, `StopDaemon`, which a client of
/// another version must still reach to stop it). Every other RPC acts on a
/// user's behalf (it plans, reads the library, runs git, writes or launches)
/// and carries one.
const CALLERLESS_RPCS: &[&str] = &[
    "GetDaemon",
    "StopDaemon",
    "GetProject",
    "GetSession",
    "ListSessions",
    "SearchSessions",
    "GetTranscript",
    "WatchSession",
    "WatchTop",
    "GetRun",
    "GetTreeState",
    "WatchRun",
    "CreateApproval",
    "GetApproval",
    "ListApprovals",
    "WatchApprovals",
    "WaitApproval",
    "GetTrust",
    "ListTrusts",
    "ListHomeWrites",
    "UpdateHomeWrite",
];

/// Each RPC of the `Ctxloom` service, by name, and whether its request has a
/// `caller` field of type `Caller` at 98.
fn rpcs_carrying_the_caller() -> Vec<(String, bool)> {
    let set = daemon_proto::descriptors().expect("the descriptor set decodes");
    let package: Vec<_> = set
        .file
        .iter()
        .filter(|file| file.package() == "ctxloom.v1")
        .collect();
    let carries = |input: &str| {
        let name = input.trim_start_matches(".ctxloom.v1.");
        package
            .iter()
            .flat_map(|file| &file.message_type)
            .filter(|message| message.name() == name)
            .flat_map(|message| &message.field)
            .any(|field| {
                field.name() == "caller"
                    && field.number() == 98
                    && field.type_name() == ".ctxloom.v1.Caller"
            })
    };
    package
        .iter()
        .flat_map(|file| &file.service)
        .filter(|service| service.name() == "Ctxloom")
        .flat_map(|service| &service.method)
        .map(|method| (method.name().to_string(), carries(method.input_type())))
        .collect()
}

/// Every `Ctxloom` RPC request but the listed callerless reads and lifecycle calls carries `Caller caller = 98`.
#[test]
fn test_every_request_made_on_a_users_behalf_carries_the_caller() {
    let rpcs = rpcs_carrying_the_caller();
    assert!(rpcs.len() > 100, "read only {} RPCs", rpcs.len());
    let without: Vec<_> = rpcs
        .iter()
        .filter(|(name, carried)| !carried && !CALLERLESS_RPCS.contains(&name.as_str()))
        .map(|(name, _)| name)
        .collect();
    assert!(
        without.is_empty(),
        "these requests act on a user's behalf and carry no `Caller caller = 98`: {without:#?}"
    );
}

/// Each RPC listed as callerless exists and really carries no caller, so the list cannot go stale.
#[test]
fn test_the_callerless_list_names_only_rpcs_that_carry_no_caller() {
    let rpcs = rpcs_carrying_the_caller();
    for listed in CALLERLESS_RPCS {
        match rpcs.iter().find(|(name, _)| name == listed) {
            None => panic!("{listed} is listed callerless and is no RPC"),
            Some((_, true)) => panic!("{listed} is listed callerless and carries a Caller"),
            Some((_, false)) => {}
        }
    }
}

/// The package name a crate directory's `Cargo.toml` gives.
fn package_name(manifest: &str) -> Option<String> {
    let package = manifest.split("[package]").nth(1)?;
    package.lines().find_map(|line| {
        let value = line.trim().strip_prefix("name")?.trim().strip_prefix('=')?;
        Some(value.trim().trim_matches('"').to_string())
    })
}

/// The names a manifest's `[dependencies]` table lists (not its dev or
/// build dependencies).
fn dependency_names(manifest: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut inside = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == "[dependencies]";
            continue;
        }
        if !inside || line.is_empty() || line.starts_with('#') {
            continue;
        }
        let name = line
            .split(['=', '.', ' '])
            .next()
            .unwrap_or_default()
            .trim_matches('"');
        if !name.is_empty() {
            names.push(name.to_string());
        }
    }
    names
}

/// A manifest's package name is read from `[package]`, and its dependencies are the `[dependencies]` table's names alone, dotted, inline and quoted forms included.
#[test]
fn test_a_manifests_dependencies_are_its_dependencies_table_alone() {
    let manifest = "[package]\nname = \"demo-cli\"\n\n[dependencies]\n# a note\nlibrary-application.workspace = true\nclap = { workspace = true }\n\"quoted\" = \"1\"\n\n[dev-dependencies]\nrun-application.workspace = true\n";
    assert_eq!(package_name(manifest).as_deref(), Some("demo-cli"));
    assert_eq!(
        dependency_names(manifest),
        ["library-application", "clap", "quoted"]
    );
}

/// Every place the daemon's sources open a library tree (step 10 U11's
/// forcing check), by file, with how many opens it holds and how each is
/// reached: through the observation (the scanner, `library_api::observe`)
/// first, else a stated DEPARTURE. An open added anywhere else, or a count
/// that moves, fails the check: the new open is to follow an observation.
const DAEMON_LIBRARY_OPENS: &[(&str, usize, &str)] = &[
    (
        "crates/root/daemon/ctxloom-daemon/src/places.rs",
        2,
        "a library read's library, once `library_reads` observed its trees (`read_site`); \
         the trust preview's (`GetTrust`), once `get_trust` observed the project's tree at its \
         registered root",
    ),
    (
        "crates/root/daemon/ctxloom-daemon/src/setup_reads.rs",
        2,
        "a setup read's (doctor, doctor --check credentials, init prompt), once `setup_read` observed its trees",
    ),
    (
        "crates/root/daemon/ctxloom-daemon/src/foreign.rs",
        1,
        "a foreign writer's, once `observe_trees` observed the tree it records in",
    ),
    (
        "crates/root/daemon/ctxloom-daemon/src/deps.rs",
        1,
        "a dependency write's, once the write observed the tree it lands in",
    ),
    (
        "crates/root/daemon/ctxloom-daemon/src/lib.rs",
        1,
        "a hosted child's plan, read where the daemon seals its launch (the gate's sync \
         stamp) and again at each start (the daemon loop's `start`); DEPARTURE: both are \
         read unobserved: neither has an observation to reach (the launch's tree was \
         observed at the hand-off before the hand-off was deleted)",
    ),
    (
        "crates/root/daemon/ctxloom-daemon/src/hosted_oneshots.rs",
        1,
        "a hosted one-shot's or terminal run's plan, once `observe_for` observed its trees",
    ),
    (
        "crates/root/daemon/ctxloom-daemon/src/seed.rs",
        1,
        "test-support only: the seed reads the project's run settings (its output directory) \
         to place the planted session's files, beside a store no run reads",
    ),
];

/// What opens a library tree in the root's sources.
const LIBRARY_OPENERS: &[&str] = &[
    "library::build(",
    "library::build_over(",
    "library_build::build(",
    "library_build::build_over(",
    "build_setup(",
    "build_setup_over(",
];

/// How many library opens `text` holds (a definition, `fn build(` or `fn
/// build_setup(`, is none).
fn library_opens(text: &str) -> usize {
    LIBRARY_OPENERS
        .iter()
        .map(|opener| {
            text.match_indices(opener)
                .filter(|(at, _)| !text[..*at].ends_with("fn "))
                .count()
        })
        .sum()
}

/// The rule (step 10 U11): nothing in the daemon reads a library tree
/// outside the observation. The daemon's root sources (`ctxloom-daemon`'s
/// sources, and the shared composition's (`ctxloom-compose`) `oneshot.rs` and `frontend.rs`) open a
/// library only where [`DAEMON_LIBRARY_OPENS`] lists; the core's daemon
/// crates (daemon-api, daemon-application) open none at all (they reach a
/// library through their ports, each observed first).
#[test]
fn test_nothing_in_the_daemon_opens_a_library_tree_outside_the_observation() {
    let root = super::repo_root();
    let mut sources = Vec::new();
    files(
        &root.join("crates/root/daemon/ctxloom-daemon/src"),
        &mut sources,
    );
    let wiring = root.join("crates/root/compose/ctxloom-compose/src");
    sources.push(wiring.join("oneshot.rs"));
    sources.push(wiring.join("frontend.rs"));
    for core in ["daemon-api", "daemon-application"] {
        files(
            &root.join("crates/core/application").join(core),
            &mut sources,
        );
    }
    let mut found = Vec::new();
    for path in sources {
        let name = path.to_string_lossy().replace('\\', "/");
        if !name.ends_with(".rs") || name.ends_with(".test.rs") {
            continue;
        }
        let text = files::read(&path).expect("a source");
        let opens = library_opens(&text);
        if opens > 0 {
            let relative = path
                .strip_prefix(&root)
                .expect("under the repository")
                .to_string_lossy()
                .replace('\\', "/");
            found.push((relative, opens));
        }
    }
    let mut listed: Vec<(String, usize)> = DAEMON_LIBRARY_OPENS
        .iter()
        .map(|(file, count, _)| ((*file).to_string(), *count))
        .collect();
    found.sort();
    listed.sort();
    assert_eq!(
        found, listed,
        "a library open in the daemon that is not listed (it is to follow an observation)"
    );
}

/// A library-open count counts each call to an opener and not a function definition named like one.
#[test]
fn test_a_library_open_is_counted_and_its_definition_is_not() {
    let text = "fn build(w) {}\nlet a = crate::library::build(&w);\nlet c = crate::library::build_over(&w, d);\nfn build_setup(x) {}\nbuild_setup_over(&w, d, f);\n";
    assert_eq!(library_opens(text), 3);
}

/// ctxloom's data directory is `CTXLOOM_DATA_DIR`; the daemon-root variable it
/// replaced (which named the directory CONTAINING `.ctxloom`)
/// is read and passed on nowhere (a hard migrate, no alias). The old name is
/// spelled in two pieces so this file is not its own hit; the dated
/// decision logs under `docs/decisions/` are history and are not judged.
#[test]
fn test_no_tracked_file_names_the_retired_daemon_root_variable() {
    let retired = format!("CTXLOOM_{}_{}", "DAEMON", "ROOT");
    let root = super::repo_root();
    let listing = std::process::Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["ls-files", "-z"])
        .output()
        .expect("git ls-files");
    assert!(listing.status.success(), "git ls-files failed");
    let mut scanned = 0;
    let mut hits = Vec::new();
    for rel in String::from_utf8_lossy(&listing.stdout).split('\0') {
        if rel.is_empty() || rel.starts_with("docs/decisions/") {
            continue;
        }
        let Ok(text) = files::read(root.join(rel)) else {
            continue;
        };
        scanned += 1;
        for (n, line) in text.lines().enumerate() {
            if line.contains(&retired) {
                hits.push(format!("{rel}:{}", n + 1));
            }
        }
    }
    assert!(scanned > 500, "scanned only {scanned} files");
    assert!(hits.is_empty(), "the retired variable is named: {hits:#?}");
}

/// The crates that make an engine's launch: its program, its environment, its
/// command, the order it is made in and the adapters that build each engine's
/// command. A companion's name appears in none of their sources (a
/// `*.test.rs` file excepted): what a companion needs of a session, its data
/// directory above all, is the config's, an entry of `engines.<e>.env` over
/// what ctxloom provides (`${ctxloom:taskloom_home}`), never a row of the
/// launch (task dragonish-clubhouse).
const LAUNCH_CODE: &[&str] = &[
    "crates/core/ports/run-ports/src",
    "crates/core/application/run-launcher/src",
    "crates/core/application/run-application/src",
    "crates/core/application/run-control/src",
    "crates/core/application/daemon-application/src",
    "crates/adapters/driven/engine-claude/src",
    "crates/adapters/driven/engine-opencode/src",
    "crates/adapters/driven/host-launcher/src",
];

/// No companion (taskloom, ltk, reprise) is named in the launch code's non-test sources: what a companion needs of a session comes from config.
#[test]
fn test_no_companion_name_remains_in_launch_code() {
    let root = super::repo_root();
    let mut hits = Vec::new();
    let mut scanned = 0;
    for tree in LAUNCH_CODE {
        let mut all = Vec::new();
        files(&root.join(tree), &mut all);
        for path in all {
            let name = path.to_string_lossy().replace('\\', "/");
            if !name.ends_with(".rs") || name.ends_with(".test.rs") {
                continue;
            }
            let text = files::read(&path).unwrap_or_default();
            scanned += 1;
            for (at, line) in text.lines().enumerate() {
                let lower = line.to_lowercase();
                if ["taskloom", "ltk", "reprise"]
                    .iter()
                    .any(|companion| lower.contains(companion))
                {
                    hits.push(format!("{name}:{}", at + 1));
                }
            }
        }
    }
    assert!(scanned > 20, "scanned only {scanned} Rust files");
    assert!(
        hits.is_empty(),
        "a companion is named in launch code: {hits:#?}"
    );
}
