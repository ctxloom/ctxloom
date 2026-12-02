//! The generations' steps, each pinned on its own: the registry's steps are
//! the spec of what an older layer becomes.

use super::*;

fn parse(text: &str) -> Value {
    angzarr_yaml::parse(text).unwrap_or_else(|e| panic!("{e}"))
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("no {key} in {v:?}"))
}

#[test]
fn test_the_registry_reads_the_oldest_to_the_current_generation() {
    assert_eq!(registry().oldest(), OLDEST);
    assert_eq!(registry().current(), CURRENT);
}

#[test]
fn test_a_generation_outside_the_range_is_not_readable() {
    assert_eq!(readable(u64::from(CURRENT) + 1), Err(Unreadable::Newer));
    assert_eq!(readable(u64::from(u32::MAX) + 1), Err(Unreadable::Newer));
    assert_eq!(readable(u64::from(OLDEST) - 1), Err(Unreadable::Older));
    assert_eq!(readable(0), Err(Unreadable::Older));
    assert_eq!(readable(u64::from(OLDEST)), Ok(OLDEST));
    assert_eq!(readable(u64::from(CURRENT)), Ok(CURRENT));
}

#[test]
fn test_a_current_layer_is_returned_as_written_with_its_stamp_untouched() {
    let v = parse("schema_version:  10 \ncompanions: [acme]\n");
    assert_eq!(migrate(v.clone(), CURRENT), v);
}

#[test]
fn test_each_step_stamps_the_generation_it_reaches() {
    let v = parse("schema_version: 7\n");
    assert_eq!(text(&migrate(v, 7), "schema_version"), "10");
    let v = parse("schema_version: 9\n");
    assert_eq!(text(&migrate(v, 9), "schema_version"), "10");
}

#[test]
fn test_the_steps_run_from_the_generation_found_and_no_earlier() {
    // 7 to 8 is the only step that drops the key: a generation 8 file keeps it.
    let doc = "schema_version: 8\nconfig:\n  essence_max_chars: 1\n";
    assert!(migrate(parse(doc), 8).get("config").is_some());
    let doc = "schema_version: 7\nconfig:\n  essence_max_chars: 1\n";
    assert!(migrate(parse(doc), 7).get("config").is_none());
}

// 8 to 9 belongs to generation 8 alone: a generation 9 file that still holds a
// name list is a violation for the strict decode to refuse, not a thing the
// chain quietly repairs.
#[test]
fn test_a_generation_9_name_list_is_left_for_the_strict_decode() {
    let v = migrate(parse("schema_version: 9\ncompanions: [acme]\n"), 9);
    assert!(v.get("companions").and_then(Value::as_seq).is_some());
}

#[test]
fn test_a_malformed_value_is_left_for_the_strict_decode() {
    let v = migrate(
        parse("schema_version: 9\nengines:\n  e:\n    env: [a, {b: c}]\n"),
        9,
    );
    assert!(v
        .get("engines")
        .and_then(|e| e.get("e"))
        .and_then(|e| e.get("env"))
        .and_then(Value::as_seq)
        .is_some());
}

#[test]
fn test_every_step_has_a_forward_form_and_the_chain_is_whole() {
    let m = registry()
        .migrate_from(Generation7(parse("schema_version: 7\n")), 7)
        .unwrap();
    assert_eq!(m.applied, [7, 8, 9]);
    assert_eq!((m.from, m.to), (7, 10));
}

fn infrastructure(v: &Value, function: &str) -> Option<String> {
    v.get("infrastructure")
        .and_then(|i| i.get(function))
        .and_then(Value::as_str)
        .map(str::to_string)
}

#[test]
fn test_a_declared_distiller_becomes_both_infrastructure_functions() {
    let v = migrate(
        parse("schema_version: 9\nagents:\n  distiller:\n    engine: opencode\n"),
        9,
    );
    assert_eq!(infrastructure(&v, "titling").as_deref(), Some("distiller"));
    assert_eq!(
        infrastructure(&v, "distilling").as_deref(),
        Some("distiller")
    );
}

#[test]
fn test_no_distiller_leaves_every_infrastructure_function_off() {
    let v = migrate(
        parse("schema_version: 9\nagents:\n  dev:\n    engine: opencode\n"),
        9,
    );
    assert!(v.get("infrastructure").is_none());
    let v = migrate(parse("schema_version: 9\n"), 9);
    assert!(v.get("infrastructure").is_none());
}

#[test]
fn test_a_migration_keeps_an_infrastructure_map_already_written() {
    let doc = "schema_version: 9\ninfrastructure:\n  titling: mine\nagents:\n  distiller: {}\n";
    let v = migrate(parse(doc), 9);
    assert_eq!(infrastructure(&v, "titling").as_deref(), Some("mine"));
    assert_eq!(
        infrastructure(&v, "distilling").as_deref(),
        Some("distiller")
    );
}
