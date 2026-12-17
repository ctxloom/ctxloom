//! One projector's SQLite file: documents and the stream mark commit together,
//! survive a reopen, and are cleared when their shape changes.

use std::path::Path;

use file_system::{Fs, Rooted};
use projection_ports::{
    Adopted, Cell, Collection, ColumnKind, Commit, Doc, IndexColumn, Op, Projection,
    ProjectionError, Query, Shape, StateType, StreamMark,
};

use super::SqliteProjection;

const DIR: &str = "/home/u/.ctxloom/projections";

const OWED: Collection = Collection {
    name: "owed",
    index: &[
        IndexColumn {
            name: "run",
            kind: ColumnKind::Text,
        },
        IndexColumn {
            name: "sequence",
            kind: ColumnKind::Integer,
        },
    ],
};

const SHAPE: Shape = Shape {
    schema: 1,
    collections: &[OWED],
    state_types: &[],
};

fn open(fs: &Rooted) -> SqliteProjection {
    SqliteProjection::open(fs, Path::new(DIR), "feed", SHAPE).unwrap()
}

fn owed(run: &str, sequence: i64, body: &str) -> Doc {
    Doc {
        collection: "owed",
        key: format!("{run}/{sequence}"),
        index: vec![Cell::Text(run.to_string()), Cell::Integer(sequence)],
        body: body.as_bytes().to_vec(),
    }
}

fn mark(next: u64) -> StreamMark {
    StreamMark {
        domain: "runs".to_string(),
        root: vec![7; 16],
        edition: None,
        next,
        at: Some((1_700_000_000, 5)),
    }
}

fn put(doc: Doc) -> Op {
    Op::Put(doc)
}

/// A fresh projection is one file under its directory, and holds nothing.
#[test]
fn test_open_makes_the_file_and_holds_nothing() {
    let fs = Rooted::temp().unwrap();
    let projection = open(&fs);
    assert!(fs.exists(Path::new(&format!("{DIR}/feed.db"))).unwrap());
    let loaded = projection.load().unwrap();
    assert!(loaded.docs.is_empty() && loaded.marks.is_empty());
    assert!(!projection.was_cleared());
}

/// What a commit holds, documents and mark, is there after the projection is
/// closed and opened again: the position a restart resumes from.
#[test]
fn test_a_commit_survives_a_reopen_with_its_mark() {
    let fs = Rooted::temp().unwrap();
    let projection = open(&fs);
    projection
        .commit(Commit {
            ops: vec![put(owed("r1", 3, "turn"))],
            mark: Some(mark(4)),
        })
        .unwrap();
    drop(projection);

    let projection = open(&fs);
    let loaded = projection.load().unwrap();
    assert_eq!(loaded.docs, vec![owed("r1", 3, "turn")]);
    assert_eq!(loaded.marks, vec![mark(4)]);
    assert!(!projection.was_cleared());
}

/// A later commit moves the stream's mark and replaces a document of the same
/// key, leaving one of each.
#[test]
fn test_a_later_commit_moves_the_mark_and_replaces_the_document() {
    let fs = Rooted::temp().unwrap();
    let projection = open(&fs);
    for (body, next) in [("first", 1), ("second", 2)] {
        projection
            .commit(Commit {
                ops: vec![put(owed("r1", 0, body))],
                mark: Some(mark(next)),
            })
            .unwrap();
    }
    let loaded = projection.load().unwrap();
    assert_eq!(loaded.docs, vec![owed("r1", 0, "second")]);
    assert_eq!(loaded.marks, vec![mark(2)]);
}

/// A commit with a bad op commits nothing: the documents before it and the
/// mark are not kept (the view and its position move together or not at all).
#[test]
fn test_a_failed_commit_leaves_the_documents_and_the_mark_as_they_were() {
    let fs = Rooted::temp().unwrap();
    let projection = open(&fs);
    projection
        .commit(Commit {
            ops: vec![put(owed("r1", 0, "kept"))],
            mark: Some(mark(1)),
        })
        .unwrap();
    let refused = projection.commit(Commit {
        ops: vec![
            put(owed("r1", 1, "lost")),
            Op::Delete {
                collection: "undeclared",
                key: "x".to_string(),
            },
        ],
        mark: Some(mark(2)),
    });
    assert!(matches!(refused, Err(ProjectionError::Undeclared { .. })));
    let loaded = projection.load().unwrap();
    assert_eq!(loaded.docs, vec![owed("r1", 0, "kept")]);
    assert_eq!(loaded.marks, vec![mark(1)]);
}

