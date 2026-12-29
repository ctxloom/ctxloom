use std::path::Path;
use std::time::Duration;

use file_system::{Fs, Perms};
use test_dir::TestDir;
use worker_ports::SettingValue;

use super::*;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn put(dir: &TestDir, name: &str, text: &str) {
    let path = dir.path().join(name);
    fs().create_dir_all(path.parent().unwrap(), os::Mode::DIR)
        .unwrap();
    fs().write_atomic(&path, text.as_bytes(), Perms::Exact(os::Mode::PRIVATE_FILE))
        .unwrap();
}

fn asking(role: &str) -> OpenWorker {
    OpenWorker {
        role: role.into(),
        title: None,
        directory: "/work".into(),
        one_off: None,
        degraded: false,
    }
}

#[tokio::test]
async fn the_settings_are_read_from_the_data_directory_with_their_source() {
    let dir = TestDir::new("keeper-settings");
    put(&dir, "config.json", r#"{"stop.wait":"30s"}"#);
    let keeper = InterimKeeper::new(fs(), dir.path());
    let settings = keeper.settings().await.unwrap();
    let stop = settings.iter().find(|s| s.name == "stop.wait").unwrap();
    assert_eq!(stop.value, SettingValue::Time(Duration::from_secs(30)));
    assert_eq!(
        stop.file.as_deref(),
        Some(dir.path().join("config.json").as_path())
    );
    assert_eq!(
        settings.iter().find(|s| s.name == "ask.wait").unwrap().file,
        None
    );
}

#[tokio::test]
async fn a_fault_in_the_settings_file_is_a_refusal_that_names_the_file_and_the_key() {
    let dir = TestDir::new("keeper-bad-settings");
    put(&dir, "config.json", r#"{"stop.wait":"soon"}"#);
    let keeper = InterimKeeper::new(fs(), dir.path());
    let Err(PersonFailure::Refused(Refusal::ConfigInvalid { file, key, .. })) =
        keeper.settings().await
    else {
        panic!("not refused");
    };
    assert!(file.ends_with("config.json"));
    assert_eq!(key, "stop.wait");
}

#[tokio::test]
async fn a_role_is_judged_as_the_real_daemon_will_before_it_is_found_that_nothing_opens_yet() {
    let dir = TestDir::new("keeper-roles");
    put(
        &dir,
        "roles/developer.json",
        r#"{"program":"p","place":"host"}"#,
    );
    put(
        &dir,
        "roles/box.json",
        r#"{"program":"p","place":"container"}"#,
    );
    let keeper = InterimKeeper::new(fs(), dir.path());
    let call = || CallId::from("c");
    assert_eq!(
        keeper.open_worker(call(), asking("fix")).await.unwrap_err(),
        PersonFailure::Refused(Refusal::NoSuchRole {
            role: "fix".into(),
            roles: vec!["box".into(), "developer".into()]
        })
    );
    assert_eq!(
        keeper.open_worker(call(), asking("box")).await.unwrap_err(),
        PersonFailure::Refused(Refusal::NoContainer { role: "box".into() })
    );
    assert!(matches!(
        keeper
            .open_worker(call(), asking("developer"))
            .await
            .unwrap_err(),
        PersonFailure::NoBus(_)
    ));
}

/// Review of 28 December: workers may exist that the bus has not told of; "no workers", "no such worker" and "no agent runs" would be untrue.
/// Every call that needs the bus fails, saying that the daemon has no bus yet.
#[tokio::test]
async fn nothing_that_the_bus_holds_is_answered_without_it() {
    let dir = TestDir::new("keeper-none");
    let keeper = InterimKeeper::new(fs(), dir.path());
    let call = || CallId::from("c");
    let worker = || WorkerName::from("x-y");
    let no_bus = |what: &str, failure: PersonFailure| {
        assert!(
            matches!(failure, PersonFailure::NoBus(_)),
            "{what}: {failure:?}"
        );
    };
    no_bus("list_workers", keeper.list_workers().await.unwrap_err());
    no_bus("list_inbox", keeper.list_inbox(false).await.unwrap_err());
    no_bus(
        "show_worker",
        keeper.show_worker(worker()).await.unwrap_err(),
    );
    no_bus("transcript", keeper.transcript(worker()).await.unwrap_err());
    no_bus(
        "stop_worker",
        keeper.stop_worker(call(), worker()).await.unwrap_err(),
    );
    no_bus(
        "clear_worker",
        keeper.clear_worker(call(), worker()).await.unwrap_err(),
    );
    no_bus(
        "close_worker",
        keeper.close_worker(call(), worker()).await.unwrap_err(),
    );
    no_bus(
        "wait_stopped",
        keeper.wait_stopped(worker()).await.unwrap_err(),
    );
    no_bus(
        "show_entry",
        keeper.show_entry("a-b".into()).await.unwrap_err(),
    );
    no_bus(
        "resend_entry",
        keeper.resend_entry(call(), "a-b".into()).await.unwrap_err(),
    );
    no_bus(
        "stop_daemon",
        keeper.stop_daemon(call(), true).await.unwrap_err(),
    );
    // What is true without the bus is still told: the settings.
    assert!(keeper.settings().await.is_ok());
}
