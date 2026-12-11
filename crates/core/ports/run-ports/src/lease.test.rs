//! A holder's renewal cadence.

use std::time::Duration;

use super::{renew_every, LEASE_SECONDS, RENEWALS_PER_LEASE};

/// A holder of a default lease renews it every third of the lease time.
#[test]
fn a_default_lease_is_renewed_a_third_of_its_time_apart() {
    assert_eq!(renew_every(LEASE_SECONDS), Duration::from_secs(20));
}

/// For any lease time the renewal cadence is non-zero and the third renewal
/// falls inside the lease, so two missed renewals do not lapse it.
#[test]
fn a_holder_renews_enough_times_that_two_missed_ones_do_not_lapse_it() {
    for ttl in [1, 2, 3, 7, 30, 3600] {
        let every = renew_every(ttl);
        assert!(every > Duration::ZERO, "ttl {ttl}: a zero cadence spins");
        assert!(
            every * (RENEWALS_PER_LEASE - 1) < Duration::from_secs(u64::from(ttl)),
            "ttl {ttl}: the third renewal must fall inside the lease"
        );
    }
}

/// A shorter lease is renewed more often than a longer one.
#[test]
fn a_shorter_lease_is_renewed_sooner() {
    assert!(renew_every(3) < renew_every(30));
}

/// The lease time is the whole number told, trimmed; zero, negative, non-
/// numeric and empty values fall back to the default.
#[test]
fn the_lease_time_is_the_told_whole_number_else_the_default() {
    use super::lease_seconds;
    assert_eq!(lease_seconds(None), LEASE_SECONDS);
    assert_eq!(lease_seconds(Some("3")), 3);
    assert_eq!(lease_seconds(Some(" 7 ")), 7);
    for refused in ["0", "-1", "soon", ""] {
        assert_eq!(lease_seconds(Some(refused)), LEASE_SECONDS, "{refused}");
    }
}
