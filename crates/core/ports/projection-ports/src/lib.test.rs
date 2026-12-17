//! The declarations a projector hands its database.

use super::{Cell, Collection, ColumnKind, IndexColumn, Query, Shape};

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
};

/// A declaration's fingerprint changes with the schema generation and with
/// every collection and column, so any change clears the database.
#[test]
fn test_fingerprint_changes_with_the_schema_and_the_collections() {
    let bumped = Shape { schema: 2, ..SHAPE };
    let wider = Shape {
        schema: 1,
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
