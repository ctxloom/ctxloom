use super::{HookAnswer, Offered};

// Nothing to acknowledge means neither an id nor a wake: either one alone is
// something the hook must acknowledge once its answer is printed.
#[test]
fn test_an_offer_is_empty_only_without_ids_and_without_a_wake() {
    assert!(Offered::default().is_empty());
    let ids = Offered {
        ids: vec!["m1".to_string()],
        wake: String::new(),
    };
    let wake = Offered {
        ids: Vec::new(),
        wake: "wake".to_string(),
    };
    assert!(!ids.is_empty());
    assert!(!wake.is_empty());
}

// A hook that has decoded nothing answers silence, offers nothing and has no
// event to record.
#[test]
fn test_the_default_answer_is_silence_with_nothing_offered_or_recorded() {
    let answer = HookAnswer::default();
    assert_eq!(answer.stdout, "");
    assert!(!answer.harp_missing);
    assert!(answer.event.is_none());
    assert!(answer.offered.is_empty());
}
