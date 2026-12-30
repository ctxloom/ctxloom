use super::*;

#[test]
fn the_plans_counts_hold_for_the_scenarios_it_names() {
    // Section 6 of the plan: G0 has two scenarios; the rule RUN-PLACE-004 is split three ways.
    assert_eq!(
        group_of(
            "DAEMON-BACK",
            "A daemon that was killed is followed by another"
        ),
        Group::G0
    );
    assert_eq!(
        group_of(
            "RUN-PLACE-004",
            "The calls that an agent can make to its runner are these and no others"
        ),
        Group::G0
    );
    assert_eq!(
        group_of(
            "RUN-PLACE-004",
            "A tool that an agent uses acts in the name of its own worker"
        ),
        Group::G1
    );
    assert_eq!(
        group_of(
            "RUN-PLACE-004",
            "What an agent holds to report with is refused for anything else"
        ),
        Group::G4
    );
    assert_eq!(
        group_of(
            "RUN-FEED-001",
            "The same words sent twice are two messages, and each arrives once"
        ),
        Group::G1
    );
    assert_eq!(
        group_of(
            "RUN-FEED-001",
            "When the runner is killed around a hand-over, its agent has the message at most once"
        ),
        Group::G3
    );
    assert_eq!(group_of("RUN-STOP-001", "A stop that cannot be recorded for want of room on the disk ends the agent all the same"), Group::Upgrades);
}

#[test]
fn a_rule_the_plan_left_out_is_out() {
    assert_eq!(group_of("RUN-WATCH-001", "anything"), Group::Out);
}

#[test]
fn the_scenarios_the_plan_does_not_list_are_placed_with_their_rule_and_named() {
    for (rule, name, group) in PLACED_BY_US {
        assert_eq!(group_of(rule, name), group, "{rule}: {name}");
    }
}

#[test]
fn the_upgrades_and_the_damaged_records_are_their_own_group() {
    assert_eq!(group_of("RUN-PLACE-005", "anything"), Group::Upgrades);
    assert_eq!(group_of("WORKER-STORE", "anything"), Group::Upgrades);
    assert_eq!(
        group_of(
            "RUN-LIFE-005",
            "An old agent that ctxloom cannot end is waited for, and Alice is told where it runs"
        ),
        Group::Upgrades
    );
}

#[test]
fn the_rules_of_the_library_and_of_trust_are_a_group_of_their_own() {
    assert_eq!(group_of("LIB-BLOCK-001", "anything"), Group::Library);
    assert_eq!(group_of("LIB-FILES-004", "anything"), Group::Library);
    assert_eq!(group_of("SET-TRUST-001", "anything"), Group::Library);
}

#[test]
fn the_rules_of_the_image_and_of_the_wall_are_a_group_of_their_own() {
    assert_eq!(group_of("ISO-WALL-003", "anything"), Group::Containers);
    assert_eq!(group_of("ISO-IMAGE-001", "anything"), Group::Containers);
    assert_eq!(group_of("ISO-PROMPTS", "anything"), Group::Workers);
}
