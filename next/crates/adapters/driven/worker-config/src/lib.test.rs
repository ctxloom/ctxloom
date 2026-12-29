use std::path::Path;
use std::time::Duration;

use coded_diagnostic::catalog::check;
use coded_diagnostic::Diagnostic;
use file_system::{Fs, Perms};
use test_dir::TestDir;
use worker_ports::{Mode, Place, SettingValue};

use super::*;

/// A stand-in for the program's own reading, which the root hands in: it knows a few modes by name, enough to tell the answers
/// apart. The reading of the real modes is proved where the adapter is (`engine-claude`) and end to end in `ctxloom-next`.
fn reading(settings: Option<&str>) -> Mode {
    let mode = settings
        .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
        .and_then(|doc| doc.get("defaultMode").cloned());
    match mode.as_ref().map(serde_json::Value::as_str) {
        None => Mode::Unset,
        Some(Some("default" | "plan")) => Mode::Asks,
        Some(Some("bypassPermissions")) => Mode::NoPrompts,
        Some(Some("dontAsk")) => Mode::Unsupported("dontAsk".into()),
        _ => Mode::Unknown {
            allowed: vec!["default".into(), "plan".into(), "bypassPermissions".into()],
        },
    }
}

fn fs() -> file_system::Os {
    file_system::Os::new(os::host(), Path::new("/")).unwrap()
}

fn write(dir: &TestDir, name: &str, text: &str) {
    let path = dir.path().join(name);
    fs().create_dir_all(path.parent().unwrap(), os::Mode::DIR)
        .unwrap();
    fs().write_atomic(&path, text.as_bytes(), Perms::Exact(os::Mode::FILE))
        .unwrap();
}

#[test]
fn the_catalog_has_a_message_for_every_error_and_no_other() {
    assert_eq!(check(EN_US.0, EN_US.1, &diagnostic_samples()), vec![]);
}

// --- roles ------------------------------------------------------------------------------------------------------------------

#[test]
fn a_role_is_read_with_every_key_of_the_plan() {
    let dir = TestDir::new("worker-config-role");
    write(
        &dir,
        "roles/developer.json",
        r#"{"program":"/bin/agent","model":"m1","effort":"high","settings":{"allow":["Bash"]},
            "guidance":["/g/one.md","/g/two.md"],"place":"host","same_folder":true}"#,
    );
    let read = read_role(&fs(), dir.path(), "developer", reading)
        .unwrap()
        .unwrap();
    assert_eq!(read.role.name, "developer");
    assert_eq!(read.role.program, "/bin/agent");
    assert_eq!(read.role.model, "m1");
    assert_eq!(read.role.effort, "high");
    assert_eq!(read.role.place, Place::Host);
    assert!(read.role.same_folder);
    assert!(read.role.settings.as_deref().unwrap().contains("Bash"));
    assert_eq!(read.guidance.len(), 2);
    assert!(!read.prompts_off());
}

