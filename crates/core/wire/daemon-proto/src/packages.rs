//! The `ctxloom-api` header's text: the proto packages a client offers a
//! daemon, and the ones the daemon agrees on, as an HTTP list field (RFC 9110
//! section 5.6.1), negotiated as content negotiation is (section 12).
//!
//! ```text
//! ctxloom-api = package *( OWS "," OWS package )
//! package     = family ".v" 1*DIGIT                ; ctxloom.v1, ctxloom.sessions.v1
//! family      = "ctxloom" *( "." 1*( lower / DIGIT / "_" ) )
//! ```
//!
//! An offer names at most one package per family: a family named twice does
//! not read. Order carries no meaning. A value that is absent or blank names
//! no package.

use std::fmt;

/// The family of the daemon API itself (`ctxloom.v1`): the one an offer must
/// name for a daemon to serve it at all.
pub const API_FAMILY: &str = "ctxloom";

/// The daemon API's first package, which every daemon of the API serves: a
/// lifecycle call (`GetDaemon`, `StopDaemon`) speaks it and offers it alone.
pub const API_FIRST: &str = "ctxloom.v1";

/// What a value that does not read says; the text it was given follows.
pub mod errmsg {
    pub const UNREADABLE: &str = "not a list of ctxloom packages";
}

/// Text that is not a list of packages ([`Packages::read`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable {
    /// The text as it was given.
    pub text: String,
}

impl fmt::Display for Unreadable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {:?}", errmsg::UNREADABLE, self.text)
    }
}

impl std::error::Error for Unreadable {}

/// A set of packages, at most one per family, in the order they were given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Packages(Vec<String>);

impl Packages {
    /// `packages`, taken as given: a build's own offer. A text from outside
    /// is [`Packages::read`].
    pub fn of(packages: impl IntoIterator<Item = impl Into<String>>) -> Packages {
        Packages(packages.into_iter().map(Into::into).collect())
    }

    /// The packages `text` lists. Blank text lists none; an empty list
    /// element is skipped (RFC 9110 section 5.6.1.2). A package that is not
    /// `family.v<N>` of a `ctxloom` family, or a family named twice, does not
    /// read.
    pub fn read(text: &str) -> Result<Packages, Unreadable> {
        let unreadable = || Unreadable {
            text: text.to_string(),
        };
        let mut packages: Vec<String> = Vec::new();
        for element in text
            .split(',')
            .map(trim_ows)
            .filter(|each| !each.is_empty())
        {
            let family = family_of(element).ok_or_else(unreadable)?;
            if packages.iter().any(|seen| family_of(seen) == Some(family)) {
                return Err(unreadable());
            }
            packages.push(element.to_string());
        }
        Ok(Packages(packages))
    }

    /// The header text: the packages, comma separated.
    pub fn text(&self) -> String {
        self.0.join(",")
    }

    /// The packages of `family` alone (none when it holds none).
    pub fn of_family(&self, family: &str) -> Packages {
        Packages(
            self.0
                .iter()
                .filter(|package| family_of(package) == Some(family))
                .cloned()
                .collect(),
        )
    }

    /// Each package, as text.
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }

    /// Whether none is listed.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// `text` without the optional whitespace (space, tab) around it.
fn trim_ows(text: &str) -> &str {
    text.trim_matches([' ', '\t'])
}

/// The family of `package` when it is `family.v<N>` and the family is one of
/// the `ctxloom` families; none otherwise.
fn family_of(package: &str) -> Option<&str> {
    let (family, version) = package.rsplit_once(".v")?;
    let digits = !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit());
    (digits && is_family(family)).then_some(family)
}

fn is_family(family: &str) -> bool {
    let mut parts = family.split('.');
    parts.next() == Some(API_FAMILY)
        && parts.all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

#[cfg(test)]
#[path = "packages.test.rs"]
mod tests;
