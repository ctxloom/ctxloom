use std::path::Path;
use std::time::Duration;

use coded_diagnostic::catalog::check;
use coded_diagnostic::Diagnostic;
use file_system::{Fs, Perms};
use test_dir::TestDir;
use worker_ports::SettingValue;

use super::*;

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
            ("runner.connect-wait".to_owned(), Duration::from_secs(30)),
            ("companions.within".to_owned(), Duration::from_secs(3)),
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
        r#"{"child.longest-wait":"1m","ask.wait":"1h 30m","runner.connect-wait":"45s","allow_prompts_off_on_host":true}"#,
    );
    let settings = read_settings(&fs(), dir.path()).unwrap();
    assert_eq!(settings.runner_connect_wait, Duration::from_secs(45));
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

// --- the settings that are read for the program ---------------------------------------------------------------------------------

fn settings_with(dir: &TestDir, text: Option<&str>) -> Settings {
    if let Some(text) = text {
        write(dir, "config.json", text);
    }
    read_settings(&fs(), dir.path()).unwrap()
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

#[test]
fn the_companion_settings_default_to_every_role_and_three_seconds_and_say_where_they_are_set() {
    let dir = TestDir::new("worker-config-companions");
    let settings = read_settings(&fs(), dir.path()).unwrap();
    assert_eq!(
        settings.companions_within,
        std::time::Duration::from_secs(3)
    );
    assert!(settings.companions_left_out_for("developer").is_empty());
    assert!(settings.leave_out_for("developer").is_empty());
    write(
        &dir,
        "config.json",
        r#"{"companions.within":"500ms","companions.left-out":{"reviewer":["acme","ltk"]},"leave-out.by-role":{"developer":["bin-companion-acme#fragments/tasks","house#mcp/search"]}}"#,
    );
    let settings = read_settings(&fs(), dir.path()).unwrap();
    assert_eq!(
        settings.companions_within,
        std::time::Duration::from_millis(500)
    );
    assert_eq!(
        settings.companions_left_out_for("reviewer"),
        ["acme", "ltk"]
    );
    assert!(settings.companions_left_out_for("developer").is_empty());
    assert_eq!(
        settings.leave_out_for("developer"),
        ["bin-companion-acme#fragments/tasks", "house#mcp/search"]
    );
    let listed = settings.listing();
    for name in [
        "companions.within",
        "companions.left-out",
        "leave-out.by-role",
    ] {
        let line = listed
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("{name}"));
        assert_eq!(
            line.file.as_deref(),
            Some(dir.path().join("config.json").as_path()),
            "{name}"
        );
    }
}

