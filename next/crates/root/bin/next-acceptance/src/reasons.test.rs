use super::*;

#[test]
fn a_reason_is_read_back_from_the_message_it_was_written_in() {
    for why in Why::ALL {
        let message = Failure::new(why, "something").to_string();
        assert_eq!(Why::of_message(&message), Some(why));
    }
}

#[test]
fn a_message_with_no_reason_has_none() {
    assert_eq!(Why::of_message("assertion failed"), None);
    assert_eq!(Why::of_message("[unheard of] x"), None);
}

#[test]
fn a_check_that_does_not_hold_is_a_wrong_answer() {
    assert!(expect(true, || "x".into()).is_ok());
    assert_eq!(
        expect(false, || "x".into()).expect_err("fails").why,
        Why::Wrong
    );
}
