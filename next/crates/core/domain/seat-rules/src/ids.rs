//! The names of a seat's runs and the roots of the streams of both, in one place, so that `seat`, `run`, the runner and
//! the daemon cannot disagree: a seat's name is never used twice, so the id of each run it names is unique among all.

use uuid::Uuid;

/// A name that would make an id ambiguous.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadName;

/// A name is lower-case letters, digits and hyphens, not empty and not starting or ending with a hyphen: no dot, which
/// parts a name from the number of its run, and nothing a person could tell apart only by looking.
pub fn check_name(name: &str) -> Result<(), BadName> {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    match !name.is_empty()
        && name.chars().all(plain)
        && !name.starts_with('-')
        && !name.ends_with('-')
    {
        true => Ok(()),
        false => Err(BadName),
    }
}

/// The id of the `n`th run of a seat, `n` counted from 1 by the seat, whoever wished it.
pub fn run_id(seat: &str, n: u32) -> String {
    format!("{seat}.{n}")
}

/// Which run of `seat` `run` is, if it is one of its runs.
pub fn run_number(seat: &str, run: &str) -> Option<u32> {
    let number = run.strip_prefix(seat)?.strip_prefix('.')?;
    number
        .parse::<u32>()
        .ok()
        .filter(|n| *n > 0 && number == n.to_string())
}

/// The namespace of every root: a fixed number, so that every process makes the same.
const NAMESPACE: Uuid = Uuid::from_bytes([
    0x63, 0x74, 0x78, 0x6c, 0x6f, 0x6f, 0x6d, 0x2d, 0x6e, 0x65, 0x78, 0x74, 0x2d, 0x69, 0x64, 0x73,
]);

/// The root of the stream of a seat.
pub fn seat_root(name: &str) -> [u8; 16] {
    *Uuid::new_v5(&NAMESPACE, format!("seat:{name}").as_bytes()).as_bytes()
}

/// The root of the stream of a run, by its id.
pub fn run_root(run: &str) -> [u8; 16] {
    *Uuid::new_v5(&NAMESPACE, format!("run:{run}").as_bytes()).as_bytes()
}

#[cfg(test)]
#[path = "ids.test.rs"]
mod tests;
