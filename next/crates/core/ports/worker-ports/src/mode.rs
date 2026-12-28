//! What a role's own settings say of the program's permission prompts. The words are the program's own, so the reading is its
//! adapter's and is handed in from the composition root; this is the type of its answer.

/// The permission mode that a role's settings name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The settings name no mode: the program asks.
    Unset,
    /// A mode in which the program asks for what is not allowed.
    Asks,
    /// A mode in which the program asks nothing and acts.
    NoPrompts,
    /// A mode that this host does not support (the program denies instead of asking).
    Unsupported(String),
    /// A mode the program does not have; `allowed` are the ones it has.
    Unknown { allowed: Vec<String> },
}

/// The program's reading of a role's settings text.
pub type ModeReader = fn(Option<&str>) -> Mode;
