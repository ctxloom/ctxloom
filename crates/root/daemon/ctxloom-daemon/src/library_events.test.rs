//! The reader's document: each event with its sequence, each change with
//! its oid, as library_changes.feature reads them.

use angzarr_embedded::v1::{event_page, EventPage};
use angzarr_embedded::Payload;
use library_tree::{
    Change, ChangeFailed, ChangeIntended, ChangeStatus, Intent, IntentSuperseded, LibraryEvent,
    StepApplied, TreeName, TreeObserved,
};
use serde_json::json;

use super::*;

const FILE: &str = "content/bundles/v2/demo/fragments/example.md";

fn page(sequence: u64, event: LibraryEvent) -> EventPage {
    EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
        body: Some(event_page::Body::Event(event.to_any())),
        meta: None,
    }
}

fn change(path: &str, status: ChangeStatus, to: &str) -> Change {
    Change {
        path: path.to_string(),
        status,
        to_oid: to.to_string(),
    }
}

fn observed(changes: Vec<Change>) -> LibraryEvent {
    LibraryEvent::TreeObserved(TreeObserved {
        name: "users/me/library".to_string(),
        changes,
        baseline: false,
    })
}

/// An observed tree prints its sequence and every change with its status (deleted, added,
/// modified) and its oid where it has one.
#[test]
fn an_observation_prints_its_sequence_and_changes() {
    let tree = TreeName::home("brisk-copper-moth").unwrap();
    let doc = document(
        Some(&tree),
        &[page(
            3,
            observed(vec![
                change(FILE, ChangeStatus::Deleted, ""),
                change("lock.yaml", ChangeStatus::Added, "l1"),
                change("remotes.yaml", ChangeStatus::Modified, "r1"),
            ]),
        )],
    );
    assert_eq!(
        doc,
        json!({
            "tree": "users/me/library",
            "events": [{
                "type": "TreeObserved",
                "sequence": 3,
                "baseline": false,
                "changes": [
                    {"path": FILE, "status": "deleted"},
                    {"path": "lock.yaml", "status": "added", "oid": "l1"},
                    {"path": "remotes.yaml", "status": "modified", "oid": "r1"},
                ],
            }],
        })
    );
}

/// A baseline observation keeps its baseline flag and prints an empty change list; it carries no
/// head, no cause and no whole listing.
#[test]
fn a_baseline_observation_prints_its_flag_and_no_git_fields() {
    let LibraryEvent::TreeObserved(mut first) = observed(Vec::new()) else {
        unreachable!()
    };
    first.baseline = true;
    let row = event_row(&page(0, LibraryEvent::TreeObserved(first)), None).unwrap();
    assert!(row.get("in_motion").is_none());
    assert!(row.get("head_before").is_none());
    assert!(row.get("head_after").is_none());
    assert!(row.get("intended").is_none());
    assert_eq!(row["baseline"], json!(true));
    assert_eq!(row["changes"], json!([]));
}

/// An intent, its applied steps, a failure and a supersession each print their request id with the
/// fields the reader needs, a move step as kind, from and to.
#[test]
fn an_intent_and_its_steps_print_their_request() {
    let intended = LibraryEvent::ChangeIntended(ChangeIntended {
        intent: Intent {
            foreign: Vec::new(),
            request_id: "r-1".to_string(),
            verb: "fragment edit".to_string(),
            steps: vec![library_tree::Step {
                replace: None,
                create: None,
                trash: None,
                r#move: Some(library_tree::MovePath {
                    name: String::new(),
                    verb: String::new(),
                    from: "content/bundles/v2/a".to_string(),
                    to: "content/bundles/v2/b".to_string(),
                    to_tree: String::new(),
                    bases: Vec::new(),
                    evidence: library_tree::Evidence {
                        tree_reads: true,
                        plan_rejection: None,
                        builtin: false,
                    },
                }),
                purge: None,
            }],
            base_cause: String::new(),
            done: 0,
        },
    });
    let applied = LibraryEvent::StepApplied(StepApplied {
        request_id: "r-1".to_string(),
        step: 2,
        observed: vec![library_tree::DirtyPath {
            path: "content/bundles/v2/b/bundle.yaml".to_string(),
            oid: "o".to_string(),
        }],
        commit: "c0ffee".to_string(),
        ..Default::default()
    });
    let failed = LibraryEvent::ChangeFailed(ChangeFailed {
        request_id: "r-2".to_string(),
        step: 1,
        ext_err_txt: "denied".to_string(),
    });
    let superseded = LibraryEvent::IntentSuperseded(IntentSuperseded {
        request_id: "r-3".to_string(),
        by_cause: "obs".to_string(),
    });
    let doc = document(
        None,
        &[
            page(1, intended),
            page(2, applied),
            page(3, failed),
            page(4, superseded),
        ],
    );
    assert_eq!(
        doc,
        json!({
            "tree": null,
            "events": [
                {"type": "ChangeIntended", "sequence": 1, "request_id": "r-1", "verb": "fragment edit",
                 "steps": [{"kind": "move", "path": "content/bundles/v2/a",
                            "from": "content/bundles/v2/a", "to": "content/bundles/v2/b"}]},
                {"type": "StepApplied", "sequence": 2, "request_id": "r-1", "step": 2,
                 "observed": [{"path": "content/bundles/v2/b/bundle.yaml", "oid": "o"}],
                 "commit": "c0ffee"},
                {"type": "ChangeFailed", "sequence": 3, "request_id": "r-2", "step": 1},
                {"type": "IntentSuperseded", "sequence": 4, "request_id": "r-3"},
            ],
        })
    );
}

