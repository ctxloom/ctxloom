use ctxloom_store_sqlite::Generation;

use super::said;

/// Each verdict is one word, with the level where there is one: the line the install reads.
#[test]
fn test_each_verdict_is_said_as_the_one_line_the_install_reads() {
    assert_eq!(said(Generation::Absent), "absent");
    assert_eq!(said(Generation::Current), "current");
    assert_eq!(said(Generation::Previous { level: 7 }), "previous 7");
}
