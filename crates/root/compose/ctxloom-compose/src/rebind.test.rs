//! `unbind_stale` asks taskloom (here a stub program in a directory of its
//! own, printing canned output) and edits no file of its own: the registry's
//! index is taskloom's.

use std::sync::Arc;

use coded_diagnostic::Diagnostic;
use file_system::{Perms, Rooted};
use os::Mode;
use process_env::EnvSnapshot;
use tasks_ports::TasksError;

use super::*;
use crate::fixtures::{fs, root, runs_scripts};

const NEW: &str = "new-project-id";

/// An index as a registry holds one, naming the project that is stale.
const INDEX: &str = "schema_version: 1\nprojects:\n  - project_id: old-project-id\n    path: /work/a\n    created_at: 2026-01-01T00:00:00Z\n";

/// A home whose index holds [`INDEX`], and the index's path.
fn home_with_index() -> (Rooted, std::path::PathBuf) {
    let home = root();
    let index = home.root().join("projects/index.yaml");
    let fs = fs();
    fs.create_dir_all(index.parent().unwrap(), Mode::from_bits(0o700))
        .unwrap();
    fs.write_atomic(&index, INDEX.as_bytes(), Perms::Exact(Mode::PRIVATE_FILE))
        .unwrap();
    (home, index)
}

/// A client running a `taskloom` that records its arguments beside itself,
/// then prints `body` (the rest of a script).
fn stub(body: &str) -> (Rooted, TaskloomCli) {
    let dir = root();
    let program = dir.root().join("taskloom");
    let script = format!(
        "#!/bin/sh\nfor a in \"$@\"; do echo \"$a\"; done > \"$(dirname \"$0\")/args\"\n{body}"
    );
    fixture_program::install_program(&*fs(), &program, &script).unwrap();
    let env = EnvSnapshot::of([
        ("TASKLOOM_BIN", program.to_str().unwrap()),
        ("PATH", "/usr/bin:/bin"),
    ]);
    (dir, TaskloomCli::new(Arc::new(env), NEW))
}

fn answered(value: &str, exit: u8) -> String {
    format!(
        "cat <<'EOF'\n{{\"tidemark\":1,\"source\":\"taskloom\",\"type\":\"taskloom.cli.v1.ProjectPlan\",\"value\":{value},\"notes\":[],\"error\":null}}\nEOF\nexit {exit}\n"
    )
}

const TOOK_ONE: &str = r#"{"changes":[{"kind":"unregister","project_id":"old-project-id","path":"/work/a"}],"unresolved":[],"previous":null}"#;
const TOOK_NONE: &str = r#"{"changes":[],"unresolved":[],"previous":null}"#;

/// When taskloom reports a stale binding unbound, that is reported, and taskloom is invoked with exactly the doctor-unbind arguments.
#[test]
fn test_a_stale_binding_taskloom_took_out_is_said_and_taskloom_is_asked_exactly() {
    if !runs_scripts() {
        return;
    }
    let work = root();
    let (dir, taskloom) = stub(&answered(TOOK_ONE, 0));
    let taken = unbind_stale(&taskloom, work.root(), NEW).unwrap();
    assert!(taken, "taskloom's plan under `value` had a change");
    let args = fs().read_to_string(&dir.root().join("args")).unwrap();
    assert_eq!(
        args,
        "manage\ndoctor\nunbind\nnew-project-id\n--yes\n--format\njson\n"
    );
}

/// When taskloom's plan has no change, nothing is reported taken, though taskloom was still asked since staleness is its to judge.
#[test]
fn test_nothing_taskloom_took_out_is_nothing_taken() {
    if !runs_scripts() {
        return;
    }
    let work = root();
    let (dir, taskloom) = stub(&answered(TOOK_NONE, 0));
    let taken = unbind_stale(&taskloom, work.root(), NEW).unwrap();
    assert!(!taken);
    // It was asked all the same: whether a binding is stale is taskloom's.
    assert!(fs().exists(&dir.root().join("args")).unwrap());
}

