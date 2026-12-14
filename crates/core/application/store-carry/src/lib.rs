//! The store carry's rewrite. An old store is exported (by the build that wrote it) as JSONL,
//! and a build of the next generation imports that file; angzarr's own steps lift the framework's
//! records (a cover's `domain` to `aggregate`, a command page, a fact's page) and read every
//! stored `Any` as opaque. What they cannot lift is ctxloom's own payloads that changed shape,
//! and those are this crate's: [`retype`] renames each `Any` of an old shape to the frozen
//! type the upcasters read (`ctxloom.sessions.v0.MessageSent`, ...), so the tidemark rules lift
//! it when it is read.
//!
//! - **Every page of those types is retyped.** No payload is stamped, so an old shape cannot
//!   be told from the current one by what it holds. The frozen type is a superset of the
//!   current fields and its step is idempotent on a current-shaped payload (the upcasters'
//!   own tests hold both), so retyping all of them is safe.
//! - **The frozen types hold their enums as plain numbers**, as the old shapes did (a retired
//!   value is no value of the current enum), so an enum the export wrote by name is written
//!   as its number here ([`RewriteError::UnknownEnum`] for a name no build has known).
//! - **Events that changed package are renamed**, no more: an old store holds the project events
//!   and the prompt capture under `ctxloom.sessions.v1`, and the package that holds them now
//!   has the same fields.
//! - **Nothing else changes.** A record, an `Any` of any other type and every key beside the
//!   ones named come back equal; a value already of a frozen type is left as it is.
//! - **Pure.** A JSON value in, one out: no file, no store, no clock.

mod error;

use serde_json::{Map, Value};

#[cfg(any(test, feature = "test-support"))]
pub use error::diagnostic_samples;
pub use error::{RewriteError, EN_US};

/// The key an expanded `Any` names its type by.
const TYPE_KEY: &str = "@type";

/// The retired value of `Delivery`, `DELIVERY_INFORM`: no current enum names it, and the old
/// shape of a message sent as an inform holds it.
const INFORM: (&str, i32) = ("DELIVERY_INFORM", 1);

/// One type and what an old store's pages of it become: the frozen type its old shapes are read
/// as (with the enum fields the frozen type holds as numbers), or, for an event that has left a
/// package, its place in the package that holds it now.
struct Retype {
    from: &'static str,
    to: &'static str,
    enums: &'static [(&'static str, Names)],
}

/// How an enum field's name becomes its number.
type Names = fn(&str) -> Option<i32>;

/// Each type that ever changed shape, the order of nothing.
const RETYPES: &[Retype] = &[
    Retype {
        from: "ctxloom.sessions.v1.MessageSent",
        to: "ctxloom.sessions.v0.MessageSent",
        enums: &[("delivery", delivery), ("face", face)],
    },
    Retype {
        from: "ctxloom.sessions.v1.TitleFailed",
        to: "ctxloom.sessions.v0.TitleFailed",
        enums: &[("kind", title_failure_kind)],
    },
    Retype {
        from: "ctxloom.sessions.v1.SessionMinted",
        to: "ctxloom.sessions.v0.SessionMinted",
        enums: &[("origin", origin)],
    },
    Retype {
        from: "ctxloom.library.v1.TreeObserved",
        to: "ctxloom.library.v0.TreeObserved",
        enums: &[],
    },
    // Events an old store holds under a package they have left: its type URLs are kept verbatim.
    Retype {
        from: "ctxloom.sessions.v1.ProjectNamed",
        to: "ctxloom.projects.v1.ProjectNamed",
        enums: &[],
    },
    Retype {
        from: "ctxloom.sessions.v1.ProjectNameClaimed",
        to: "ctxloom.projects.v1.ProjectNameClaimed",
        enums: &[],
    },
    Retype {
        from: "ctxloom.sessions.v1.PromptSubmitted",
        to: "ctxloom.runs.v1.PromptSubmitted",
        enums: &[],
    },
];

fn delivery(name: &str) -> Option<i32> {
    (name == INFORM.0)
        .then_some(INFORM.1)
        .or_else(|| sessions_proto::v1::Delivery::from_str_name(name).map(i32::from))
}

fn face(name: &str) -> Option<i32> {
    sessions_proto::v1::Face::from_str_name(name).map(i32::from)
}

fn title_failure_kind(name: &str) -> Option<i32> {
    sessions_proto::v1::TitleFailureKind::from_str_name(name).map(i32::from)
}

fn origin(name: &str) -> Option<i32> {
    sessions_proto::v1::Origin::from_str_name(name).map(i32::from)
}

/// `record`, one parsed line of an export (or any value inside one), with every `Any` of a type
/// that changed shape retyped to its frozen type. Everything else is returned as it is.
pub fn retype(record: &Value) -> Result<Value, RewriteError> {
    match record {
        Value::Object(fields) => retype_object(fields).map(Value::Object),
        Value::Array(items) => items
            .iter()
            .map(retype)
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        other => Ok(other.clone()),
    }
}

fn retype_object(fields: &Map<String, Value>) -> Result<Map<String, Value>, RewriteError> {
    let mut carried = Map::new();
    for (key, value) in fields {
        carried.insert(key.clone(), retype(value)?);
    }
    let Some(url) = fields.get(TYPE_KEY).and_then(Value::as_str) else {
        return Ok(carried);
    };
    // The URL's authority is kept as written, empty or not: `/ctxloom.x.v1.T` stays rooted.
    let (prefix, name) = match url.rsplit_once('/') {
        Some((prefix, name)) => (Some(prefix), name),
        None => (None, url),
    };
    let Some(found) = RETYPES.iter().find(|retype| retype.from == name) else {
        return Ok(carried);
    };
    for (field, names) in found.enums {
        if let Some(Value::String(word)) = carried.get(*field) {
            let number = names(word).ok_or_else(|| RewriteError::UnknownEnum {
                message: found.from.to_string(),
                field: (*field).to_string(),
                name: word.clone(),
            })?;
            carried.insert((*field).to_string(), Value::from(number));
        }
    }
    let to = match prefix {
        None => found.to.to_string(),
        Some(prefix) => format!("{prefix}/{}", found.to),
    };
    carried.insert(TYPE_KEY.to_string(), Value::String(to));
    Ok(carried)
}

/// The types retyped and what they become: `(from, to)`, for a test that holds them to the
/// descriptors.
pub fn retyped() -> Vec<(&'static str, &'static str)> {
    RETYPES.iter().map(|r| (r.from, r.to)).collect()
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
