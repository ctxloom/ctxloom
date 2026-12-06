use super::*;

#[test]
fn test_scalars_become_their_text_and_nulls_and_collections_keep_their_shape() {
    let tree = Value::Map(vec![
        ("n".to_string(), Value::Int(12)),
        ("b".to_string(), Value::Bool(true)),
        ("f".to_string(), Value::Float(2.5)),
        ("s".to_string(), Value::Str("x".to_string())),
        ("u".to_string(), Value::UInt(u64::MAX)),
        ("z".to_string(), Value::Null),
        (
            "l".to_string(),
            Value::Seq(vec![Value::Int(1), Value::Null]),
        ),
    ]);
    let scalar = |text: &str| Text::Scalar(text.to_string());
    assert_eq!(
        to_angzarr(&tree),
        Text::Map(vec![
            ("n".to_string(), scalar("12")),
            ("b".to_string(), scalar("true")),
            ("f".to_string(), scalar("2.5")),
            ("s".to_string(), scalar("x")),
            ("u".to_string(), scalar(&u64::MAX.to_string())),
            ("z".to_string(), Text::Null),
            ("l".to_string(), Text::Seq(vec![scalar("1"), Text::Null])),
        ])
    );
}
