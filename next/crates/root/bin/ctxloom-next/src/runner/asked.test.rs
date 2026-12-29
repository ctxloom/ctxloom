use super::splice;

#[test]
fn the_blocks_that_the_daemon_put_in_are_replaced_by_those_with_the_companions_among_them() {
    assert_eq!(
        splice("A\n\nB", "A\n\nB", "A\n\nC\n\nB"),
        Some("A\n\nC\n\nB".to_owned())
    );
}

#[test]
fn what_stands_before_the_blocks_stays_and_a_blank_line_stays_between() {
    let told = "You are x, a child of y.";
    assert_eq!(
        splice(&format!("{told}\n\nA"), "A", "A\n\nC"),
        Some(format!("{told}\n\nA\n\nC"))
    );
}

#[test]
fn a_role_without_fragments_is_given_the_companions_after_what_it_is_told() {
    assert_eq!(splice("told", "", "C"), Some("told\n\nC".to_owned()));
    assert_eq!(splice("", "", "C"), Some("C".to_owned()));
    // And nothing to add adds nothing, not even a blank line.
    assert_eq!(splice("told", "", ""), Some("told".to_owned()));
}

#[test]
fn guidance_that_does_not_end_with_what_the_daemon_gave_is_left_as_it_is() {
    assert_eq!(splice("other", "A", "A\n\nC"), None);
}

#[test]
fn a_start_that_a_lost_guard_of_a_companion_ended_is_known_for_what_it_is_and_another_is_not() {
    let lost = super::refused(&format!(
        "{}: the hook acme/no-push cannot be carried by claude-code",
        worker_ports::GUARD_LOST
    ));
    assert_eq!(
        super::guard_lost(&lost).as_deref(),
        Some("the hook acme/no-push cannot be carried by claude-code")
    );
    assert_eq!(super::guard_lost(&super::refused("it was not asked")), None);
}
