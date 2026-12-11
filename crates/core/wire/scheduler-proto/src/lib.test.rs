//! The wire messages carry the names the kernel routes by, in their final
//! package, the spec's `io.angzarr.scheduler.v1`: a stored event's type URL must never change at the lift.

use super::v1;
use prost::Name;

/// Every scheduler message's type URL is in its final `io.angzarr.scheduler.v1` package, so a stored event's type URL does not change when the scheduler is lifted out.
#[test]
fn every_message_is_in_the_final_package() {
    for url in [
        v1::ArmAlarm::type_url(),
        v1::CancelAlarm::type_url(),
        v1::RecordAlarmReached::type_url(),
        v1::RecordAlarmDue::type_url(),
        v1::AlarmArmed::type_url(),
        v1::AlarmCancelled::type_url(),
        v1::AlarmFired::type_url(),
    ] {
        assert!(url.starts_with("/io.angzarr.scheduler.v1."), "{url}");
    }
}