#[test]
fn a_role_without_a_file_is_none_and_the_names_are_those_of_the_files() {
    let dir = TestDir::new("worker-config-names");
    assert_eq!(
        read_role(&fs(), dir.path(), "nobody", reading).unwrap(),
        None
    );
    assert_eq!(role_names(&fs(), dir.path()), Vec::<String>::new());
    write(&dir, "roles/b.json", r#"{"program":"p","place":"host"}"#);
    write(&dir, "roles/a.json", r#"{"program":"p","place":"host"}"#);
    write(&dir, "roles/readme.txt", "no");
    assert_eq!(role_names(&fs(), dir.path()), vec!["a", "b"]);
}

#[test]
fn a_role_that_leaves_its_prompts_off_says_so() {
    let dir = TestDir::new("worker-config-off");
    write(
        &dir,
        "roles/free.json",
        r#"{"program":"p","place":"host","settings":{"defaultMode":"bypassPermissions"}}"#,
    );
    assert!(read_role(&fs(), dir.path(), "free", reading)
        .unwrap()
        .unwrap()
        .prompts_off());
}

/// An unknown key is an error that names the file, the key and the keys it may have.
#[test]
fn an_unknown_key_names_the_file_the_key_and_the_keys_there_are() {
    let dir = TestDir::new("worker-config-key");
    write(
        &dir,
        "roles/dev.json",
        r#"{"program":"p","place":"host","modle":"x"}"#,
    );
    let error = read_role(&fs(), dir.path(), "dev", reading).unwrap_err();
    assert_eq!(error.code(), "worker-config-bad-key");
    let (file, key, allowed) = error.parts();
    assert!(file.ends_with("roles/dev.json"));
    assert_eq!(key, "modle");
    assert!(allowed.iter().any(|a| a == "same_folder"));
    assert!(error.to_string().contains("modle"));
}

#[test]
fn a_wrong_value_names_the_file_the_key_and_what_it_may_be() {
    let dir = TestDir::new("worker-config-value");
    write(&dir, "roles/dev.json", r#"{"program":"p","place":"moon"}"#);
    let error = read_role(&fs(), dir.path(), "dev", reading).unwrap_err();
    assert_eq!(error.code(), "worker-config-bad-value");
    let (_, key, allowed) = error.parts();
    assert_eq!(key, "place");
    assert_eq!(allowed, vec!["host", "container"]);

    write(
        &dir,
        "roles/dev.json",
        r#"{"program":"p","place":"host","same_folder":"yes"}"#,
    );
    let error = read_role(&fs(), dir.path(), "dev", reading).unwrap_err();
    assert_eq!(error.parts().1, "same_folder");
    write(
        &dir,
        "roles/dev.json",
        r#"{"program":"p","place":"host","guidance":"one.md"}"#,
    );
    assert_eq!(
        read_role(&fs(), dir.path(), "dev", reading)
            .unwrap_err()
            .parts()
            .1,
        "guidance"
    );
}

#[test]
fn a_role_needs_a_program_and_is_json() {
    let dir = TestDir::new("worker-config-program");
    write(&dir, "roles/dev.json", r#"{"model":"m"}"#);
    let error = read_role(&fs(), dir.path(), "dev", reading).unwrap_err();
    assert_eq!(error.code(), "worker-config-missing-key");
    write(&dir, "roles/dev.json", "not json");
    assert_eq!(
        read_role(&fs(), dir.path(), "dev", reading)
            .unwrap_err()
            .code(),
        "worker-config-not-json"
    );
    write(&dir, "roles/dev.json", "[1]");
    assert_eq!(
        read_role(&fs(), dir.path(), "dev", reading)
            .unwrap_err()
            .code(),
        "worker-config-not-json"
    );
}

#[test]
fn a_name_in_the_file_must_be_the_name_of_the_file() {
    let dir = TestDir::new("worker-config-name");
    write(
        &dir,
        "roles/dev.json",
        r#"{"name":"dev","program":"p","place":"host"}"#,
    );
    assert!(read_role(&fs(), dir.path(), "dev", reading)
        .unwrap()
        .is_some());
    write(
        &dir,
        "roles/dev.json",
        r#"{"name":"other","program":"p","place":"host"}"#,
    );
    let error = read_role(&fs(), dir.path(), "dev", reading).unwrap_err();
    assert_eq!(error.code(), "worker-config-bad-value");
    assert_eq!(error.parts().1, "name");
}

// --- settings ---------------------------------------------------------------------------------------------------------------

#[test]
fn without_a_file_every_setting_is_ctxlooms_own_choice() {
    let dir = TestDir::new("worker-config-defaults");
    let settings = read_settings(&fs(), dir.path()).unwrap();
    let listed = settings.listing();
    let times: Vec<(String, Duration)> = listed
        .iter()
        .filter_map(|s| match s.value {
            SettingValue::Time(t) => Some((s.name.clone(), t)),
            SettingValue::Flag(_)
            | SettingValue::List(_)
            | SettingValue::Bytes(_)
            | SettingValue::Text(_) => None,
        })
        .collect();
    assert_eq!(
        times,
        vec![
            ("ask.wait".to_owned(), Duration::from_secs(300)),
            (
                "child.give-up-after".to_owned(),
                Duration::from_secs(24 * 3600)
            ),
            ("child.longest-wait".to_owned(), Duration::from_secs(300)),
            ("stop.wait".to_owned(), Duration::from_secs(10)),
            ("upgrade.turn-wait".to_owned(), Duration::from_secs(600)),
        ]
    );
    assert!(listed.iter().all(|s| s.file.is_none()));
    assert!(!settings.allow_prompts_off_on_host);
    assert_eq!(
        listed
            .iter()
            .find(|s| s.name == "allow_prompts_off_on_host")
            .unwrap()
            .value,
        SettingValue::Flag(false)
    );
    assert_eq!(settings.title_model, "haiku", "ctxloom's own choice");
    assert_eq!(
        listed.last().unwrap().value,
        SettingValue::Text("haiku".into()),
        "config show names the model that makes titles"
    );
}

#[test]
fn an_empty_title_model_is_listed_as_none_made() {
    let dir = TestDir::new("worker-config-title-model");
    write(&dir, "config.json", r#"{"title.model":""}"#);
    let settings = read_settings(&fs(), dir.path()).unwrap();
    let listed = settings.listing();
    let shown = listed.iter().find(|s| s.name == "title.model").unwrap();
    assert_eq!(shown.value, SettingValue::Text(String::new()));
    assert!(shown.file.is_some(), "it came from the file");
}

#[test]
fn what_a_close_does_with_ignored_files_is_set_by_two_settings_with_ctxlooms_own_defaults() {
    let dir = TestDir::new("worker-config-ignored-defaults");
    let settings = read_settings(&fs(), dir.path()).unwrap();
    let listed = settings.listing();
    let find = |name: &str| {
        listed
            .iter()
            .find(|s| s.name == name)
            .unwrap()
            .value
            .clone()
    };
    assert_eq!(
        find("tree.build-folders"),
        SettingValue::List(
            [
                "target",
                "node_modules",
                "dist",
                "build",
                ".venv",
                "__pycache__"
            ]
            .map(String::from)
            .to_vec()
        )
    );
    assert_eq!(find("tree.ignored-size"), SettingValue::Bytes(1024 * 1024));
    let rule = settings.ignored_rule();
    assert_eq!(rule.max_bytes, 1024 * 1024);
    assert!(rule.build_folders.contains(&"node_modules".to_owned()));
}

#[test]
fn the_build_folders_and_the_size_are_read_from_the_file_and_name_it() {
    let dir = TestDir::new("worker-config-ignored-set");
    write(
        &dir,
        "config.json",
        r#"{"tree.build-folders":["out","cache"],"tree.ignored-size":2048}"#,
    );
    let settings = read_settings(&fs(), dir.path()).unwrap();
    let rule = settings.ignored_rule();
    assert_eq!(rule.build_folders, ["out", "cache"]);
    assert_eq!(rule.max_bytes, 2048);
    let file = dir.path().join("config.json");
    let listed = settings.listing();
    let named = |name: &str| listed.iter().find(|s| s.name == name).unwrap().file.clone();
    assert_eq!(named("tree.build-folders").as_deref(), Some(file.as_path()));
    assert_eq!(named("tree.ignored-size").as_deref(), Some(file.as_path()));
}

#[test]
fn a_build_folder_that_is_no_name_and_a_size_that_is_no_number_are_errors_naming_the_key() {
    let dir = TestDir::new("worker-config-ignored-bad");
    for (text, key) in [
        (r#"{"tree.build-folders":"target"}"#, "tree.build-folders"),
        (r#"{"tree.build-folders":["a/b"]}"#, "tree.build-folders"),
        (r#"{"tree.build-folders":[""]}"#, "tree.build-folders"),
        (r#"{"tree.build-folders":[1]}"#, "tree.build-folders"),
        (r#"{"tree.ignored-size":"1M"}"#, "tree.ignored-size"),
        (r#"{"tree.ignored-size":-1}"#, "tree.ignored-size"),
    ] {
        write(&dir, "config.json", text);
        let error = read_settings(&fs(), dir.path()).unwrap_err();
        assert_eq!(error.code(), "worker-config-bad-value", "{text}");
        assert_eq!(error.parts().1, key, "{text}");
    }
}

#[test]
fn a_setting_in_the_file_is_read_as_ctxloom_writes_a_time_and_names_its_file() {
    let dir = TestDir::new("worker-config-set");
    write(
        &dir,
        "config.json",
        r#"{"child.longest-wait":"1m","ask.wait":"1h 30m","allow_prompts_off_on_host":true}"#,
    );
    let settings = read_settings(&fs(), dir.path()).unwrap();
    assert_eq!(settings.child_longest_wait, Duration::from_secs(60));
    assert_eq!(settings.ask_wait, Duration::from_secs(5400));
    assert!(settings.allow_prompts_off_on_host);
    let listed = settings.listing();
    let file = dir.path().join("config.json");
    let longest = listed
        .iter()
        .find(|s| s.name == "child.longest-wait")
        .unwrap();
    assert_eq!(longest.file.as_deref(), Some(file.as_path()));
    let stop = listed.iter().find(|s| s.name == "stop.wait").unwrap();
    assert_eq!(stop.file, None);
}

#[test]
fn an_unknown_setting_and_a_wrong_value_are_errors_that_name_the_file_and_the_key() {
    let dir = TestDir::new("worker-config-bad");
    write(&dir, "config.json", r#"{"ask.waitt":"1m"}"#);
    let error = read_settings(&fs(), dir.path()).unwrap_err();
    assert_eq!(error.code(), "worker-config-bad-key");
    assert_eq!(error.parts().1, "ask.waitt");
    assert!(error.parts().2.iter().any(|a| a == "ask.wait"));

    write(&dir, "config.json", r#"{"ask.wait":"soon"}"#);
    let error = read_settings(&fs(), dir.path()).unwrap_err();
    assert_eq!(error.code(), "worker-config-bad-value");
    assert_eq!(error.parts().1, "ask.wait");
    assert!(error.parts().0.ends_with("config.json"));

    write(&dir, "config.json", r#"{"ask.wait":300}"#);
    assert_eq!(
        read_settings(&fs(), dir.path()).unwrap_err().parts().1,
        "ask.wait"
    );
    write(&dir, "config.json", r#"{"allow_prompts_off_on_host":"on"}"#);
    assert_eq!(
        read_settings(&fs(), dir.path()).unwrap_err().parts().1,
        "allow_prompts_off_on_host"
    );
}

#[test]
fn an_unreadable_file_is_said_and_a_missing_one_is_not_an_error() {
    let dir = TestDir::new("worker-config-unreadable");
    // A directory where the file should be cannot be read as a file.
    fs().create_dir_all(&dir.path().join("config.json"), os::Mode::DIR)
        .unwrap();
    assert_eq!(
        read_settings(&fs(), dir.path()).unwrap_err().code(),
        "worker-config-unreadable"
    );
    let _ = fs().exists(dir.path());
}

// --- what a role may be opened as -----------------------------------------------------------------------------------------------

use worker_ports::Refusal;

fn settings_with(dir: &TestDir, text: Option<&str>) -> Settings {
    if let Some(text) = text {
        write(dir, "config.json", text);
    }
    read_settings(&fs(), dir.path()).unwrap()
}

#[test]
fn a_role_that_there_is_not_is_refused_and_the_roles_that_there_are_are_named() {
    let dir = TestDir::new("worker-config-admit-none");
    write(
        &dir,
        "roles/developer.json",
        r#"{"program":"p","place":"host"}"#,
    );
    write(
        &dir,
        "roles/planner.json",
        r#"{"program":"p","place":"host"}"#,
    );
    let settings = settings_with(&dir, None);
    assert_eq!(
        admit_role(&fs(), dir.path(), "fix", &settings, reading).unwrap_err(),
        Refusal::NoSuchRole {
            role: "fix".into(),
            roles: vec!["developer".into(), "planner".into()]
        }
    );
}

#[test]
fn a_role_with_a_fault_in_its_file_is_refused_with_the_file_the_key_and_what_it_may_be() {
    let dir = TestDir::new("worker-config-admit-invalid");
    write(&dir, "roles/dev.json", r#"{"program":"p","place":"moon"}"#);
    let settings = settings_with(&dir, None);
    let Refusal::RoleInvalid {
        role,
        file,
        key,
        allowed,
        problem,
    } = admit_role(&fs(), dir.path(), "dev", &settings, reading).unwrap_err()
    else {
        panic!("not a fault of the file");
    };
    assert_eq!((role.as_str(), key.as_str()), ("dev", "place"));
    assert!(file.ends_with("roles/dev.json"));
    assert_eq!(allowed, vec!["host", "container"]);
    assert_eq!(problem, "worker-config-bad-value");
}

#[test]
fn a_role_that_says_container_is_refused() {
    let dir = TestDir::new("worker-config-admit-container");
    write(
        &dir,
        "roles/box.json",
        r#"{"program":"p","place":"container"}"#,
    );
    let settings = settings_with(&dir, None);
    assert_eq!(
        admit_role(&fs(), dir.path(), "box", &settings, reading).unwrap_err(),
        Refusal::NoContainer { role: "box".into() }
    );
}

/// RUN-LIFE-006: a role that does not say where its agent runs is refused, and the refusal names both places.
#[test]
fn a_role_that_names_no_place_is_refused() {
    let dir = TestDir::new("worker-config-role");
    write(&dir, "roles/dev.json", r#"{"program":"p"}"#);
    let error = read_role(&fs(), dir.path(), "dev", reading).unwrap_err();
    let (_, key, allowed) = error.parts();
    assert_eq!(key, "place");
    assert!(allowed.iter().any(|a| a == "host") && allowed.iter().any(|a| a == "container"));
}

/// RUN-PLACE: prompts off is refused on the host unless the setting allows it, and then the opening says so.
#[test]
fn a_role_with_its_prompts_off_is_refused_unless_the_setting_allows_it_and_then_says_so() {
    let dir = TestDir::new("worker-config-admit-off");
    write(
        &dir,
        "roles/free.json",
        r#"{"program":"p","place":"host","settings":{"defaultMode":"bypassPermissions"}}"#,
    );
    write(&dir, "roles/asks.json", r#"{"program":"p","place":"host"}"#);
    let off = settings_with(&dir, None);
    assert_eq!(
        admit_role(&fs(), dir.path(), "free", &off, reading).unwrap_err(),
        Refusal::PromptsOff {
            role: "free".into()
        }
    );
    assert!(
        !admit_role(&fs(), dir.path(), "asks", &off, reading)
            .unwrap()
            .prompts_off
    );
    let on = settings_with(&dir, Some(r#"{"allow_prompts_off_on_host":true}"#));
    let admitted = admit_role(&fs(), dir.path(), "free", &on, reading).unwrap();
    assert!(admitted.prompts_off);
    assert_eq!(admitted.file.role.name, "free");
}

// --- every mode that leaves the prompts off ----------------------------------------------------------------------------------------------

fn with_mode(dir: &TestDir, mode: &str) -> Result<Option<RoleFile>, ConfigError> {
    write(
        dir,
        "roles/m.json",
        &format!(r#"{{"program":"p","place":"host","settings":{{"defaultMode":"{mode}"}}}}"#),
    );
    read_role(&fs(), dir.path(), "m", reading)
}

/// A mode that the reading calls prompts-off makes the role prompts-off; the modes that ask are let through, and a mode that is not known is refused, not let through.
#[test]
fn every_mode_that_does_not_ask_is_prompts_off_and_a_mode_not_known_is_an_error() {
    let dir = TestDir::new("worker-config-modes");
    assert!(with_mode(&dir, "bypassPermissions")
        .unwrap()
        .unwrap()
        .prompts_off());
    for asks in ["default", "plan"] {
        assert!(
            !with_mode(&dir, asks).unwrap().unwrap().prompts_off(),
            "{asks}"
        );
    }
    let error = with_mode(&dir, "yolo").unwrap_err();
    assert_eq!(error.code(), "worker-config-bad-value");
    let (_, key, allowed) = error.parts();
    assert_eq!(key, "settings.defaultMode");
    assert!(allowed.iter().any(|a| a == "bypassPermissions"));
    // A mode that is no text is not known either.
    write(
        &dir,
        "roles/m.json",
        r#"{"program":"p","place":"host","settings":{"defaultMode":1}}"#,
    );
    assert!(read_role(&fs(), dir.path(), "m", reading).is_err());
}

/// `dontAsk` denies instead of asking: it is no prompts-off mode, and the host does not support it yet, whatever the setting.
#[test]
fn dont_ask_is_refused_as_not_supported_and_not_as_prompts_off() {
    let dir = TestDir::new("worker-config-dontask");
    write(
        &dir,
        "roles/d.json",
        r#"{"program":"p","place":"host","settings":{"defaultMode":"dontAsk"}}"#,
    );
    for allow in [None, Some(r#"{"allow_prompts_off_on_host":true}"#)] {
        let settings = settings_with(&dir, allow);
        assert_eq!(
            admit_role(&fs(), dir.path(), "d", &settings, reading).unwrap_err(),
            Refusal::ModeNotSupported {
                role: "d".into(),
                mode: "dontAsk".into()
            }
        );
    }
}

/// The role's `settings` are claude's permissions document itself (it is written as the `permissions` of claude's settings file), so
/// `permissions` inside it has no effect there: the role that writes the mode in that form is refused, naming the right one, and
/// never admitted as a role that asks.
#[test]
fn a_mode_written_inside_a_permissions_key_is_refused_naming_the_right_form() {
    let dir = TestDir::new("worker-config-nested");
    write(
        &dir,
        "roles/n.json",
        r#"{"program":"p","place":"host","settings":{"permissions":{"defaultMode":"bypassPermissions"}}}"#,
    );
    let error = read_role(&fs(), dir.path(), "n", reading).unwrap_err();
    assert_eq!(error.code(), "worker-config-bad-value");
    let (_, key, allowed) = error.parts();
    assert_eq!(key, "settings.permissions");
    assert!(
        allowed.iter().any(|a| a.contains("defaultMode")),
        "{allowed:?}"
    );
    for allow in [None, Some(r#"{"allow_prompts_off_on_host":true}"#)] {
        let settings = settings_with(&dir, allow);
        assert!(matches!(
            admit_role(&fs(), dir.path(), "n", &settings, reading).unwrap_err(),
            Refusal::RoleInvalid { .. }
        ));
    }
}

#[test]
fn the_model_that_makes_titles_is_a_setting_and_an_empty_one_makes_none() {
    let dir = TestDir::new("worker-config-title");
    write(&dir, "config.json", r#"{"title.model":"sonnet"}"#);
    assert_eq!(
        read_settings(&fs(), dir.path()).expect("read").title_model,
        "sonnet"
    );
    write(&dir, "config.json", r#"{"title.model":""}"#);
    assert_eq!(
        read_settings(&fs(), dir.path()).expect("read").title_model,
        ""
    );
    write(&dir, "config.json", r#"{"title.model":7}"#);
    assert_eq!(
        read_settings(&fs(), dir.path()).expect_err("bad").parts().1,
        "title.model"
    );
}

#[test]
fn the_directory_of_todays_ctxloom_is_a_setting_that_is_empty_unless_set_and_must_be_absolute() {
    let dir = TestDir::new("worker-config-library-dir");
    let none = read_settings(&fs(), dir.path()).unwrap();
    assert_eq!(none.library_dir, "", "empty: ~/.ctxloom of the account");
    write(&dir, "config.json", r#"{"library.dir":"/data/ctxloom"}"#);
    let set = read_settings(&fs(), dir.path()).unwrap();
    assert_eq!(set.library_dir, "/data/ctxloom");
    let listed = set.listing();
    let shown = listed.iter().find(|s| s.name == "library.dir").unwrap();
    assert_eq!(shown.value, SettingValue::Text("/data/ctxloom".into()));
    assert!(shown.file.is_some());
    write(&dir, "config.json", r#"{"library.dir":"relative/dir"}"#);
    assert!(
        read_settings(&fs(), dir.path()).is_err(),
        "a relative path means nothing to a daemon"
    );
}

// --- the projects that the person trusts ---------------------------------------------------------------------------------------------

#[test]
fn a_trusted_project_is_read_with_its_path_and_the_digest_of_what_was_shown() {
    let dir = TestDir::new("worker-config-trust-read");
    let none = settings_with(&dir, None);
    assert!(none.trusted.is_empty());
    let set = settings_with(
        &dir,
        Some(r#"{"trust.projects":[{"path":"/p/.ctxloom","digest":"abc"}]}"#),
    );
    assert_eq!(
        set.trusted,
        [TrustedProject {
            path: "/p/.ctxloom".into(),
            digest: "abc".into(),
            folder: String::new(),
        }]
    );
    let listed = set.listing();
    let shown = listed.iter().find(|s| s.name == "trust.projects").unwrap();
    assert_eq!(shown.value, SettingValue::List(vec!["/p/.ctxloom".into()]));
    assert!(shown.file.is_some());
}

#[test]
fn a_trust_entry_that_is_not_a_path_and_a_digest_is_refused_by_its_key() {
    let dir = TestDir::new("worker-config-trust-bad");
    for text in [
        r#"{"trust.projects":"/p"}"#,
        r#"{"trust.projects":[{"path":"/p"}]}"#,
        r#"{"trust.projects":[{"path":"","digest":"a"}]}"#,
        r#"{"trust.projects":[{"path":"rel","digest":"a"}]}"#,
        r#"{"trust.projects":[{"path":"/p","digest":"a","more":1}]}"#,
    ] {
        write(&dir, "config.json", text);
        let got = read_settings(&fs(), dir.path());
        let Err(ConfigError::BadValue { key, .. }) = got else {
            panic!("{text}: {got:?}");
        };
        assert_eq!(key, "trust.projects", "{text}");
    }
}

#[test]
fn trusting_a_project_keeps_the_other_keys_and_replaces_the_entry_of_the_same_path() {
    let dir = TestDir::new("worker-config-trust-write");
    write(&dir, "config.json", r#"{"ask.wait":"2m","title.model":""}"#);
    trust_project(&fs(), dir.path(), "/p/.ctxloom", "one").unwrap();
    trust_project(&fs(), dir.path(), "/q/.ctxloom", "two").unwrap();
    trust_project(&fs(), dir.path(), "/p/.ctxloom", "three").unwrap();
    let got = read_settings(&fs(), dir.path()).unwrap();
    assert_eq!(got.ask_wait, Duration::from_secs(120));
    assert_eq!(got.title_model, "");
    let digests: Vec<(&str, &str)> = got
        .trusted
        .iter()
        .map(|t| (t.path.as_str(), t.digest.as_str()))
        .collect();
    assert_eq!(digests, [("/p/.ctxloom", "three"), ("/q/.ctxloom", "two")]);
}

#[test]
fn a_yes_in_a_folder_of_the_project_is_kept_beside_the_projects_own_and_replaces_only_its_own() {
    let dir = TestDir::new("worker-config-trust-folder");
    trust_project(&fs(), dir.path(), "/p/.ctxloom", "root").unwrap();
    trust_project_in(&fs(), dir.path(), "/p/.ctxloom", "sub", "one").unwrap();
    trust_project_in(&fs(), dir.path(), "/p/.ctxloom", "sub", "two").unwrap();
    trust_project(&fs(), dir.path(), "/p/.ctxloom", "root2").unwrap();
    let got = read_settings(&fs(), dir.path()).unwrap();
    let kept: Vec<(&str, &str)> = got
        .trusted
        .iter()
        .map(|t| (t.folder.as_str(), t.digest.as_str()))
        .collect();
    assert_eq!(kept, [("", "root2"), ("sub", "two")]);
}

/// The write of a yes is taken under a lock on the home: while another holds it nothing is written, and the person's file is as it was.
#[test]
fn a_yes_is_not_written_while_another_writer_holds_the_lock_and_leaves_the_file_as_it_was() {
    let dir = TestDir::new("worker-config-trust-locked");
    write(&dir, "config.json", r#"{"ask.wait":"2m"}"#);
    let held = file_lock::lock_within(
        &fs(),
        &dir.path().join("config.lock"),
        Duration::from_secs(1),
    )
    .expect("the lock");
    let got = trust_project_waiting(
        &fs(),
        dir.path(),
        "/p/.ctxloom",
        "",
        "one",
        Duration::from_millis(100),
    );
    assert!(
        matches!(got, Err(ConfigError::Unwritable { .. })),
        "{got:?}"
    );
    assert_eq!(
        fs().read_to_string(&dir.path().join("config.json"))
            .unwrap(),
        r#"{"ask.wait":"2m"}"#
    );
    drop(held);
    trust_project(&fs(), dir.path(), "/p/.ctxloom", "one").expect("written once the lock is free");
}

/// What the person's editor saved while the yes waited for the lock is read again inside it, and stays.
#[test]
fn what_was_saved_while_the_yes_waited_for_the_lock_is_read_again_and_kept() {
    let dir = TestDir::new("worker-config-trust-reread");
    write(&dir, "config.json", r#"{"ask.wait":"2m"}"#);
    let held = file_lock::lock_within(
        &fs(),
        &dir.path().join("config.lock"),
        Duration::from_secs(1),
    )
    .expect("the lock");
    let data = dir.path().to_path_buf();
    let waiting = std::thread::spawn(move || {
        trust_project_waiting(
            &fs(),
            &data,
            "/p/.ctxloom",
            "",
            "one",
            Duration::from_secs(10),
        )
    });
    // Her editor saves while the yes waits; the lock is let go after.
    write(&dir, "config.json", r#"{"ask.wait":"4m"}"#);
    drop(held);
    waiting.join().expect("joined").expect("written");
    let got = read_settings(&fs(), dir.path()).unwrap();
    assert_eq!(got.ask_wait, Duration::from_secs(240), "her save is kept");
    assert_eq!(got.trusted.len(), 1);
}

/// Two commands at the same moment keep both yeses.
#[test]
fn yeses_given_at_the_same_moment_are_all_kept() {
    let dir = TestDir::new("worker-config-trust-many");
    let data = dir.path().to_path_buf();
    let threads: Vec<_> = (0..8)
        .map(|n| {
            let data = data.clone();
            std::thread::spawn(move || {
                trust_project(&fs(), &data, &format!("/p{n}/.ctxloom"), "d").expect("written");
            })
        })
        .collect();
    for t in threads {
        t.join().expect("joined");
    }
    assert_eq!(read_settings(&fs(), &data).unwrap().trusted.len(), 8);
}

#[test]
fn trusting_does_not_overwrite_a_file_that_cannot_be_read_as_settings() {
    let dir = TestDir::new("worker-config-trust-spoiled");
    write(&dir, "config.json", "{\"ask.wait\":");
    let got = trust_project(&fs(), dir.path(), "/p/.ctxloom", "one");
    assert!(matches!(got, Err(ConfigError::NotJson { .. })), "{got:?}");
    assert_eq!(
        fs().read_to_string(&dir.path().join("config.json"))
            .unwrap(),
        "{\"ask.wait\":",
        "the person's file is as it was"
    );
    write(&dir, "config.json", r#"{"modle":1}"#);
    assert!(matches!(
        trust_project(&fs(), dir.path(), "/p/.ctxloom", "one"),
        Err(ConfigError::BadKey { .. })
    ));
}

#[test]
fn trusting_in_a_home_without_a_settings_file_makes_one() {
    let dir = TestDir::new("worker-config-trust-new");
    trust_project(
        &fs(),
        dir.path().join("fresh").as_path(),
        "/p/.ctxloom",
        "one",
    )
    .unwrap();
    let got = read_settings(&fs(), &dir.path().join("fresh")).unwrap();
    assert_eq!(got.trusted.len(), 1);
}

// --- the guards that the person lets be lost (AGENT-GUARD-001) -----------------------------------------------------------------

#[test]
fn no_role_may_lose_a_guard_unless_the_persons_own_file_names_it() {
    let dir = TestDir::new("worker-config-guards");
    let settings = read_settings(&fs(), dir.path()).unwrap();
    assert!(settings.allow_lost_guards_for.is_empty());
    let listed = settings.listing();
    let line = listed
        .iter()
        .find(|s| s.name == "guards.allow-lost-for")
        .unwrap();
    assert_eq!(line.value, SettingValue::List(Vec::new()));
    assert!(line.file.is_none());
    write(
        &dir,
        "config.json",
        r#"{"guards.allow-lost-for":["developer","reviewer"]}"#,
    );
    let settings = read_settings(&fs(), dir.path()).unwrap();
    assert_eq!(settings.allow_lost_guards_for, ["developer", "reviewer"]);
    assert_eq!(
        settings
            .listing()
            .iter()
            .find(|s| s.name == "guards.allow-lost-for")
            .unwrap()
            .file
            .as_deref(),
        Some(dir.path().join("config.json").as_path())
    );
}

#[test]
fn a_guards_setting_that_is_no_list_of_role_names_is_an_error_naming_the_key() {
    let dir = TestDir::new("worker-config-guards-bad");
    for text in [
        r#"{"guards.allow-lost-for":"developer"}"#,
        r#"{"guards.allow-lost-for":[""]}"#,
        r#"{"guards.allow-lost-for":["a/b"]}"#,
        r#"{"guards.allow-lost-for":[1]}"#,
    ] {
        write(&dir, "config.json", text);
        let error = read_settings(&fs(), dir.path()).unwrap_err();
        assert_eq!(error.code(), "worker-config-bad-value", "{text}");
        assert_eq!(error.parts().1, "guards.allow-lost-for", "{text}");
    }
}
