//! `session_purge_age` read from the layered configuration the sweep is run
//! in.

use ctxloom_ports::{ConfigFiles, Failure, LayerText, Scope, Source};
use reclaim_application::SweepConfig;

use super::*;

/// Layers fixed in memory, lowest first.
struct Layers(Vec<&'static str>);

impl ConfigFiles for Layers {
    fn source(&self) -> Source {
        Source::Project
    }
    fn app_dir(&self) -> String {
        "/p/.ctxloom".to_string()
    }
    fn layers(&self) -> Result<Vec<LayerText>, Failure> {
        Ok(self
            .0
            .iter()
            .enumerate()
            .map(|(i, text)| LayerText {
                path: format!("/layer{i}/config.yaml"),
                text: format!("schema_version: 8\n{text}"),
            })
            .collect())
    }
    fn project_layer_path(&self) -> Option<String> {
        // the last layer is the project's, the first the home's
        (self.0.len() > 1).then(|| format!("/layer{}/config.yaml", self.0.len() - 1))
    }
    fn layer(&self, _: Scope) -> Result<Option<LayerText>, Failure> {
        unreachable!("only the merged layers are read")
    }
    fn layer_path(&self, _: Scope) -> String {
        unreachable!("only the merged layers are read")
    }
    fn write_layer(&self, _: Scope, _: &str) -> Result<(), Failure> {
        unreachable!("the sweep writes no config")
    }
}

fn age(layers: Vec<&'static str>, environ: &[(&str, &str)]) -> Result<Option<String>, Failure> {
    let environ = environ
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    SweepSettings::new(Arc::new(Layers(layers)), environ).purge_age()
}

/// The sweep reads `session_purge_age` from the layered configuration.
#[test]
fn the_configured_purge_age_is_read() {
    assert_eq!(
        age(vec!["session_purge_age: 90d\n"], &[]).unwrap(),
        Some("90d".to_string())
    );
}

/// A config lacking the key, or no layers at all, yields no purge age, so nothing is swept by age.
#[test]
fn a_config_without_the_key_has_no_purge_age() {
    assert_eq!(age(vec!["workspace: worktree\n"], &[]).unwrap(), None);
    assert_eq!(age(vec![], &[]).unwrap(), None);
}

/// The project layer's purge age overrides the home layer's.
#[test]
fn the_project_layer_beats_the_home_layer() {
    let layers = vec!["session_purge_age: 90d\n", "session_purge_age: 30d\n"];
    assert_eq!(age(layers, &[]).unwrap(), Some("30d".to_string()));
}

/// A CTXLOOM_CONFIG__ environment override beats every config file.
#[test]
fn an_environment_override_beats_the_files() {
    let environ = [("CTXLOOM_CONFIG__SESSION_PURGE_AGE", "7d")];
    assert_eq!(
        age(vec!["session_purge_age: 90d\n"], &environ).unwrap(),
        Some("7d".to_string())
    );
}

/// An unparseable config is an error, never silently treated as having no age.
#[test]
fn a_config_that_will_not_parse_is_an_error_not_no_age() {
    assert!(age(vec!["session_purge_age: [unclosed\n"], &[]).is_err());
}

fn retention(
    layers: Vec<&'static str>,
    environ: &[(&str, &str)],
) -> Result<Option<String>, Failure> {
    let environ = environ
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    SweepSettings::new(Arc::new(Layers(layers)), environ).retention()
}

/// The destroy's retention refusal honours the configured `session_transcript_retention`, with an environment override beating the files.
#[test]
fn the_configured_transcript_retention_is_read() {
    assert_eq!(
        retention(vec!["session_transcript_retention: 365d\n"], &[]).unwrap(),
        Some("365d".to_string())
    );
    let environ = [("CTXLOOM_CONFIG__SESSION_TRANSCRIPT_RETENTION", "7d")];
    assert_eq!(
        retention(vec!["session_transcript_retention: 365d\n"], &environ).unwrap(),
        Some("7d".to_string())
    );
}

/// No retention key means no retention; an unparseable config is an error rather than no retention.
#[test]
fn a_config_without_the_retention_has_none_and_a_broken_one_is_an_error() {
    assert_eq!(
        retention(vec!["session_purge_age: 90d\n"], &[]).unwrap(),
        None
    );
    assert!(retention(vec!["session_transcript_retention: [unclosed\n"], &[]).is_err());
}

fn idle(layers: Vec<&'static str>) -> Result<daemon_application::IdlePeriods, String> {
    SweepSettings::new(Arc::new(Layers(layers)), Vec::new()).idle_periods()
}

/// With no key set, the idle periods are the defaults: 48h owned, 12h orphan,
/// 30d primary.
#[test]
fn test_unset_idle_keys_read_as_the_defaults() {
    assert_eq!(
        idle(vec!["workspace: worktree\n"]).unwrap(),
        daemon_application::IdlePeriods::DEFAULT
    );
}

/// Each key sets its own kind of session's period.
#[test]
fn test_the_idle_keys_set_their_periods() {
    let periods = idle(vec![
        "session_idle_close: 1d\nsession_idle_close_orphan: 2h\nsession_idle_close_primary: 2w\n",
    ])
    .unwrap();
    let secs = |s| Some(std::time::Duration::from_secs(s));
    assert_eq!(periods.owned, secs(86_400));
    assert_eq!(periods.orphan, secs(7_200));
    assert_eq!(periods.primary, secs(14 * 86_400));
}

/// `off` on the main key disables all three.
#[test]
fn test_off_in_the_main_key_disables_every_period() {
    let periods = idle(vec!["session_idle_close: off\n"]).unwrap();
    assert_eq!(
        (periods.owned, periods.orphan, periods.primary),
        (None, None, None)
    );
}

/// A malformed value is refused by its key's name, so the daemon never runs
/// on a guess.
#[test]
fn test_a_malformed_idle_period_is_refused_by_name() {
    let refused = idle(vec!["session_idle_close_orphan: soon\n"]).unwrap_err();
    assert!(refused.contains("session_idle_close_orphan"), "{refused}");
}

fn give_up(
    layers: Vec<&'static str>,
    environ: &[(&str, &str)],
) -> Result<Option<std::time::Duration>, String> {
    let environ = environ
        .iter()
        .map(|(n, v)| (n.to_string(), v.to_string()))
        .collect();
    SweepSettings::new(Arc::new(Layers(layers)), environ).give_up_after()
}

/// With the key unset, a failing child is given up after 24 hours.
#[test]
fn test_unset_child_retry_give_up_reads_as_a_day() {
    assert_eq!(
        give_up(vec!["workspace: worktree\n"], &[]).unwrap(),
        Some(std::time::Duration::from_secs(86_400))
    );
}

/// The key sets the time, an environment override beats the files, and `off` is no limit.
#[test]
fn test_child_retry_give_up_is_set_overridden_and_switched_off() {
    let secs = |s| Some(std::time::Duration::from_secs(s));
    assert_eq!(
        give_up(vec!["child_retry_give_up: 90m\n"], &[]).unwrap(),
        secs(5_400)
    );
    let environ = [("CTXLOOM_CONFIG__CHILD_RETRY_GIVE_UP", "2d")];
    assert_eq!(
        give_up(vec!["child_retry_give_up: 90m\n"], &environ).unwrap(),
        secs(172_800)
    );
    assert_eq!(
        give_up(vec!["child_retry_give_up: off\n"], &[]).unwrap(),
        None
    );
}

/// A value that is no time, or is zero, is refused by the key's name.
#[test]
fn test_a_malformed_child_retry_give_up_is_refused_by_name() {
    for text in ["soon", "0s"] {
        let refused = give_up(
            vec![if text == "soon" {
                "child_retry_give_up: soon\n"
            } else {
                "child_retry_give_up: 0s\n"
            }],
            &[],
        )
        .unwrap_err();
        assert!(refused.contains("child_retry_give_up"), "{refused}");
    }
}
