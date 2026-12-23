use std::time::Duration;

use super::{parse, KEY};

/// Nothing set is the default of 24 hours.
#[test]
fn test_unset_is_the_default_of_a_day() {
    assert_eq!(parse(None).unwrap(), Some(Duration::from_secs(24 * 3600)));
}

/// A span sets the limit; `off` is no time limit.
#[test]
fn test_a_span_sets_the_limit_and_off_is_none() {
    assert_eq!(parse(Some("90m")).unwrap(), Some(Duration::from_secs(5400)));
    assert_eq!(
        parse(Some("2d")).unwrap(),
        Some(Duration::from_secs(172_800))
    );
    assert_eq!(parse(Some("off")).unwrap(), None);
}

/// A text that is no span, or is zero, is refused by the key's name.
#[test]
fn test_a_malformed_or_zero_value_is_refused_by_name() {
    let refused = parse(Some("soon")).unwrap_err();
    assert_eq!(refused.key, KEY);
    assert_eq!(refused.value, "soon");
    assert_eq!(refused.reason, crate::idle::errmsg::NOT_A_PERIOD);
    let zero = parse(Some("0s")).unwrap_err();
    assert_eq!(zero.key, KEY);
    assert_eq!(zero.reason, super::errmsg::ZERO);
}
