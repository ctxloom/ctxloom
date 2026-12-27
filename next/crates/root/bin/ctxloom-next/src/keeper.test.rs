use std::path::Path;
use std::time::Duration;

use file_system::{Fs, Perms};
use seat_ports::SettingValue;
use test_dir::TestDir;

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

fn asking(role: &str) -> OpenSeat {
    OpenSeat {
        role: role.into(),
        title: None,
        directory: "/work".into(),
        one_off: None,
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
        keeper.open_seat(call(), asking("fix")).await.unwrap_err(),
        PersonFailure::Refused(Refusal::NoSuchRole {
            role: "fix".into(),
            roles: vec!["box".into(), "developer".into()]
        })
    );
    assert_eq!(
        keeper.open_seat(call(), asking("box")).await.unwrap_err(),
        PersonFailure::Refused(Refusal::NoContainer { role: "box".into() })
    );
    assert!(matches!(
        keeper
            .open_seat(call(), asking("developer"))
            .await
            .unwrap_err(),
        PersonFailure::NotBuilt(_)
    ));
}

#[tokio::test]
async fn there_are_no_seats_and_no_entries_and_no_agents_yet() {
    let dir = TestDir::new("keeper-none");
    let keeper = InterimKeeper::new(fs(), dir.path());
    assert!(keeper.list_seats().await.unwrap().is_empty());
    assert!(keeper.list_inbox(false).await.unwrap().is_empty());
    assert_eq!(
        keeper
            .stop_seat(CallId::from("c"), SeatName::from("x-y"))
            .await
            .unwrap_err(),
        PersonFailure::Refused(Refusal::NoSuchSeat { seat: "x-y".into() })
    );
    assert_eq!(
        keeper.stop_daemon(CallId::from("c"), true).await.unwrap(),
        DaemonStopped {
            ended: 0,
            running: 0
        }
    );
}
