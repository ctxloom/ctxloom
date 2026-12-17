//! What a projection refuses with. Its codes are this crate's.

use coded_diagnostic::{code, Arg, Diagnostic};

/// Why a projection call failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectionError {
    /// The database could not be opened, read or written.
    Unavailable {
        projection: String,
        ext_err_txt: String,
    },
    /// A call named a collection or index column the shape does not declare.
    Undeclared {
        projection: String,
        collection: String,
        column: String,
    },
    /// A document does not fit its collection's declaration (the wrong number
    /// or kinds of index cells).
    Malformed {
        projection: String,
        collection: String,
        ext_err_txt: String,
    },
    /// A stored row holds what no write of this build makes.
    Corrupt {
        projection: String,
        ext_err_txt: String,
    },
}

impl std::fmt::Display for ProjectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for ProjectionError {}

impl Diagnostic for ProjectionError {
    fn code(&self) -> &str {
        match self {
            ProjectionError::Unavailable { .. } => code!("unavailable"),
            ProjectionError::Undeclared { .. } => code!("undeclared"),
            ProjectionError::Malformed { .. } => code!("malformed"),
            ProjectionError::Corrupt { .. } => code!("corrupt"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ProjectionError::Unavailable {
                projection,
                ext_err_txt,
            }
            | ProjectionError::Corrupt {
                projection,
                ext_err_txt,
            } => vec![
                ("projection", projection.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
            ProjectionError::Undeclared {
                projection,
                collection,
                column,
            } => vec![
                ("projection", projection.as_str().into()),
                ("collection", collection.as_str().into()),
                ("column", column.as_str().into()),
            ],
            ProjectionError::Malformed {
                projection,
                collection,
                ext_err_txt,
            } => vec![
                ("projection", projection.as_str().into()),
                ("collection", collection.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
        }
    }
}
