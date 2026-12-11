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

fn write_key(home: &Path, id: &str, text: &str) {
    let path = ctxloom_sealing::stored_key_path(home, id);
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

/// The key memo is stamped by a digest of the stored key file's bytes, so a key replaced by hand
/// while the daemon runs is read again even at the same length.
#[test]
fn the_key_memo_rereads_a_key_replaced_by_hand() {
    let home = fixtures::root();
    write_key(home.root(), "p-1", "aaaa");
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
    write_key(home.root(), "p-1", "bbbb");
    cached.key_set("demo", &evidence).unwrap();
    assert_eq!(
        inner.0.load(Ordering::SeqCst),
        2,
        "a replacement of the same length reads again"
    );
}

/// Two projects share one memo but never a key set: each project's keys are read once and kept
/// apart.
#[test]
fn two_projects_share_a_memo_and_never_a_key_set() {
    let home = fixtures::root();
    write_key(home.root(), "p-1", "aaaa");
    write_key(home.root(), "p-2", "aaaa");
    let inner = Arc::new(Reading(AtomicUsize::new(0)));
    let cached = Cached::new(
        fixtures::fs(),
        Arc::clone(&inner) as Arc<dyn ProjectSecrets>,
        home.root(),
    );
    let of = |id: &str| ProjectEvidence {
        project_id: id.to_string(),
    };
    let one = cached.key_set("one", &of("p-1")).unwrap();
    let two = cached.key_set("two", &of("p-2")).unwrap();
    assert_ne!(one.current(), two.current());
    assert_eq!(
        cached.key_set("one", &of("p-1")).unwrap().current(),
        one.current()
    );
    assert_eq!(
        cached.key_set("two", &of("p-2")).unwrap().current(),
        two.current()
    );
    assert_eq!(inner.0.load(Ordering::SeqCst), 2, "one read each");
}

/// A project the daemon has not registered yields no evidence for its keys.
#[test]
fn a_project_the_daemon_has_not_registered_has_no_evidence() {
    let registered = Registered {
        index: session_index::SessionIndexes::default(),
    };
    assert_eq!(registered.evidence("calm-otter"), None);
}
