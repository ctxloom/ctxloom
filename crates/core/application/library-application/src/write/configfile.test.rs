use ctxloom_ports::Scope;
use tidemark_files::Value;

use crate::fakes::{plain, Setup, CONFIG};
use crate::AppError;

fn scalar(s: &str) -> Value {
    Value::Str(s.to_string())
}

fn map(entries: &[(&str, Value)]) -> Value {
    Value::Map(
        entries
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.clone()))
            .collect(),
    )
}

fn update(
    layers: &[&str],
    scope: Scope,
    key: &str,
    edit: impl FnOnce(Option<Value>) -> Result<Option<Value>, AppError>,
) -> (Result<String, AppError>, std::sync::Arc<crate::fakes::Mem>) {
    let (library, mem) = Setup {
        layers,
        ..Setup::default()
    }
    .fixture();
    let out = library.run(&plain(), |p| p.update_config(scope, key, edit));
    (out.result, mem)
}

/// Replacing a config section writes it whole with sorted keys, and keeps every other part of the file.
#[test]
fn test_a_section_is_replaced_whole_sorted_and_the_rest_of_the_file_is_kept() {
    let layer = "# mine\nschema_version: 11\nsync:\n  on_run: none # kept\nagents:\n  b:\n    profiles: [x]\n";
    let (out, mem) = update(&[layer], Scope::Project, "agents", |current| {
        let mut agents = current.expect("the held section");
        library::config::value_ops::set(
            &mut agents,
            "a",
            map(&[("profiles", Value::Seq(vec![scalar("yy")]))]),
        );
        Ok(Some(agents))
    });
    assert_eq!(out.unwrap(), "/p/.ctxloom/config.yaml");
    assert_eq!(
        mem.config(Scope::Project).unwrap(),
        "# mine\nschema_version: 11\nsync:\n  on_run: none # kept\nagents:\n  a:\n    profiles:\n      - yy\n  b:\n    profiles:\n      - x\n"
    );
}

/// The edit callback is given no current value when the section is absent, and what it returns is written.
#[test]
fn test_the_edit_sees_none_where_the_section_is_not_there() {
    let (out, mem) = update(&[CONFIG], Scope::Project, "companions", |current| {
        assert_eq!(current, None);
        Ok(Some(Value::Map(vec![(
            "acme".to_string(),
            map(&[("state", scalar("disabled"))]),
        )])))
    });
    out.unwrap();
    assert_eq!(
        mem.config(Scope::Project).unwrap(),
        "schema_version: 11\ncompanions:\n  acme:\n    state: disabled\n"
    );
}

/// Editing a section of a missing config file creates it with the current schema_version stamp and returns its path.
#[test]
fn test_a_file_that_is_not_there_is_made_with_the_generation_stamp() {
    let (out, mem) = update(&[], Scope::Home, "companions", |_| {
        Ok(Some(Value::Map(vec![(
            "acme".to_string(),
            map(&[("state", scalar("disabled"))]),
        )])))
    });
    assert_eq!(out.unwrap(), "/h/.ctxloom/config.yaml");
    assert_eq!(
        mem.config(Scope::Home).unwrap(),
        "schema_version: 11\ncompanions:\n  acme:\n    state: disabled\n"
    );
    assert_eq!(mem.config(Scope::Project), None);
}

/// An edit that returns no value removes that section from the file.
#[test]
fn test_a_section_taken_out_is_taken_out_of_the_file() {
    let (out, mem) = update(
        &["schema_version: 11\ncompanions:\n  acme:\n    state: disabled\n"],
        Scope::Project,
        "companions",
        |_| Ok(None),
    );
    out.unwrap();
    assert_eq!(mem.config(Scope::Project).unwrap(), "schema_version: 11\n");
}

/// An edit that returns the section as it was, or removes an absent one, writes no file.
#[test]
fn test_a_change_that_changes_nothing_writes_nothing() {
    let (out, mem) = update(
        &["schema_version: 11\ncompanions:\n  acme:\n    state: disabled\n"],
        Scope::Project,
        "companions",
        Ok,
    );
    out.unwrap();
    assert_eq!(mem.writes(), 0);
    let (out, mem) = update(&[CONFIG], Scope::Project, "companions", |_| Ok(None));
    out.unwrap();
    assert_eq!(mem.writes(), 0);
}

/// readExistingConfig: a file that does not parse is never replaced
#[test]
fn test_a_file_that_does_not_parse_is_refused_and_not_written() {
    // The library loads first and refuses a corrupt config before any write; a
    // layer that goes bad in between is the writer's own check.
    let (library, mem) = Setup {
        layers: &[CONFIG],
        ..Setup::default()
    }
    .fixture();
    let out = library.run(&plain(), |p| {
        mem.set_config(Scope::Project, "schema_version: 9\neditor: [unclosed\n");
        p.update_config(Scope::Project, "agents", |_| Ok(Some(Value::Null)))
    });
    let err = out.result.unwrap_err();
    assert!(format!("{err:?}").contains("ConfigCorrupt"), "{err:?}");
    assert_eq!(mem.writes(), 0);
    assert_eq!(
        mem.config(Scope::Project).unwrap(),
        "schema_version: 9\neditor: [unclosed\n"
    );
}

/// When the edit callback fails, its error is returned and nothing is written.
#[test]
fn test_an_edit_that_fails_writes_nothing() {
    let (out, mem) = update(&[CONFIG], Scope::Project, "agents", |_| {
        Err(crate::WriteError::BadBundleName {}.into())
    });
    assert!(out.is_err());
    assert_eq!(mem.writes(), 0);
}

/// An edit whose result breaks the config schema is refused and the file keeps its old content.
#[test]
fn test_a_result_that_breaks_the_schema_is_refused_and_not_written() {
    let (out, mem) = update(&[CONFIG], Scope::Project, "session_reap_age", |_| {
        Ok(Some(map(&[("not", scalar("a string"))])))
    });
    let err = out.unwrap_err();
    assert!(format!("{err:?}").contains("ConfigBreaks"), "{err:?}");
    assert_eq!(mem.writes(), 0);
    assert_eq!(mem.config(Scope::Project).unwrap(), CONFIG);
}
