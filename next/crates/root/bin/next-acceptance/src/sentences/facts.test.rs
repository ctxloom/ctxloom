use super::*;

#[test]
fn the_head_names_the_worker_and_the_tail_says_what_is_so_of_it() {
    let clause = parse(r#"a child "brisk-copper-moth" of "amber-quiet-heron" whose agent is held in a turn on "check the tests", which the steer "and the docs" has joined"#).expect("parses");
    assert_eq!(
        (clause.name.as_str(), clause.own, clause.of.as_deref()),
        ("brisk-copper-moth", false, Some("amber-quiet-heron"))
    );
    assert_eq!(
        clause.facts,
        [Fact::Held {
            task: "check the tests".into(),
            joined: Some("and the docs".into())
        }]
    );
}

#[test]
fn several_facts_of_one_worker_come_in_the_order_they_are_said() {
    let clause = parse(
        r#"Alice's own worker "amber-quiet-heron" that has answered "check the tests" and is idle"#,
    )
    .expect("parses");
    assert!(clause.own);
    assert_eq!(
        clause.facts,
        [Fact::Answered("check the tests".into()), Fact::Idle]
    );
    let clause = parse(
        r#"a child "brisk-copper-moth" that answered "check the tests" and was then stopped"#,
    )
    .expect("parses");
    assert_eq!(
        clause.facts,
        [Fact::Answered("check the tests".into()), Fact::Stopped]
    );
}

#[test]
fn what_the_tail_does_not_know_is_a_missing_step_and_is_named() {
    let failure =
        parse(r#"a child "brisk-copper-moth" that has danced a jig"#).expect_err("not known");
    assert_eq!(failure.why, Why::NoStep);
    assert!(failure.text.contains("danced a jig"), "{failure}");
}

#[test]
fn an_open_idle_child_is_idle() {
    assert_eq!(
        parse(r#"an open, idle child "brisk-copper-moth""#)
            .expect("parses")
            .facts,
        [Fact::Idle]
    );
    assert_eq!(
        parse(r#"a child "brisk-copper-moth" that is open and idle"#)
            .expect("parses")
            .facts,
        [Fact::Idle]
    );
}
