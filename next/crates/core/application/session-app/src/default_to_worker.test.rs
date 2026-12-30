use super::*;

#[test]
fn a_workers_sessions_and_runs_name_it_and_a_one_off_requests_do_not() {
    assert_eq!(
        worker_of_session("brisk-copper-moth.2"),
        Some("brisk-copper-moth")
    );
    assert_eq!(
        worker_of_run("brisk-copper-moth.2.1"),
        Some("brisk-copper-moth")
    );
    assert_eq!(worker_of_session("call-1"), None);
    assert_eq!(
        worker_of_run("call-1.1"),
        None,
        "two parts: a session and its number"
    );
    assert_eq!(number_of("brisk-copper-moth.2"), 2);
}
