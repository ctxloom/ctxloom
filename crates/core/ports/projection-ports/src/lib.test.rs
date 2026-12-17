//! The declarations a projector hands its database.

use super::{Cell, Collection, ColumnKind, IndexColumn, Query, Shape, StateType};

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
