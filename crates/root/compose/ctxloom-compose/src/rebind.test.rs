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

#[test]
fn test_a_stale_binding_taskloom_took_out_is_said_and_taskloom_is_asked_exactly() {
    if !runs_scripts() {
        return;
    }
    let (dir, taskloom) = stub(&answered(TOOK_ONE, 0));
    let taken = unbind_stale(&taskloom, Path::new("/work/a"), NEW).unwrap();
    assert!(taken, "taskloom's plan under `value` had a change");
    let args = std::fs::read_to_string(dir.root().join("args")).unwrap();
    assert_eq!(
        args,
        "manage\ndoctor\nunbind\nnew-project-id\n--yes\n--format\njson\n"
    );
}

#[test]
fn test_nothing_taskloom_took_out_is_nothing_taken() {
    if !runs_scripts() {
        return;
    }
    let (dir, taskloom) = stub(&answered(TOOK_NONE, 0));
    let taken = unbind_stale(&taskloom, Path::new("/work/z"), NEW).unwrap();
    assert!(!taken);
    // It was asked all the same: whether a binding is stale is taskloom's.
    assert!(dir.root().join("args").exists());
}

#[test]
fn test_ctxloom_no_longer_writes_the_registry_index_or_its_lock() {
    if !runs_scripts() {
        return;
    }
    let (home, index) = home_with_index();
    // Taskloom (this stub) reports a binding taken and touches no file: any
    // change to the index, or a lock file beside it, was ctxloom's.
    let (_dir, taskloom) = stub(&answered(TOOK_ONE, 0));
    let taken = unbind_stale(&taskloom, Path::new("/work/a"), NEW).unwrap();
    assert!(taken, "taskloom's answer is what is read");
    assert_eq!(std::fs::read_to_string(&index).unwrap(), INDEX);
    assert!(
        !home.root().join("projects/index.yaml.lock").exists(),
        "ctxloom takes no lock on taskloom's index"
    );
}

#[test]
fn test_a_refusal_by_taskloom_is_ctxlooms_coded_refusal_with_taskloom_s_error_as_cause() {
    if !runs_scripts() {
        return;
    }
    let (_dir, taskloom) = stub(
        "cat <<'EOF'\n{\"tidemark\":1,\"source\":\"taskloom\",\"type\":null,\"value\":null,\"notes\":[],\"error\":{\"code\":\"project-registry-index-too-new\",\"message\":\"newer\",\"ext\":{\"args\":{}}}}\nEOF\nexit 48\n",
    );
    let asked = unbind_stale(&taskloom, Path::new("/work/a"), NEW);
    assert!(asked.is_err(), "a refused unbind is not Ok: {asked:?}");
    let refused = asked.unwrap_err();
    let want = TasksError::Refused {
        program: String::new(),
        exit: String::new(),
        cause: Report::new("project-registry-index-too-new"),
    };
    assert_eq!(refused.code(), want.code());
}