/// A document whose index cells do not fit its collection is refused, whole.
#[test]
fn test_a_document_that_does_not_fit_its_collection_is_refused() {
    let fs = Rooted::temp().unwrap();
    let projection = open(&fs);
    let mut wrong = owed("r1", 0, "x");
    wrong.index = vec![Cell::Integer(1), Cell::Integer(2)];
    let refused = projection.commit(Commit {
        ops: vec![put(wrong)],
        mark: Some(mark(1)),
    });
    assert!(matches!(refused, Err(ProjectionError::Malformed { .. })));
    assert!(projection.load().unwrap().marks.is_empty());
}

/// Delete takes one document, and delete-where every document of a column's
/// value (a stream's rows, forgotten at its tombstone).
#[test]
fn test_delete_and_delete_where_forget_documents() {
    let fs = Rooted::temp().unwrap();
    let projection = open(&fs);
    projection
        .commit(Commit {
            ops: vec![
                put(owed("r1", 0, "a")),
                put(owed("r1", 1, "b")),
                put(owed("r2", 0, "c")),
            ],
            mark: None,
        })
        .unwrap();
    projection
        .commit(Commit {
            ops: vec![Op::Delete {
                collection: "owed",
                key: "r1/0".to_string(),
            }],
            mark: None,
        })
        .unwrap();
    assert_eq!(
        projection
            .query(&Query::all("owed").whose("run", Cell::Text("r1".into())))
            .unwrap(),
        vec![owed("r1", 1, "b")]
    );
    projection
        .commit(Commit {
            ops: vec![Op::DeleteWhere {
                collection: "owed",
                column: "run",
                equals: Cell::Text("r1".into()),
            }],
            mark: None,
        })
        .unwrap();
    assert_eq!(projection.load().unwrap().docs, vec![owed("r2", 0, "c")]);
}

/// A query filters on index columns, past a value, and orders by a column.
#[test]
fn test_a_query_filters_past_a_value_and_orders() {
    let fs = Rooted::temp().unwrap();
    let projection = open(&fs);
    projection
        .commit(Commit {
            ops: vec![
                put(owed("r1", 9, "nine")),
                put(owed("r1", 2, "two")),
                put(owed("r1", 5, "five")),
                put(owed("r2", 7, "other")),
            ],
            mark: None,
        })
        .unwrap();
    let query = Query::all("owed")
        .whose("run", Cell::Text("r1".into()))
        .past("sequence", 2)
        .ordered_by("sequence");
    let bodies: Vec<_> = projection
        .query(&query)
        .unwrap()
        .into_iter()
        .map(|doc| String::from_utf8(doc.body).unwrap())
        .collect();
    assert_eq!(bodies, ["five", "nine"]);
    let undeclared = Query::all("owed").whose("nothing", Cell::Integer(1));
    assert!(matches!(
        projection.query(&undeclared),
        Err(ProjectionError::Undeclared { .. })
    ));
}

/// A shape change (a new schema generation) clears the file: the documents and
/// the marks go, and the projector refolds from the event store. Nothing is
/// upcast.
#[test]
fn test_a_changed_shape_clears_the_documents_and_the_marks() {
    let fs = Rooted::temp().unwrap();
    let projection = open(&fs);
    projection
        .commit(Commit {
            ops: vec![put(owed("r1", 0, "old"))],
            mark: Some(mark(1)),
        })
        .unwrap();
    drop(projection);

    let bumped = Shape { schema: 2, ..SHAPE };
    let projection = SqliteProjection::open(&fs, Path::new(DIR), "feed", bumped).unwrap();
    assert!(projection.was_cleared());
    let loaded = projection.load().unwrap();
    assert!(loaded.docs.is_empty() && loaded.marks.is_empty());
    // And it is a working projection of the new shape.
    projection
        .commit(Commit {
            ops: vec![put(owed("r1", 0, "new"))],
            mark: Some(mark(1)),
        })
        .unwrap();
    drop(projection);
    let again = SqliteProjection::open(&fs, Path::new(DIR), "feed", bumped).unwrap();
    assert!(!again.was_cleared(), "the new shape is stamped");
    assert_eq!(again.load().unwrap().docs, vec![owed("r1", 0, "new")]);
}

