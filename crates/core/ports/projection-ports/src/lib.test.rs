//! The declarations a projector hands its database.

use super::{
    Adopted, Cell, Collection, ColumnKind, Commit, Doc, IndexColumn, MemoryProjection, Op,
    Projection, Query, Shape, StateType, StreamMark,
};

const OWED: Collection = Collection {
    name: "owed",
    index: &[IndexColumn {
        name: "sequence",
        kind: ColumnKind::Integer,
    }],
};

const SHAPE: Shape = Shape {
    schema: 1,
    collections: &[OWED],
    state_types: &[],
};

/// A declaration's fingerprint changes with the schema generation and with
/// every collection and column, so any change clears the database.
#[test]
fn test_fingerprint_changes_with_the_schema_and_the_collections() {
    let bumped = Shape { schema: 2, ..SHAPE };
    let wider = Shape {
        schema: 1,
        state_types: &[],
        collections: &[Collection {
            name: "owed",
            index: &[
                IndexColumn {
                    name: "sequence",
                    kind: ColumnKind::Integer,
                },
                IndexColumn {
                    name: "run",
                    kind: ColumnKind::Text,
                },
            ],
        }],
    };
    assert_ne!(SHAPE.fingerprint(), bumped.fingerprint());
    assert_ne!(SHAPE.fingerprint(), wider.fingerprint());
    assert_eq!(SHAPE.fingerprint(), SHAPE.fingerprint());
}

/// A cell knows the column type it fits, and a shape finds its collections.
#[test]
fn test_a_cell_names_its_kind_and_a_shape_finds_its_collection() {
    assert_eq!(Cell::Integer(3).kind(), ColumnKind::Integer);
    assert_eq!(Cell::Text("a".into()).kind(), ColumnKind::Text);
    assert!(SHAPE.collection("owed").is_some());
    assert!(SHAPE.collection("nothing").is_none());
}

/// A query is built up from "every document" by narrowing and ordering.
#[test]
fn test_a_query_narrows_and_orders() {
    let query = Query::all("owed")
        .whose("run", Cell::Text("r".into()))
        .past("sequence", 4)
        .ordered_by("sequence");
    assert_eq!(query.collection, "owed");
    assert_eq!(query.equals, vec![("run", Cell::Text("r".into()))]);
    assert_eq!(query.after, Some(("sequence", 4)));
    assert_eq!(query.order, Some("sequence"));
}

fn first_state() -> String {
    "ctxloom.example.state.v1.First".to_string()
}

fn second_state() -> String {
    "ctxloom.example.state.v2.First".to_string()
}

/// A declaration that stores an aggregate's state names the state's type, and a different type
/// (a state package bumped by a change of the fold) is a different fingerprint.
#[test]
fn test_fingerprint_changes_with_the_state_type_it_stores() {
    const FIRST: &[StateType] = &[StateType(first_state)];
    const SECOND: &[StateType] = &[StateType(second_state)];
    let first = Shape {
        state_types: FIRST,
        ..SHAPE
    };
    let second = Shape {
        state_types: SECOND,
        ..SHAPE
    };
    assert_ne!(first.fingerprint(), SHAPE.fingerprint());
    assert_ne!(first.fingerprint(), second.fingerprint());
    assert!(first
        .fingerprint()
        .contains("ctxloom.example.state.v1.First"));
    assert_eq!(first.fingerprint(), first.fingerprint());
}

fn held(run: &str) -> Doc {
    Doc {
        collection: "owed",
        key: run.to_string(),
        index: vec![Cell::Integer(1)],
        body: run.as_bytes().to_vec(),
    }
}

fn mark_of(root: u8, next: u64) -> StreamMark {
    StreamMark {
        domain: "runs".to_string(),
        root: vec![root; 16],
        edition: None,
        next,
        at: None,
    }
}

/// A projection that holds rows and marks under the store `identity`.
fn folded_from(identity: &[u8]) -> MemoryProjection {
    let projection = MemoryProjection::new(SHAPE);
    assert_eq!(projection.adopt(identity).unwrap(), Adopted::Kept);
    projection
        .commit(Commit {
            ops: vec![Op::Put(held("a")), Op::Put(held("b"))],
            mark: Some(mark_of(1, 3)),
        })
        .unwrap();
    projection
}

/// A projection opened over the store it was folded from keeps its rows and marks.
#[test]
fn test_adopting_the_same_store_keeps_what_the_projection_holds() {
    let projection = folded_from(&[7; 16]);
    assert_eq!(projection.adopt(&[7; 16]).unwrap(), Adopted::Kept);
    let loaded = projection.load().unwrap();
    assert_eq!(loaded.docs.len(), 2);
    assert_eq!(loaded.marks, vec![mark_of(1, 3)]);
}

/// A projection opened over a store with another identity (the history under it was replaced)
/// is cleared, documents and marks both, and takes the new identity: it refolds from nothing.
#[test]
fn test_adopting_another_store_clears_every_document_and_mark() {
    let projection = folded_from(&[7; 16]);
    assert_eq!(projection.adopt(&[8; 16]).unwrap(), Adopted::Cleared);
    let loaded = projection.load().unwrap();
    assert!(
        loaded.docs.is_empty() && loaded.marks.is_empty(),
        "{loaded:?}"
    );
    assert_eq!(
        projection.adopt(&[8; 16]).unwrap(),
        Adopted::Kept,
        "the new identity is the one it holds now"
    );
}

/// Rows no store ever stamped (made before projections kept an identity) belong to no known
/// store: adopting one clears them.
#[test]
fn test_adopting_a_store_clears_rows_no_store_stamped() {
    let projection = MemoryProjection::new(SHAPE);
    projection
        .commit(Commit {
            ops: vec![Op::Put(held("a"))],
            mark: Some(mark_of(1, 1)),
        })
        .unwrap();
    assert_eq!(projection.adopt(&[7; 16]).unwrap(), Adopted::Cleared);
    assert!(projection.load().unwrap().docs.is_empty());
}

/// A clear removes every document and mark and keeps the identity it was stamped with.
#[test]
fn test_a_clear_removes_every_document_and_mark_and_keeps_the_identity() {
    let projection = folded_from(&[7; 16]);
    projection.clear().unwrap();
    let loaded = projection.load().unwrap();
    assert!(loaded.docs.is_empty() && loaded.marks.is_empty());
    assert_eq!(projection.adopt(&[7; 16]).unwrap(), Adopted::Kept);
}

/// An unmark in a commit removes that stream's mark with the commit's other changes, and only
/// that stream's.
#[test]
fn test_an_unmark_removes_one_streams_mark_in_the_commit() {
    let projection = folded_from(&[7; 16]);
    projection
        .commit(Commit {
            ops: vec![Op::Put(held("c"))],
            mark: Some(mark_of(2, 5)),
        })
        .unwrap();
    projection
        .commit(Commit {
            ops: vec![
                Op::Delete {
                    collection: "owed",
                    key: "a".to_string(),
                },
                Op::Unmark {
                    domain: "runs".to_string(),
                    root: vec![1; 16],
                    edition: None,
                },
            ],
            mark: None,
        })
        .unwrap();
    assert_eq!(projection.marks().unwrap(), vec![mark_of(2, 5)]);
    let keys: Vec<String> = projection
        .load()
        .unwrap()
        .docs
        .into_iter()
        .map(|doc| doc.key)
        .collect();
    assert_eq!(keys, ["b", "c"]);
}
