use super::HookAnswer;

/// Tests that a hook that has decoded nothing answers silence and has no
/// event to record.
#[test]
fn test_the_default_answer_is_silence_with_nothing_recorded() {
    let answer = HookAnswer::default();
    assert_eq!(answer.stdout, "");
    assert!(!answer.harp_missing);
    assert!(answer.event.is_none());
}
