use super::*;

/// A delivery is settled when delivering the same book again would change
/// nothing; only a failure to reach the handler (unavailable or timed out) is
/// not.
#[test]
fn only_a_delivery_that_did_not_reach_the_handler_is_unsettled() {
    for settled in [
        Delivery::Applied,
        Delivery::Duplicate,
        Delivery::Parked,
        Delivery::Refused {
            detail: "not allowlisted".to_string(),
        },
        Delivery::NoSuchSession,
    ] {
        assert!(settled.settled(), "{settled:?}");
    }
    for unsettled in [
        Delivery::Unavailable {
            detail: "connection refused".to_string(),
        },
        Delivery::TimedOut,
    ] {
        assert!(!unsettled.settled(), "{unsettled:?}");
    }
}
