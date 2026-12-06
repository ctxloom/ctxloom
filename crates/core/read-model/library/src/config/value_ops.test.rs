use super::*;

fn pair(key: &str, value: i64) -> (String, Value) {
    (key.to_string(), Value::Int(value))
}

#[test]
fn test_set_replaces_a_key_where_it_is_and_appends_one_that_is_not() {
    let mut value = Value::Map(vec![pair("a", 1), pair("b", 2)]);
    set(&mut value, "a", Value::Int(9));
    set(&mut value, "c", Value::Int(3));
    assert_eq!(
        value,
        Value::Map(vec![pair("a", 9), pair("b", 2), pair("c", 3)])
    );
}

#[test]
fn test_remove_takes_the_entry_out_and_hands_it_back() {
    let mut value = Value::Map(vec![pair("a", 1), pair("b", 2)]);
    assert_eq!(remove(&mut value, "a"), Some(Value::Int(1)));
    assert_eq!(remove(&mut value, "a"), None);
    assert_eq!(value, Value::Map(vec![pair("b", 2)]));
}

#[test]
fn test_entry_mut_changes_a_key_in_place() {
    let mut value = Value::Map(vec![pair("a", 1)]);
    *entry_mut(&mut value, "a").unwrap() = Value::Int(5);
    assert!(entry_mut(&mut value, "z").is_none());
    assert_eq!(value, Value::Map(vec![pair("a", 5)]));
}

#[test]
fn test_a_value_that_is_no_mapping_is_left_alone() {
    let mut value = Value::Int(1);
    set(&mut value, "a", Value::Null);
    assert_eq!(remove(&mut value, "a"), None);
    assert!(entry_mut(&mut value, "a").is_none());
    assert_eq!(value, Value::Int(1));
}

#[test]
fn test_map_text_and_is_empty_map() {
    assert_eq!(
        map([("use", text("host"))]),
        Value::Map(vec![("use".to_string(), Value::Str("host".to_string()))])
    );
    assert!(is_empty_map(&Value::Map(Vec::new())));
    assert!(!is_empty_map(&map([("a", Value::Null)])));
    assert!(!is_empty_map(&Value::Null));
}
