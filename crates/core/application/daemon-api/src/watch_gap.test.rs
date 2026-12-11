use super::*;

/// The gap is a diagnostic of the daemon-api catalog: its code, its cursor
/// arg, and an en-US message that says to read afresh.
#[test]
fn the_gap_is_the_diagnostic_the_catalog_names() {
    let gap = LibraryWatchGap { cursor: 17 };
    assert_eq!(gap.to_string(), "daemon-api-library-watch-gap cursor=17");
    let (_, catalog) = crate::EN_US;
    assert!(catalog.contains("daemon-api-library-watch-gap = "));
}
