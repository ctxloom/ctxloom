//! The one parse of an id the daemon is given as text: a request id (the
//! key of a write, so a retry is a DUPLICATE) or a stream root (a session's,
//! a run's, an ask's). A malformed id is refused; it is never replaced by the
//! nil UUID, which addresses a stream nobody owns, nor by a fresh id, which
//! turns a retry into a second command.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// An id that is no UUID, or is the nil UUID (never a stream's, never a
/// request's): `id` as it was written.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct IdInvalid {
    pub id: String,
}

impl fmt::Display for IdInvalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for IdInvalid {
    fn code(&self) -> &str {
        code!("id-invalid")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![("id", self.id.as_str().into())]
    }
}

/// `text` as an id: a UUID that is not the nil UUID.
pub fn parse_id(text: &str) -> Result<uuid::Uuid, IdInvalid> {
    match uuid::Uuid::parse_str(text) {
        Ok(id) if !id.is_nil() => Ok(id),
        _ => Err(IdInvalid {
            id: text.to_string(),
        }),
    }
}

/// `text` as a request id: none given (empty) is a fresh id minted for this
/// call alone; one given is [`parse_id`]'s, so a retry under it is the same
/// command.
pub fn request_id(text: &str) -> Result<uuid::Uuid, IdInvalid> {
    if text.is_empty() {
        return Ok(uuid::Uuid::now_v7());
    }
    parse_id(text)
}

#[cfg(test)]
#[path = "ids.test.rs"]
mod tests;
