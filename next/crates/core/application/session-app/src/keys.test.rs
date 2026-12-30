use super::*;

#[test]
fn the_run_that_goes_on_is_the_first_of_the_next_session_of_the_same_worker() {
    assert!(goes_on_in_the_next_session("wren.1.1", "wren.2.1"));
    assert!(goes_on_in_the_next_session("wren.2.3", "wren.3.1"));
}

#[test]
fn a_run_of_another_worker_or_a_session_that_is_not_the_next_is_no_run_that_goes_on() {
    // Another worker's run: a runner names no run that it does not own.
    assert!(!goes_on_in_the_next_session("wren.1.1", "heron.2.1"));
    // Not the next session.
    assert!(!goes_on_in_the_next_session("wren.1.1", "wren.3.1"));
    assert!(!goes_on_in_the_next_session("wren.2.1", "wren.2.2"));
    assert!(!goes_on_in_the_next_session("wren.2.1", "wren.1.1"));
    // Not a first run.
    assert!(!goes_on_in_the_next_session("wren.1.1", "wren.2.2"));
}

#[test]
fn a_one_off_request_and_what_is_no_name_of_a_run_have_no_run_that_goes_on() {
    assert!(!goes_on_in_the_next_session("call-1.1", "call-1.2"));
    assert!(!goes_on_in_the_next_session("call-1.1", "call-2.1"));
    assert!(!goes_on_in_the_next_session("wren.1.1", ""));
    assert!(!goes_on_in_the_next_session("wren.x.1", "wren.y.1"));
}
