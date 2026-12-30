//! The diagnostics: each says its code and args, and its message uses exactly them.

use coded_diagnostic::catalog::check;

use super::{diagnostic_samples, EN_US};

#[test]
fn the_catalog_has_a_message_for_every_error_and_no_other() {
    assert_eq!(check(EN_US.0, EN_US.1, &diagnostic_samples()), vec![]);
}