/// The registry index is taskloom's: ctxloom neither edits it nor takes a lock beside it.
#[test]
fn test_ctxloom_no_longer_writes_the_registry_index_or_its_lock() {
    if !runs_scripts() {
        return;
    }
    let work = root();
    let (home, index) = home_with_index();
    // Taskloom (this stub) reports a binding taken and touches no file: any
    // change to the index, or a lock file beside it, was ctxloom's.
    let (_dir, taskloom) = stub(&answered(TOOK_ONE, 0));
    let taken = unbind_stale(&taskloom, work.root(), NEW).unwrap();
    assert!(taken, "taskloom's answer is what is read");
    assert_eq!(fs().read_to_string(&index).unwrap(), INDEX);
    assert!(
        !fs()
            .exists(&home.root().join("projects/index.yaml.lock"))
            .unwrap(),
        "ctxloom takes no lock on taskloom's index"
    );
}

/// A refusal by taskloom surfaces as ctxloom's coded refusal carrying taskloom's error as the cause.
#[test]
fn test_a_refusal_by_taskloom_is_ctxlooms_coded_refusal_with_taskloom_s_error_as_cause() {
    if !runs_scripts() {
        return;
    }
    let work = root();
    let (_dir, taskloom) = stub(
        "cat <<'EOF'\n{\"tidemark\":1,\"source\":\"taskloom\",\"type\":null,\"value\":null,\"notes\":[],\"error\":{\"code\":\"project-registry-index-too-new\",\"message\":\"newer\",\"ext\":{\"args\":{}}}}\nEOF\nexit 48\n",
    );
    let asked = unbind_stale(&taskloom, work.root(), NEW);
    assert!(asked.is_err(), "a refused unbind is not Ok: {asked:?}");
    let refused = asked.unwrap_err();
    let want = TasksError::Refused {
        program: String::new(),
        exit: String::new(),
        cause: Report::new("project-registry-index-too-new"),
    };
    assert_eq!(refused.code(), want.code());
}

/// A client whose taskloom is not there.
fn absent() -> TaskloomCli {
    let env = EnvSnapshot::of([
        ("TASKLOOM_BIN", "/nonexistent/taskloom"),
        ("PATH", "/usr/bin:/bin"),
    ]);
    TaskloomCli::new(Arc::new(env), NEW)
}

/// A missing taskloom program is a warning cause naming it not found, not a failure.
#[test]
fn test_taskloom_absent_is_a_warning_cause_and_no_refusal() {
    let work = root();
    let released = release_stale(&absent(), work.root(), NEW).unwrap();
    let cause = released.expect("the stale binding was not released, and that is said");
    assert_eq!(
        cause.code(),
        TasksError::NotFound {
            program: String::new()
        }
        .code()
    );
}

/// With taskloom present, releasing a stale binding raises no warning.
#[test]
fn test_taskloom_present_releases_without_a_warning() {
    if !runs_scripts() {
        return;
    }
    let work = root();
    let (_dir, taskloom) = stub(&answered(TOOK_ONE, 0));
    assert!(release_stale(&taskloom, work.root(), NEW)
        .unwrap()
        .is_none());
}

/// A taskloom refusal stays a hard failure when releasing; only absence is softened to a warning.
#[test]
fn test_a_taskloom_refusal_is_still_a_failure_not_a_warning() {
    if !runs_scripts() {
        return;
    }
    let work = root();
    let (_dir, taskloom) = stub(
        "cat <<'EOF'\n{\"tidemark\":1,\"source\":\"taskloom\",\"type\":null,\"value\":null,\"notes\":[],\"error\":{\"code\":\"project-registry-index-too-new\",\"message\":\"newer\",\"ext\":{\"args\":{}}}}\nEOF\nexit 48\n",
    );
    assert!(release_stale(&taskloom, work.root(), NEW).is_err());
}
