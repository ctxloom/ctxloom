//! The holds an upgrade leaves behind are set aside at the daemon's start, said once, coded.

use std::path::PathBuf;
use std::sync::Arc;

use coded_diagnostic::Diagnostic;
use file_system::{Fs, Rooted};
use run_ports::{HeldFact, HeldFacts};
use uuid::Uuid;

use super::{knows, sweep, HoldsSetAside};

fn home() -> PathBuf {
    PathBuf::from(os::host().flavor().from_top("/home/a"))
}

/// A fact held with a book whose page carries a payload of `type_url`.
fn held_fact(id: &str, type_url: &str) -> HeldFact {
    use angzarr_embedded::v1::{FactPage, ReferenceBook};
    let book = ReferenceBook {
        cover: None,
        page: Some(FactPage {
            payload: Some(angzarr_embedded::Any {
                type_url: type_url.to_string(),
                value: Vec::new().into(),
            }),
            ..Default::default()
        }),
    };
    HeldFact::of_book("v0.2.0-abcdef0", "projects/p/sessions/s", id, &book, None)
}

/// The messages this build runs are known, the daemon API's and the domains', each by the package
/// it is in now; a message by the package it was in before it moved is not.
#[test]
fn a_message_is_known_by_the_package_it_is_in_now() {
    assert!(knows("ctxloom.runs.v1.RecordPromptSubmitted"));
    assert!(knows("ctxloom.sessions.v1.SendMessage"));
    // A message the build deleted (the session-name claim) is no longer known.
    assert!(!knows("ctxloom.sessions.names.v1.ClaimName"));
    assert!(knows("ctxloom.v1.SendMessageRequest"));
    assert!(!knows("ctxloom.sessions.v1.ClaimName"));
    assert!(!knows("ctxloom.sessions.v0.MessageSent"));
    assert!(!knows("nowhere.v1.Gone"));
}

/// A hold of an earlier build, naming a type that has since moved, is moved aside whole at the
/// start and said once with its count; a hold of types this build knows stays held, and a second
/// start finds nothing to say.
#[test]
fn a_hold_naming_a_moved_type_is_set_aside_and_counted() {
    let fs: Arc<dyn Fs> = Arc::new(Rooted::temp().unwrap());
    let spool = fact_spool::Spool::at_home(Arc::clone(&fs), &home());
    let (old, current) = (Uuid::from_u128(1), Uuid::from_u128(2));
    spool
        .hold(
            &old,
            held_fact("a", "type.googleapis.com/ctxloom.sessions.v1.ClaimName"),
        )
        .unwrap();
    spool
        .hold(
            &current,
            held_fact(
                "b",
                "type.googleapis.com/ctxloom.runs.v1.RecordPromptSubmitted",
            ),
        )
        .unwrap();
    let said = sweep(&fs, &home(), 1_765_000_000, &knows).unwrap().unwrap();
    assert_eq!((said.files, said.records), (1, 1));
    assert_eq!(said.code(), "ctxloom-daemon-held-unknown-set-aside");
    assert!(fs
        .exists(&spool.dir().join(format!("{old}.held.unknown-1765000000")))
        .unwrap());
    assert_eq!(spool.sessions().unwrap(), [current]);
    assert_eq!(sweep(&fs, &home(), 1_765_000_001, &knows).unwrap(), None);
}

/// With no hold at all there is nothing to set aside and nothing is made.
#[test]
fn a_home_with_no_holds_sets_nothing_aside() {
    let fs: Arc<dyn Fs> = Arc::new(Rooted::temp().unwrap());
    assert_eq!(sweep(&fs, &home(), 1, &knows).unwrap(), None);
    assert!(!fs.exists(&home().join("held")).unwrap());
}

/// The coded message carries the count and the directory the holds were moved within.
#[test]
fn the_message_names_the_count_and_the_directory() {
    let said = HoldsSetAside {
        files: 2,
        records: 7,
        dir: "/h/held".to_string(),
    };
    let args = said.args();
    assert!(args.iter().any(|(name, _)| *name == "files"));
    assert!(args.iter().any(|(name, _)| *name == "records"));
    assert!(args.iter().any(|(name, _)| *name == "dir"));
}
