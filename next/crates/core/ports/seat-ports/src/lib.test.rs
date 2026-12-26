use std::time::Duration;

use coded_diagnostic::catalog::check;

use super::*;

/// Every error has a message that uses exactly its args, and every message has an error.
#[test]
fn the_catalog_has_a_message_for_every_error_and_no_other() {
    let problems = check(EN_US.0, EN_US.1, &diagnostic_samples());
    assert_eq!(problems, vec![]);
}

/// The key of the door is in no `Debug`, in the address or in an order that holds it.
#[test]
fn the_door_key_is_in_no_debug() {
    let door = DoorAddress::new("http://127.0.0.1:1", "r.secret-key");
    assert!(!format!("{door:?}").contains("secret-key"));
    assert_eq!(door.expose_key(), "r.secret-key");
}

/// The real program passes `NoMoments`, which does nothing, and the clock is the program's.
#[test]
fn no_moments_does_nothing() {
    NoMoments.reached(Moment::new("after-record"));
    assert_eq!(Moment::new("a").name(), "a");
    let _ = Duration::ZERO;
}
