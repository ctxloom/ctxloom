//! A holder's renewal cadence. RED: `renew_every` is a skeleton.

use std::time::Duration;

use super::{renew_every, LEASE_SECONDS, RENEWALS_PER_LEASE};

#[test]
fn a_default_lease_is_renewed_a_third_of_its_time_apart() {
    assert_eq!(renew_every(LEASE_SECONDS), Duration::from_secs(20));
}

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

#[test]
fn a_shorter_lease_is_renewed_sooner() {
    assert!(renew_every(3) < renew_every(30));
}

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