#[test]
fn a_companion_setting_that_says_what_it_may_not_is_an_error_naming_the_key() {
    let dir = TestDir::new("worker-config-companions-bad");
    for (key, text) in [
        ("companions.within", r#"{"companions.within":"soon"}"#),
        ("companions.within", r#"{"companions.within":3}"#),
        ("companions.left-out", r#"{"companions.left-out":["acme"]}"#),
        (
            "companions.left-out",
            r#"{"companions.left-out":{"developer":"acme"}}"#,
        ),
        (
            "companions.left-out",
            r#"{"companions.left-out":{"a/b":["acme"]}}"#,
        ),
        (
            "companions.left-out",
            r#"{"companions.left-out":{"developer":["a/b"]}}"#,
        ),
        (
            "leave-out.by-role",
            r#"{"leave-out.by-role":{"developer":["no-hash"]}}"#,
        ),
        (
            "leave-out.by-role",
            r#"{"leave-out.by-role":{"developer":["house#hooks/x"]}}"#,
        ),
        (
            "leave-out.by-role",
            r#"{"leave-out.by-role":{"developer":[1]}}"#,
        ),
    ] {
        write(&dir, "config.json", text);
        let error = read_settings(&fs(), dir.path()).unwrap_err();
        assert_eq!(error.code(), "worker-config-bad-value", "{text}");
        assert_eq!(error.parts().1, key, "{text}");
    }
}

// --- the way out of an agent in a container ----------------------------------------------------------------------------------------

#[test]
fn the_proxy_and_the_machines_own_public_addresses_are_the_persons_settings_and_default_to_nothing()
{
    let dir = TestDir::new("worker-config-way-defaults");
    let settings = settings_with(&dir, None);
    assert_eq!(settings.container_proxy, "");
    assert!(settings.container_own_public.is_empty());
    assert!(settings.container_proxies.is_empty());
    let listed = settings.listing();
    for name in [
        "container.proxy",
        "container.own-public-addresses",
        "container.proxies",
    ] {
        let one = listed
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("{name} is not listed"));
        assert!(one.file.is_none(), "{name}");
    }
}

#[test]
fn the_way_out_settings_are_read_and_name_their_file_in_the_listing() {
    let dir = TestDir::new("worker-config-way-read");
    let settings = settings_with(
        &dir,
        Some(
            r#"{"container.proxy":" smokescreen ","container.own-public-addresses":["203.0.113.9"],"container.proxies":{"smokescreen":{"verbose":true}}}"#,
        ),
    );
    assert_eq!(settings.container_proxy, "smokescreen");
    assert_eq!(
        settings.container_own_public,
        vec!["203.0.113.9".parse::<std::net::Ipv4Addr>().unwrap()]
    );
    assert_eq!(
        settings.container_proxies["smokescreen"]["verbose"],
        serde_json::json!(true)
    );
    let listed = settings.listing();
    let proxies = listed
        .iter()
        .find(|s| s.name == "container.proxies")
        .unwrap();
    assert_eq!(
        proxies.value,
        SettingValue::List(vec![r#"smokescreen: {"verbose":true}"#.to_owned()])
    );
    assert!(proxies.file.is_some());
}

#[test]
fn a_way_out_setting_that_says_what_it_may_not_is_an_error_naming_the_key() {
    for (text, key) in [
        (r#"{"container.proxy":3}"#, "container.proxy"),
        (
            r#"{"container.own-public-addresses":["router"]}"#,
            "container.own-public-addresses",
        ),
        (
            r#"{"container.own-public-addresses":"203.0.113.9"}"#,
            "container.own-public-addresses",
        ),
        (
            r#"{"container.proxies":{"smokescreen":3}}"#,
            "container.proxies",
        ),
        (r#"{"container.proxies":[]}"#, "container.proxies"),
    ] {
        let dir = TestDir::new("worker-config-way-bad");
        write(&dir, "config.json", text);
        assert_eq!(
            read_settings(&fs(), dir.path()).expect_err(text).parts().1,
            key,
            "{text}"
        );
    }
}

/// The memory of an agent's container is set in the person's own settings, in bytes; nothing says "half of the machine's".
#[test]
fn the_memory_of_an_agents_container_is_the_persons_setting_in_bytes_and_none_means_half_of_the_machines(
) {
    let dir = TestDir::new("worker-config-memory");
    let unset = settings_with(&dir, None);
    assert_eq!(unset.container_memory, None);
    let listed = unset.listing();
    let one = listed
        .iter()
        .find(|s| s.name == "container.memory")
        .unwrap();
    assert!(one.file.is_none());
    let dir = TestDir::new("worker-config-memory-set");
    let set = settings_with(&dir, Some(r#"{"container.memory":6442450944}"#));
    assert_eq!(set.container_memory, Some(6_442_450_944));
    let listed = set.listing();
    let one = listed
        .iter()
        .find(|s| s.name == "container.memory")
        .unwrap();
    assert_eq!(one.value, SettingValue::Bytes(6_442_450_944));
    assert!(one.file.is_some());
    for text in [
        r#"{"container.memory":"6g"}"#,
        r#"{"container.memory":0}"#,
        r#"{"container.memory":-1}"#,
    ] {
        let dir = TestDir::new("worker-config-memory-bad");
        write(&dir, "config.json", text);
        let error = read_settings(&fs(), dir.path()).unwrap_err();
        assert_eq!(error.code(), "worker-config-bad-value", "{text}");
        assert_eq!(error.parts().1, "container.memory", "{text}");
    }
}
