use test_dir::TestDir;

use super::*;

#[test]
fn the_first_name_that_is_not_taken_is_the_next() {
    let dir = TestDir::new("test-names");
    std::fs::write(
        dir.path().join("names"),
        "brisk-copper-moth\n\ncalm-amber-wren\n",
    )
    .unwrap();
    let names = TestNames::open(dir.path());
    assert_eq!(names.next(&|_| false).as_deref(), Some("brisk-copper-moth"));
    assert_eq!(
        names.next(&|n| n == "brisk-copper-moth").as_deref(),
        Some("calm-amber-wren")
    );
    assert_eq!(names.next(&|_| true), None, "none left");
}

#[test]
fn a_home_without_names_has_none() {
    let dir = TestDir::new("test-names-none");
    assert_eq!(TestNames::open(dir.path()).next(&|_| false), None);
}
