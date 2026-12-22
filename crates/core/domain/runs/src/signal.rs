//! How a signal that ended an engine is said: its number, with its name where
//! it has a well-known one.

/// The signals an engine is killed by, by Linux number.
const NAMES: [(i32, &str); 13] = [
    (1, "SIGHUP"),
    (2, "SIGINT"),
    (3, "SIGQUIT"),
    (4, "SIGILL"),
    (6, "SIGABRT"),
    (7, "SIGBUS"),
    (8, "SIGFPE"),
    (9, "SIGKILL"),
    (11, "SIGSEGV"),
    (13, "SIGPIPE"),
    (14, "SIGALRM"),
    (15, "SIGTERM"),
    (24, "SIGXCPU"),
];

/// `signal` as text: `9 (SIGKILL)`, or the number alone when it is not one
/// of the well-known ones.
#[must_use]
pub fn signal_text(signal: i32) -> String {
    match NAMES.iter().find(|(number, _)| *number == signal) {
        Some((number, name)) => format!("{number} ({name})"),
        None => signal.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::signal_text;

    /// A known signal is said with its name, an unknown one by its number.
    #[test]
    fn a_known_signal_is_named_and_an_unknown_one_is_a_number() {
        assert_eq!(signal_text(9), "9 (SIGKILL)");
        assert_eq!(signal_text(15), "15 (SIGTERM)");
        assert_eq!(signal_text(200), "200");
    }
}