/// A page with no event prints no row, and an event of another domain prints only its type and
/// sequence.
#[test]
fn a_page_with_no_event_is_not_printed_and_another_domains_is_its_type_alone() {
    let empty = EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(0)),
        body: None,
        meta: None,
    };
    assert!(event_row(&empty, None).is_none());
    let other = EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(5)),
        body: Some(event_page::Body::Event(angzarr_embedded::Any {
            type_url: "type.googleapis.com/ctxloom.trust.v1.TrustGranted".to_string(),
            value: Default::default(),
        })),
        meta: None,
    };
    assert_eq!(
        event_row(&other, None),
        Some(json!({"type": "TrustGranted", "sequence": 5}))
    );
}

/// A purge's step prints its kind and the trash slot it removes, the trash path of its request
/// (protos.md section 1.4, G12).
#[test]
fn a_purge_s_step_prints_the_slot_it_removes() {
    let step = library_tree::Step {
        replace: None,
        create: None,
        trash: None,
        r#move: None,
        purge: Some(library_tree::PurgeSlot {
            request_id: "r-0".to_string(),
        }),
    };
    assert_eq!(
        super::step_row(&step),
        json!({"kind": "purge", "path": "state/trash/r-0"})
    );
}

/// A foreign writer's intent lists the other tools' files it writes by path (none named prints no
/// list), and an installed tree prints its request, step, identity, commit and tree (step 10c U10
/// and U4).
#[test]
fn a_foreign_writers_files_print_what_they_name() {
    let intended = LibraryEvent::ChangeIntended(ChangeIntended {
        intent: Intent {
            request_id: "r-1".to_string(),
            verb: "project materialize".to_string(),
            steps: Vec::new(),
            base_cause: String::new(),
            done: 0,
            foreign: vec![
                library_tree::ForeignFile {
                    path: "CLAUDE.md".to_string(),
                    new_oid: "c1".to_string(),
                },
                library_tree::ForeignFile {
                    path: ".mcp.json".to_string(),
                    new_oid: String::new(),
                },
            ],
        },
    });
    let doc = document(None, &[page(1, intended)]);
    assert_eq!(
        doc["events"],
        json!([
            {"type": "ChangeIntended", "sequence": 1, "request_id": "r-1", "verb": "project materialize",
             "steps": [], "foreign": [{"path": "CLAUDE.md"}, {"path": ".mcp.json"}]},
        ])
    );
}

// D-ids-only: the reader prints ids. `--content` asks the version control
// for the bytes of the revision a change was made as.

/// The revisions a fake version control holds: `(revision, path)` to bytes.
struct Revisions(std::collections::BTreeMap<(String, String), Vec<u8>>);

impl Revisions {
    fn holding(revision: &str, path: &str, bytes: &[u8]) -> Revisions {
        Revisions(
            [((revision.to_string(), path.to_string()), bytes.to_vec())]
                .into_iter()
                .collect(),
        )
    }
}

impl Showing for Revisions {
    fn show(&self, revision: &str, path: &str) -> Option<Vec<u8>> {
        self.0
            .get(&(revision.to_string(), path.to_string()))
            .cloned()
    }
}

fn row_of(events: &Value) -> &Value {
    &events["events"][0]
}

/// Without `--content` the reader prints no bytes, whatever the version control holds.
#[test]
fn an_observation_prints_no_bytes_unless_asked() {
    let id = library_tree::content_id(b"body");
    let doc = document(
        None,
        &[page(
            0,
            observed(vec![change(FILE, ChangeStatus::Added, &id)]),
        )],
    );
    assert!(row_of(&doc).get("contents").is_none(), "{doc}");
}

/// An observation names no revision (the outside's changes carry no commit), so asked for
/// content the reader has none to print for it, whatever the version control holds.
#[test]
fn content_is_left_out_of_an_observation_which_names_no_revision() {
    let id = library_tree::content_id(b"body");
    let revisions = Revisions::holding("h-1", FILE, b"body");
    let doc = document_showing(
        None,
        &[page(
            0,
            observed(vec![change(FILE, ChangeStatus::Added, &id)]),
        )],
        &revisions,
    );
    assert!(row_of(&doc).get("contents").is_none(), "{doc}");
}

/// A step the daemon applied prints the bytes of the commit it was recorded as.
#[test]
fn a_step_applied_prints_the_bytes_of_its_commit() {
    let id = library_tree::content_id(b"body");
    let revisions = Revisions::holding("c-9", FILE, b"body");
    let applied = LibraryEvent::StepApplied(StepApplied {
        request_id: "r1".to_string(),
        step: 0,
        observed: vec![library_tree::DirtyPath {
            path: FILE.to_string(),
            oid: id.clone(),
        }],
        name: "users/me/library".to_string(),
        commit: "c-9".to_string(),
        revision_failed: String::new(),
    });
    let doc = document_showing(None, &[page(0, applied)], &revisions);
    assert_eq!(
        row_of(&doc)["contents"],
        json!([{"path": FILE, "content_id": id, "content": "body"}])
    );
}
