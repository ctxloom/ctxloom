use std::path::Path;
use std::sync::Arc;

use coded_diagnostic::Diagnostic;
use daemon_api::{ApiError, Keys};
use daemon_proto::v1;
use file_system::Perms;
use run_ports::{ProjectEvidence, ProjectFacts, SealingError};

use super::KeyFiles;
use crate::fixtures;

const KEY: &str = "0101010101010101010101010101010101010101010101010101010101010101";
const OTHER: &str = "0303030303030303030303030303030303030303030303030303030303030303";

/// One registered project, `demo`, whose id is `p-1`; `bare` has no id.
struct Registry;

impl ProjectFacts for Registry {
    fn evidence(&self, project: &str) -> Option<ProjectEvidence> {
        let id = match project {
            "demo" => "p-1",
            "bare" => "",
            _ => return None,
        };
        Some(ProjectEvidence {
            project_id: id.to_string(),
        })
    }
}

fn files(home: &Path) -> KeyFiles {
    KeyFiles {
        fs: fixtures::fs(),
        home: home.to_path_buf(),
        facts: Arc::new(Registry),
    }
}

fn put(path: &Path, text: &str) {
    let fs = fixtures::fs();
    fs.create_dir_all(path.parent().unwrap(), os::Mode::from_bits(0o700))
        .unwrap();
    fs.write_atomic(
        path,
        text.as_bytes(),
        Perms::Exact(os::Mode::from_bits(0o600)),
    )
    .unwrap();
}

fn store(home: &Path, text: &str) {
    put(&ctxloom_sealing::stored_key_path(home, "p-1"), text);
}

fn read(path: &Path) -> String {
    fixtures::fs().read_to_string(path).unwrap()
}

fn export_of(project: &str, path: &Path) -> v1::ExportSealKeyRequest {
    v1::ExportSealKeyRequest {
        project: project.to_string(),
        path: path.display().to_string(),
        request_id: "r".to_string(),
        caller: None,
    }
}

fn import_of(project: &str, path: &str) -> v1::ImportSealKeyRequest {
    v1::ImportSealKeyRequest {
        project: project.to_string(),
        path: path.to_string(),
        request_id: "r".to_string(),
        caller: None,
    }
}

fn code_of(error: &ApiError) -> &str {
    error.code()
}

fn unregistered() -> String {
    SealingError::Unregistered {
        project: String::new(),
    }
    .code()
    .to_string()
}

fn no_key() -> String {
    SealingError::NoKey {
        project: String::new(),
        file: String::new(),
    }
    .code()
    .to_string()
}

fn key_file() -> String {
    SealingError::KeyFile {
        file: String::new(),
        ext_err_txt: String::new(),
    }
    .code()
    .to_string()
}

fn conflict() -> String {
    SealingError::KeyConflict {
        project: String::new(),
    }
    .code()
    .to_string()
}

/// Exporting a project's seal key writes it to the named file and answers only the key's id, never
/// the key itself.
#[tokio::test]
async fn export_writes_the_key_to_the_named_file_and_answers_only_its_id() {
    let home = fixtures::root();
    let out = fixtures::root();
    store(home.root(), &format!("{KEY}\n"));
    let dest = out.root().join("k");
    let answer = files(home.root())
        .export(export_of("demo", &dest))
        .await
        .unwrap();
    assert_eq!(read(&dest).trim(), KEY);
    assert!(answer.key_id.starts_with("k-"), "{}", answer.key_id);
    assert!(!format!("{answer:?}").contains(KEY));
}

/// Exporting the key of a project the daemon does not know is the unregistered refusal.
#[tokio::test]
async fn export_of_an_unregistered_project_is_the_unregistered_refusal() {
    let home = fixtures::root();
    let out = fixtures::root();
    let error = files(home.root())
        .export(export_of("nobody", &out.root().join("k")))
        .await
        .unwrap_err();
    assert_eq!(code_of(&error), unregistered());
}

/// A registered project that has no project id is treated as unregistered when exporting.
#[tokio::test]
async fn export_of_a_project_with_no_id_is_the_unregistered_refusal() {
    let home = fixtures::root();
    let out = fixtures::root();
    let error = files(home.root())
        .export(export_of("bare", &out.root().join("k")))
        .await
        .unwrap_err();
    assert_eq!(code_of(&error), unregistered());
}