/// A file that is not a database is set aside (renamed, not deleted) and a new
/// one made: derived data is rebuilt, never refused.
#[test]
fn test_an_unreadable_file_is_set_aside_and_the_projection_cleared() {
    let fs = Rooted::temp().unwrap();
    fs.create_dir_all(Path::new(DIR), os::Mode::from_bits(0o700))
        .unwrap();
    let file = format!("{DIR}/feed.db");
    fs.write_atomic(
        Path::new(&file),
        &[0x42; 4096],
        file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .unwrap();

    let projection = open(&fs);
    assert!(projection.was_cleared());
    assert!(projection.load().unwrap().docs.is_empty());
    assert!(fs
        .exists(Path::new(&format!("{file}.discarded-1")))
        .unwrap());
}

/// Two projections of different names are two files, each its own.
#[test]
fn test_each_projector_has_a_file_of_its_own() {
    let fs = Rooted::temp().unwrap();
    let feed = open(&fs);
    let other = SqliteProjection::open(&fs, Path::new(DIR), "messages", SHAPE).unwrap();
    feed.commit(Commit {
        ops: vec![put(owed("r1", 0, "a"))],
        mark: None,
    })
    .unwrap();
    assert!(other.load().unwrap().docs.is_empty());
    assert!(fs.exists(Path::new(&format!("{DIR}/messages.db"))).unwrap());
}

/// A call from inside an async worker neither panics nor nests a runtime.
#[tokio::test]
async fn test_a_call_from_an_async_task_blocks_without_nesting_a_runtime() {
    let fs = Rooted::temp().unwrap();
    let projection = open(&fs);
    projection
        .commit(Commit {
            ops: vec![put(owed("r1", 0, "a"))],
            mark: Some(mark(1)),
        })
        .unwrap();
    assert_eq!(projection.load().unwrap().docs.len(), 1);
}

fn state_v1() -> String {
    "ctxloom.example.state.v1.Thing".to_string()
}

fn state_v2() -> String {
    "ctxloom.example.state.v2.Thing".to_string()
}

/// A projection that stores an aggregate's state is cleared at open when the state type it was
/// made for is not the one now declared (the state package moved with a change of the fold), and
/// kept when it is the same: the projector refolds, nothing is upcast.
#[test]
fn test_a_projection_made_for_another_state_type_is_cleared_at_open() {
    const V1: &[StateType] = &[StateType(state_v1)];
    const V2: &[StateType] = &[StateType(state_v2)];
    let fs = Rooted::temp().unwrap();
    let before = Shape {
        state_types: V1,
        ..SHAPE
    };
    let after = Shape {
        state_types: V2,
        ..SHAPE
    };
    let projection = SqliteProjection::open(&fs, Path::new(DIR), "feed", before).unwrap();
    projection
        .commit(Commit {
            ops: vec![put(owed("r1", 0, "old"))],
            mark: Some(mark(1)),
        })
        .unwrap();
    drop(projection);

    let same = SqliteProjection::open(&fs, Path::new(DIR), "feed", before).unwrap();
    assert!(!same.was_cleared(), "the same state type is kept");
    assert_eq!(same.load().unwrap().docs.len(), 1);
    drop(same);

    let moved = SqliteProjection::open(&fs, Path::new(DIR), "feed", after).unwrap();
    assert!(moved.was_cleared());
    let loaded = moved.load().unwrap();
    assert!(loaded.docs.is_empty() && loaded.marks.is_empty());
}

/// A file folded from one store and opened again over the SAME store keeps its rows and marks:
/// the identity it was stamped with is in the file, so it survives the reopen.
#[test]
fn test_the_identity_survives_a_reopen_and_the_same_store_keeps_the_rows() {
    let fs = Rooted::temp().unwrap();
    let projection = open(&fs);
    assert_eq!(projection.adopt(&[7; 16]).unwrap(), Adopted::Kept);
    projection
        .commit(Commit {
            ops: vec![put(owed("r1", 3, "turn"))],
            mark: Some(mark(4)),
        })
        .unwrap();
    drop(projection);

    let projection = open(&fs);
    assert_eq!(projection.adopt(&[7; 16]).unwrap(), Adopted::Kept);
    let loaded = projection.load().unwrap();
    assert_eq!(loaded.docs, vec![owed("r1", 3, "turn")]);
    assert_eq!(loaded.marks, vec![mark(4)]);
}

/// A file opened over a store with another identity (the history under it was replaced) is
/// cleared, documents and marks, and stamped with the new identity: it refolds from nothing.
#[test]
fn test_a_file_opened_over_another_store_is_cleared_and_restamped() {
    let fs = Rooted::temp().unwrap();
    let projection = open(&fs);
    projection.adopt(&[7; 16]).unwrap();
    projection
        .commit(Commit {
            ops: vec![put(owed("r1", 3, "turn"))],
            mark: Some(mark(4)),
        })
        .unwrap();
    drop(projection);

    let projection = open(&fs);
    assert_eq!(projection.adopt(&[8; 16]).unwrap(), Adopted::Cleared);
    let loaded = projection.load().unwrap();
    assert!(
        loaded.docs.is_empty() && loaded.marks.is_empty(),
        "{loaded:?}"
    );
    drop(projection);

    let projection = open(&fs);
    assert_eq!(
        projection.adopt(&[8; 16]).unwrap(),
        Adopted::Kept,
        "the new identity is the file's now"
    );
}

/// Rows in a file no store ever stamped (a build before projections kept an identity made it)
/// belong to no known store: adopting one clears them; an empty unstamped file is just stamped.
#[test]
fn test_a_file_no_store_stamped_is_cleared_only_if_it_holds_rows() {
    let fs = Rooted::temp().unwrap();
    let projection = open(&fs);
    projection
        .commit(Commit {
            ops: vec![put(owed("r1", 3, "turn"))],
            mark: Some(mark(4)),
        })
        .unwrap();
    assert_eq!(projection.adopt(&[7; 16]).unwrap(), Adopted::Cleared);
    assert!(projection.load().unwrap().docs.is_empty());

    let empty = Rooted::temp().unwrap();
    assert_eq!(open(&empty).adopt(&[7; 16]).unwrap(), Adopted::Kept);
}

/// A clear removes every document and mark from the file and keeps its identity.
#[test]
fn test_a_clear_empties_the_file_and_keeps_its_identity() {
    let fs = Rooted::temp().unwrap();
    let projection = open(&fs);
    projection.adopt(&[7; 16]).unwrap();
    projection
        .commit(Commit {
            ops: vec![put(owed("r1", 3, "turn")), put(owed("r2", 4, "turn"))],
            mark: Some(mark(5)),
        })
        .unwrap();
    projection.clear().unwrap();
    let loaded = projection.load().unwrap();
    assert!(loaded.docs.is_empty() && loaded.marks.is_empty());
    assert_eq!(projection.adopt(&[7; 16]).unwrap(), Adopted::Kept);
}

/// An unmark removes one stream's mark in the same transaction as the commit's documents.
#[test]
fn test_an_unmark_removes_one_streams_mark_with_the_commits_documents() {
    let fs = Rooted::temp().unwrap();
    let projection = open(&fs);
    let other = StreamMark {
        root: vec![9; 16],
        ..mark(2)
    };
    projection
        .commit(Commit {
            ops: vec![put(owed("r1", 3, "turn"))],
            mark: Some(mark(4)),
        })
        .unwrap();
    projection
        .commit(Commit {
            ops: Vec::new(),
            mark: Some(other.clone()),
        })
        .unwrap();
    projection
        .commit(Commit {
            ops: vec![
                Op::Delete {
                    collection: "owed",
                    key: "r1/3".to_string(),
                },
                Op::Unmark {
                    domain: "runs".to_string(),
                    root: vec![7; 16],
                    edition: None,
                },
            ],
            mark: None,
        })
        .unwrap();
    assert_eq!(projection.marks().unwrap(), vec![other]);
    assert!(projection.load().unwrap().docs.is_empty());
}
