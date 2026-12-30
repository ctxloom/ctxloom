use super::*;

#[test]
fn a_run_is_of_the_session_without_its_number() {
    assert_eq!(session_of("brisk-copper-moth.2.1"), "brisk-copper-moth.2");
    assert_eq!(session_of("call-1.1"), "call-1");
}

#[test]
fn messages_settled_is_told_only_when_there_are_some() {
    assert!(settled("call-1.1", &[]).is_none());
    let fact = settled("call-1.1", &["m1".to_owned()]).expect("a fact");
    assert_eq!((fact.run.as_str(), fact.ids.len()), ("call-1.1", 1));
}
