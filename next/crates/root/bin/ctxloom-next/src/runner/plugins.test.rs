use std::path::Path;
use std::sync::Arc;

use file_system::{Fs, Perms};
use process_env::EnvSnapshot;
use test_dir::TestDir;

use super::of_person;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn env(vars: &[(&str, &Path)]) -> EnvSnapshot {
    let flavor = EnvSnapshot::of([("X", "y")]).flavor();
    let vars: Vec<(std::ffi::OsString, std::ffi::OsString)> = vars
        .iter()
        .map(|(k, v)| ((*k).into(), v.as_os_str().to_owned()))
        .collect();
    EnvSnapshot::from_parts(flavor, Ok("/".into()), "/tmp".into(), vars)
}

fn put(path: &Path, text: &str) {
    let fs = fs();
    fs.create_dir_all(path.parent().unwrap(), os::Mode::DIR)
        .unwrap();
    fs.write_atomic(path, text.as_bytes(), Perms::Exact(os::Mode::FILE))
        .unwrap();
}

/// Her plugins are the folder `plugins` of `.claude` in her home, with her settings read as they are now.
#[test]
fn test_her_plugins_are_the_plugins_folder_of_her_claude_folder_and_her_settings() {
    let dir = TestDir::new("plugins-home");
    put(
        &dir.path().join(".claude/plugins/installed_plugins.json"),
        "{}",
    );
    put(
        &dir.path().join(".claude/settings.json"),
        r#"{"enabledPlugins":{"a@b":true}}"#,
    );
    let got = of_person(&env(&[("HOME", dir.path())]), fs().as_ref()).unwrap();
    assert_eq!(
        got.plugins_dir,
        dir.path().join(".claude/plugins").display().to_string()
    );
    assert_eq!(
        got.settings.as_deref(),
        Some(br#"{"enabledPlugins":{"a@b":true}}"#.as_slice())
    );
}

/// Where she set her own configuration folder, that is the one.
#[test]
fn test_her_own_configuration_folder_is_the_one_where_she_set_it() {
    let dir = TestDir::new("plugins-config-dir");
    let elsewhere = dir.path().join("elsewhere");
    put(&elsewhere.join("plugins/x"), "");
    let got = of_person(
        &env(&[("HOME", dir.path()), ("CLAUDE_CONFIG_DIR", &elsewhere)]),
        fs().as_ref(),
    )
    .unwrap();
    assert_eq!(
        got.plugins_dir,
        elsewhere.join("plugins").display().to_string()
    );
    assert_eq!(got.settings, None);
}

/// No plugins folder, no plugins: a worker is not told of a folder that is not there. Nor without a home.
#[test]
fn test_without_a_plugins_folder_or_a_home_she_has_no_plugins() {
    let dir = TestDir::new("plugins-none");
    assert!(of_person(&env(&[("HOME", dir.path())]), fs().as_ref()).is_none());
    assert!(of_person(&env(&[]), fs().as_ref()).is_none());
}