/// Exporting from a project that holds no key is the no-key refusal, and neither the destination
/// file nor a key directory is created.
#[tokio::test]
async fn export_of_a_project_with_no_key_is_the_no_key_refusal_and_makes_none() {
    let home = fixtures::root();
    let out = fixtures::root();
    let dest = out.root().join("k");
    let error = files(home.root())
        .export(export_of("demo", &dest))
        .await
        .unwrap_err();
    assert_eq!(code_of(&error), no_key());
    assert!(!fixtures::fs().exists(&dest).unwrap());
    assert!(!fixtures::fs().exists(&home.root().join("keys")).unwrap());
}

/// A relative or empty key path is refused for export and import, since it would resolve against
/// the daemon's own directory rather than the caller's.
#[tokio::test]
async fn a_relative_path_is_refused_so_it_is_never_the_daemons_directory() {
    let home = fixtures::root();
    store(home.root(), &format!("{KEY}\n"));
    let files = files(home.root());
    let error = files
        .export(v1::ExportSealKeyRequest {
            project: "demo".to_string(),
            path: "k".to_string(),
            request_id: "r".to_string(),
            caller: None,
        })
        .await
        .unwrap_err();
    assert_eq!(code_of(&error), key_file());
    let error = files.import(import_of("demo", "k")).await.unwrap_err();
    assert_eq!(code_of(&error), key_file());
    let error = files.import(import_of("demo", "")).await.unwrap_err();
    assert_eq!(code_of(&error), key_file());
}

/// Importing a key into a project with none installs it, and importing the same key again installs
/// nothing and answers the same key id.
#[tokio::test]
async fn import_installs_a_key_when_the_project_has_none_and_is_a_no_op_after() {
    let home = fixtures::root();
    let src = fixtures::root();
    let file = src.root().join("k");
    put(&file, &format!("{OTHER}\n"));
    let files = files(home.root());
    let first = files
        .import(import_of("demo", &file.display().to_string()))
        .await
        .unwrap();
    assert!(first.installed);
    let second = files
        .import(import_of("demo", &file.display().to_string()))
        .await
        .unwrap();
    assert!(!second.installed);
    assert_eq!(first.key_id, second.key_id);
    assert_eq!(
        read(&ctxloom_sealing::stored_key_path(home.root(), "p-1")).trim(),
        OTHER
    );
}

/// Importing a different key over one the project holds is the conflict refusal and leaves the held
/// key untouched.
#[tokio::test]
async fn import_of_a_different_key_is_the_conflict_refusal_and_keeps_the_key() {
    let home = fixtures::root();
    let src = fixtures::root();
    store(home.root(), &format!("{KEY}\n"));
    let file = src.root().join("k");
    put(&file, &format!("{OTHER}\n"));
    let error = files(home.root())
        .import(import_of("demo", &file.display().to_string()))
        .await
        .unwrap_err();
    assert_eq!(code_of(&error), conflict());
    assert_eq!(
        read(&ctxloom_sealing::stored_key_path(home.root(), "p-1")).trim(),
        KEY
    );
}

/// A key refusal never carries key material, neither the held key nor the offered one, in its debug
/// or display text.
#[tokio::test]
async fn a_refusal_never_carries_the_key() {
    let home = fixtures::root();
    let src = fixtures::root();
    store(home.root(), &format!("{KEY}\n"));
    let file = src.root().join("k");
    put(&file, &format!("{OTHER}\n"));
    let error = files(home.root())
        .import(import_of("demo", &file.display().to_string()))
        .await
        .unwrap_err();
    let said = format!("{error:?} {error}");
    assert!(!said.contains(KEY) && !said.contains(OTHER), "{said}");
}

/// Replacing a project's key installs the named key over the one held (destructive build only).
#[cfg(feature = "purge")]
#[tokio::test]
async fn replace_installs_the_named_key_over_the_one_held() {
    let home = fixtures::root();
    let src = fixtures::root();
    store(home.root(), &format!("{KEY}\n"));
    let file = src.root().join("k");
    put(&file, &format!("{OTHER}\n"));
    let answer = files(home.root())
        .replace(v1::ReplaceSealKeyRequest {
            project: "demo".to_string(),
            path: file.display().to_string(),
            request_id: "r".to_string(),
            caller: None,
        })
        .await
        .unwrap();
    assert!(answer.key_id.starts_with("k-"));
    assert_eq!(
        read(&ctxloom_sealing::stored_key_path(home.root(), "p-1")).trim(),
        OTHER
    );
}
