use super::*;

/// A wake is always taken, and the ways follow the adapter's deliveries in the order of urgency.
#[test]
fn the_ways_follow_the_deliveries_of_the_adapter() {
    use MessageDelivery::*;
    assert_eq!(ways_of(&[]), [Way::Wake]);
    assert_eq!(ways_of(&[Wake]), [Way::Wake]);
    assert_eq!(
        ways_of(&[Wake, Steer, Urgent]),
        [Way::Wake, Way::Steer, Way::Urgent]
    );
    assert_eq!(
        ways_of(&[Interrupt, Urgent, Steer, Wake]),
        [Way::Wake, Way::Steer, Way::Urgent, Way::Interrupt]
    );
    assert_eq!(ways_of(&[Interrupt]), [Way::Wake, Way::Interrupt]);
}
