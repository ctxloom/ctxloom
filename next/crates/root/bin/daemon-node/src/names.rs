//! The one maker of names for what a person reads: a worker's name, and the name of a one-off request's worktree and branch. A name is
//! made from the bytes it is given, so the same input is the same name; a name that is in use is passed over by the caller, who asks again
//! with the input and its attempt.

use harp_core::{name_for, HashSize, NameOptions};

/// The harp name (adjective-noun) of `input`.
///
/// # Errors
/// What the maker of names says when it cannot make one.
pub fn harp_name(input: &[u8]) -> Result<String, String> {
    name_for(input, &NameOptions::default(), HashSize::Bits64, |_| false).map_err(|e| e.to_string())
}

/// The first name made from `input` that `taken` does not say is in use: the input, then the input with `#1`, `#2` and so on after it.
///
/// # Errors
/// When no name is free within `tries`, or the maker cannot make one.
pub fn free_harp_name(
    input: &[u8],
    tries: u32,
    taken: &dyn Fn(&str) -> bool,
) -> Result<String, String> {
    for attempt in 0..tries {
        let mut bytes = input.to_vec();
        if attempt > 0 {
            bytes.extend(format!("#{attempt}").bytes());
        }
        let name = harp_name(&bytes)?;
        if !taken(&name) {
            return Ok(name);
        }
    }
    Err(format!("no free name in {tries} tries"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_input_is_the_same_name_and_a_name_in_use_is_passed_over() {
        let first = harp_name(b"session-1").unwrap();
        assert_eq!(first, harp_name(b"session-1").unwrap());
        assert!(first.contains('-'), "adjective-noun: {first}");
        let next = free_harp_name(b"session-1", 5, &|n| n == first).unwrap();
        assert_ne!(next, first);
        assert!(free_harp_name(b"session-1", 3, &|_| true).is_err());
    }
}
