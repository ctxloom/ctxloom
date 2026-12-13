use super::{Admission, Class, Denied, RefusesEveryone};

/// Until the gate admits a station's clients, none is: not an empty opening, not a token-shaped
/// one.
#[test]
fn the_stub_admits_no_client_whatever_it_sends() {
    for opening in [&b""[..], b"hook.token", &[0u8; 64]] {
        assert_eq!(RefusesEveryone.admit(opening), Err(Denied));
    }
}

/// An admission is a class the server decided, and a client's token is one run's: the class names
/// its run.
#[test]
fn a_class_names_the_run_its_token_is_for() {
    let Class::PerRun { run } = Class::PerRun {
        run: "r-1".to_string(),
    };
    assert_eq!(run, "r-1");
}
