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

/// The fully-qualified proto type name of an aggregate's state that a projector stores as bytes,
/// read from its generated type (never written by hand), so a change of that aggregate's fold,
/// which moves the state to a package of its own, is a change of the declaration.
#[derive(Clone, Copy)]
pub struct StateType(pub fn() -> String);

impl StateType {
    /// The type's fully-qualified name.
    pub fn name(&self) -> String {
        (self.0)()
    }
}

impl std::fmt::Debug for StateType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("StateType").field(&self.name()).finish()
    }
}

impl PartialEq for StateType {
    fn eq(&self, other: &StateType) -> bool {
        self.name() == other.name()
    }
}

impl Eq for StateType {}

/// A projector's whole declaration. `schema` is its generation: bumping it
/// (or any change to `collections` or `state_types`) clears the database.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub schema: u32,
    pub collections: &'static [Collection],
    /// The state types of the aggregates whose state the projector stores as proto bytes.
    pub state_types: &'static [StateType],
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
        for state in self.state_types {
            text.push_str(&format!(";state={}", state.name()));
        }
        text
    }
}
