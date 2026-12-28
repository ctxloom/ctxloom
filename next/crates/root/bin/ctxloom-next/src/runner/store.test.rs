//! Which record cannot be opened for being damaged, and which for something that setting it aside would not mend.

#![allow(
    clippy::disallowed_methods,
    reason = "a test makes files in its own directory and reads them back, to see what became of them"
)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use test_dir::TestDir;

use super::*;

fn fs() -> file_system::Os {
    file_system::Os::new(os::host(), Path::new("/")).unwrap()
}

fn seat() -> SeatName {
    SeatName::from("brisk-copper-moth")
}

/// A record that is no database is told as damaged, with the file and what the store said.
#[tokio::test]
async fn a_file_that_is_no_database_is_damaged() {
    let dir = TestDir::new("store-damaged");
    let file = dir.path().join("brisk-copper-moth.1.db");
    std::fs::write(
        &file,
        b"this is not a database, and not even the size of a header",
    )
    .unwrap();
    let told = check(&fs(), &seat(), &file).await.unwrap_err();
    assert_eq!(told.code(), "ctxloom-next-run-record-damaged");
    let args: std::collections::BTreeMap<_, _> = told
        .args()
        .into_iter()
        .map(|(k, v)| (k.to_owned(), format!("{v:?}")))
        .collect();
    assert!(args["file"].contains("brisk-copper-moth.1.db"), "{args:?}");
    assert!(args["seat"].contains("brisk-copper-moth"), "{args:?}");
}

/// No file is no fault, and a store that was made and closed opens.
#[tokio::test]
async fn a_missing_file_and_a_sound_store_open() {
    let dir = TestDir::new("store-sound");
    let missing = dir.path().join("gone.db");
    check(&fs(), &seat(), &missing).await.unwrap();
    let sound = dir.path().join("sound.db");
    let held = connect::to_write(&sound, &connect::Settings::default())
        .await
        .unwrap();
    held.close().await;
    check(&fs(), &seat(), &sound).await.unwrap();
}

/// A file that cannot be read for want of a right is no damage: moving it away would mend nothing, and the person is not offered it.
#[tokio::test]
async fn a_file_without_the_right_to_read_it_is_not_damaged() {
    let dir = TestDir::new("store-denied");
    let file = dir.path().join("sound.db");
    let held = connect::to_write(&file, &connect::Settings::default())
        .await
        .unwrap();
    held.close().await;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
    let readable = std::fs::File::open(&file).is_ok();
    let told = check(&fs(), &seat(), &file).await;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    if readable {
        // Whoever may read it all the same (a superuser) cannot show the difference.
        return;
    }
    let told = told.unwrap_err();
    assert_ne!(told.code(), "ctxloom-next-run-record-damaged");
}
