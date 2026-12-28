use super::*;

#[test]
fn ways_are_ordered_by_urgency() {
    assert!(Way::Wake < Way::Steer && Way::Steer < Way::Urgent && Way::Urgent < Way::Interrupt);
}

/// A way the agent has stays; a way it lacks goes down one step at a time to the first it has, and ends at a wake.
#[test]
fn a_way_the_agent_lacks_goes_down_step_by_step() {
    use Way::*;
    let table: &[(Way, &[Way], Way)] = &[
        (Interrupt, &[Wake, Steer, Urgent, Interrupt], Interrupt),
        (Interrupt, &[Wake, Steer, Urgent], Urgent),
        (Interrupt, &[Wake, Steer], Steer),
        (Interrupt, &[Wake], Wake),
        (Urgent, &[Wake, Steer], Steer),
        (Urgent, &[Wake, Interrupt], Wake),
        (Steer, &[Wake, Urgent, Interrupt], Wake),
        (Steer, &[Steer], Steer),
        (Wake, &[Steer, Urgent], Wake),
    ];
    for (way, has, want) in table {
        assert_eq!(lowered(*way, has), *want, "{way:?} over {has:?}");
    }
}

/// A list without a wake, and an empty list, do not panic and never go up: every agent takes a wake.
#[test]
fn a_list_without_a_wake_or_empty_ends_at_a_wake_and_never_goes_up() {
    let all = [Way::Wake, Way::Steer, Way::Urgent, Way::Interrupt];
    for mask in 0u8..16 {
        let has: Vec<Way> = all
            .iter()
            .enumerate()
            .filter(|(i, _)| mask >> i & 1 == 1)
            .map(|(_, w)| *w)
            .collect();
        for way in all {
            let got = lowered(way, &has);
            assert!(got <= way, "{way:?} over {has:?} went up to {got:?}");
            assert!(got == Way::Wake || has.contains(&got));
            // the nearest: no way the agent has lies between
            assert!(
                !has.iter().any(|h| *h > got && *h <= way),
                "{way:?} over {has:?} skipped a way"
            );
        }
    }
}

#[test]
fn the_same_words_under_two_ids_are_two_ids() {
    assert_ne!(MessageId::from("m1"), MessageId::from("m2"));
    assert_eq!(MessageId::from("m1"), MessageId::from(String::from("m1")));
}
