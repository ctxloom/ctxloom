use super::*;

#[test]
fn json_has_the_version_and_the_form_as_a_number() {
    let said: serde_json::Value = serde_json::from_str(&say(true)).expect("json");
    assert_eq!(said["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(said["form"], FORM);
    assert!(said["form"].is_u64());
}

#[test]
fn text_is_one_line_with_both() {
    let text = say(false);
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains(env!("CARGO_PKG_VERSION")) && text.contains(&format!("form {FORM}")));
}
