//! The home config read as the daemon reads it, under a temporary home.

use super::home_config;
use crate::fixtures;

fn home_with(text: Option<&str>) -> (file_system::Rooted, std::path::PathBuf) {
    let root = fixtures::root();
    let home = root.root().join("home").join(".ctxloom");
    fixtures::mkdirs(config_files::home_library(&home));
    if let Some(text) = text {
        fixtures::put_mode(
            config_files::home_library(&home).join(config_files::CONFIG_FILE_NAME),
            text,
            0o644,
        );
    }
    (root, home)
}

/// No config file is a config that reads: every key takes its default.
#[test]
fn a_home_without_a_config_file_reads() {
    let (_root, home) = home_with(None);
    let config = home_config(&fixtures::fs(), &home).expect("it reads");
    assert_eq!(config.drain_timeout(), None);
}

/// A config that is not YAML is an error, never silently a default.
#[test]
fn a_home_config_that_is_not_yaml_does_not_read() {
    let (_root, home) = home_with(Some("schema_version: [unclosed\n"));
    let error = home_config(&fixtures::fs(), &home).expect_err("it does not read");
    assert!(
        matches!(
            error,
            library_application::AppError::ConfigUnparsable { .. }
        ),
        "{error:?}"
    );
}
