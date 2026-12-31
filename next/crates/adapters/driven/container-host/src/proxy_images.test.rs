//! The recorded id is kept for each runtime and proxy, and an unreadable file is an error, not "none".

use std::sync::Arc;

use container_ports::{RecordedImages, Runtime};
use file_system::Rooted;

use super::FileRecordedImages;

#[test]
fn an_id_is_kept_for_each_runtime_and_proxy_and_the_last_one_stands() {
    let images = FileRecordedImages::new(
        Arc::new(Rooted::temp().unwrap()),
        os::fixture("/proxy-images"),
    );
    assert_eq!(
        images.recorded(Runtime::Podman, "smokescreen").unwrap(),
        None
    );
    images
        .record(Runtime::Podman, "smokescreen", "sha256:aa")
        .unwrap();
    images
        .record(Runtime::Docker, "smokescreen", "sha256:bb")
        .unwrap();
    assert_eq!(
        images
            .recorded(Runtime::Podman, "smokescreen")
            .unwrap()
            .as_deref(),
        Some("sha256:aa")
    );
    assert_eq!(
        images
            .recorded(Runtime::Docker, "smokescreen")
            .unwrap()
            .as_deref(),
        Some("sha256:bb")
    );
    images
        .record(Runtime::Podman, "smokescreen", "sha256:cc")
        .unwrap();
    assert_eq!(
        images
            .recorded(Runtime::Podman, "smokescreen")
            .unwrap()
            .as_deref(),
        Some("sha256:cc")
    );
}

#[test]
fn a_name_that_leads_out_of_the_directory_is_refused() {
    let images = FileRecordedImages::new(
        Arc::new(Rooted::temp().unwrap()),
        os::fixture("/proxy-images"),
    );
    for bad in ["../x", "a/b", ""] {
        assert!(images.record(Runtime::Podman, bad, "x").is_err(), "{bad:?}");
        assert!(images.recorded(Runtime::Podman, bad).is_err(), "{bad:?}");
    }
}
