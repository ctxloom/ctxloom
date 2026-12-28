//! A name's beginning is enough where it is unique (workers and entries alike).

/// What a given name is of the names there are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    /// The one it is: exactly, or the only one that begins so.
    One(String),
    /// None begins so: the daemon is asked for the name as it was written, and it says that there is none.
    None,
    /// More than one begins so; they are named.
    Many(Vec<String>),
}

/// `given` among `names`: an exact name wins, else the one name that begins with it.
pub fn resolve<'a>(names: impl IntoIterator<Item = &'a str>, given: &str) -> Resolved {
    let mut found = Vec::new();
    for name in names {
        if name == given {
            return Resolved::One(name.to_owned());
        }
        if !given.is_empty() && name.starts_with(given) {
            found.push(name.to_owned());
        }
    }
    found.sort();
    match found.len() {
        0 => Resolved::None,
        1 => Resolved::One(found.remove(0)),
        _ => Resolved::Many(found),
    }
}
