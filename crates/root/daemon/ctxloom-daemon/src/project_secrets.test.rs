use std::any::Any;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use file_system::Perms;
use run_ports::{KeyInfo, KeySet, ProjectEvidence, ProjectFacts, ProjectSecrets, SealingError};

use super::{Cached, Registered};
use crate::fixtures;

/// Counts how often its keys are read, and makes a distinct set each time.
struct Reading(AtomicUsize);

impl ProjectSecrets for Reading {
    fn key_set(&self, _: &str, _: &ProjectEvidence) -> Result<KeySet, SealingError> {
        let n = self.0.fetch_add(1, Ordering::SeqCst);
        let material: Arc<dyn Any + Send + Sync> = Arc::new(());
        Ok(KeySet::new(
            KeyInfo {
                id: format!("k-{n}"),
                fingerprint: String::new(),
            },
            Vec::new(),
            material,
        ))
    }
}

fn write_key(home: &Path, text: &str) {
    let path = ctxloom_sealing::stored_key_path(home, "p-1");
    let fs = fixtures::fs();
    fs.create_dir_all(path.parent().unwrap(), os::Mode::from_bits(0o700))
        .unwrap();
    fs.write_atomic(
        &path,
        text.as_bytes(),
        Perms::Exact(os::Mode::from_bits(0o600)),
    )
    .unwrap();
}

// The memo's stamp is the stored key file's: a key replaced by hand while the
// daemon runs is read again; a project's `.env` plays no part.
#[test]
fn the_key_memo_rereads_a_key_replaced_by_hand() {
    let home = fixtures::root();
    write_key(home.root(), "a");
    let inner = Arc::new(Reading(AtomicUsize::new(0)));
    let cached = Cached::new(
        fixtures::fs(),
        Arc::clone(&inner) as Arc<dyn ProjectSecrets>,
        home.root(),
    );
    let evidence = ProjectEvidence {
        project_id: "p-1".to_string(),
    };
    let first = cached.key_set("demo", &evidence).unwrap();
    assert_eq!(
        cached.key_set("demo", &evidence).unwrap().current(),
        first.current(),
        "the same set, read once"
    );
    assert_eq!(inner.0.load(Ordering::SeqCst), 1);
    write_key(home.root(), "a-longer-value");
    cached.key_set("demo", &evidence).unwrap();
    assert_eq!(
        inner.0.load(Ordering::SeqCst),
        2,
        "a changed key file reads again"
    );
}

#[test]
fn a_project_the_daemon_has_not_registered_has_no_evidence() {
    let registered = Registered {
        index: session_index::SessionIndexes::default(),
    };
    assert_eq!(registered.evidence("calm-otter"), None);
}
