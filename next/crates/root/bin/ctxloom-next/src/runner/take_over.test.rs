use super::*;

#[test]
fn the_run_that_goes_on_is_the_first_of_the_next_session() {
    assert_eq!(
        successor("wren.1.1"),
        Some(("wren.2".to_owned(), "wren.2.1".to_owned()))
    );
    assert_eq!(
        successor("wren.2.4"),
        Some(("wren.3".to_owned(), "wren.3.1".to_owned()))
    );
}

#[test]
fn a_run_of_no_worker_goes_on_nowhere() {
    assert_eq!(successor("call-1.1"), None);
    assert_eq!(successor("wren.x.1"), None);
    assert_eq!(successor(""), None);
}

#[test]
fn the_record_of_the_run_that_goes_on_lies_beside_the_one_before() {
    assert_eq!(
        record_of("/data/doors/wren.1.1.door".as_ref(), "wren.2.1"),
        std::path::PathBuf::from("/data/doors/wren.2.1.door")
    );
}
