//! What a projector declares of its database: collections, their index
//! columns, and the schema generation whose change clears it.

/// The type of an index column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnKind {
    Text,
    Integer,
}

/// One column a query filters and orders on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndexColumn {
    pub name: &'static str,
    pub kind: ColumnKind,
}

/// A set of documents under text keys, with the index columns they carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Collection {
    pub name: &'static str,
    pub index: &'static [IndexColumn],
}

/// One index value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cell {
    Text(String),
    Integer(i64),
}

impl Cell {
    /// The column type this value fits.
    pub fn kind(&self) -> ColumnKind {
        match self {
            Cell::Text(_) => ColumnKind::Text,
            Cell::Integer(_) => ColumnKind::Integer,
        }
    }
}

/// A projector's whole declaration. `schema` is its generation: bumping it
/// (or any change to `collections`) clears the database.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub schema: u32,
    pub collections: &'static [Collection],
}

impl Shape {
    /// The collection named `name`.
    pub fn collection(&self, name: &str) -> Option<&Collection> {
        self.collections
            .iter()
            .find(|collection| collection.name == name)
    }

    /// A text that differs whenever the declaration does: what the database
    /// records of the shape it was made for.
    pub fn fingerprint(&self) -> String {
        let mut text = format!("schema={}", self.schema);
        for collection in self.collections {
            text.push_str(&format!(";{}(", collection.name));
            for column in collection.index {
                text.push_str(&format!("{}:{:?},", column.name, column.kind));
            }
            text.push(')');
        }
        text
    }
}
