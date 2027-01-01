//! The list that is carried: it is what Docker keeps, it is named by its checksum, and a file that is not it is written again.

use file_system::{Fs, Perms, Rooted};
use os::Mode;

use super::{digest, put, COMMIT, PROFILE, SHA256};

/// The bytes that are carried are the ones that the checksum names, and the page beside them says the same commit and checksum.
#[test]
fn the_list_is_the_one_that_its_checksum_and_its_source_page_name() {
    assert_eq!(digest(PROFILE.as_bytes()), SHA256);
    let page = include_str!("../seccomp/SOURCE.md");
    assert!(page.contains(SHA256) && page.contains(COMMIT), "{page}");
    assert!(include_str!("../seccomp/LICENSE").contains("Apache License"));
}

/// The list refuses, for a box without any right, what podman's own lets through: a socket of the kernel's encryption, a new namespace,
/// a mount.
#[test]
fn the_list_has_no_socket_of_the_kernels_encryption_and_keeps_namespaces_and_mounts_to_those_with_the_right(
) {
    let list: serde_json::Value = serde_json::from_str(PROFILE).unwrap();
    assert_eq!(list["defaultAction"], "SCMP_ACT_ERRNO");
    let allowed_without_a_right = |call: &str| -> bool {
        list["syscalls"].as_array().unwrap().iter().any(|rule| {
            rule["action"] == "SCMP_ACT_ALLOW"
                && rule["names"].as_array().unwrap().iter().any(|n| n == call)
                && rule
                    .get("includes")
                    .is_none_or(|i| i.as_object().is_some_and(|o| o.is_empty()))
                && rule["args"].as_array().is_none_or(Vec::is_empty)
        })
    };
    for call in [
        "unshare",
        "setns",
        "mount",
        "fsopen",
        "move_mount",
        "pivot_root",
        "keyctl",
    ] {
        assert!(!allowed_without_a_right(call), "{call}");
    }
    // Sockets are allowed by the domain: the kernel's encryption (38) is not one of those.
    let domains: Vec<i64> = list["syscalls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["names"].as_array().unwrap().iter().any(|n| n == "socket"))
        .flat_map(|r| r["args"].as_array().cloned().unwrap_or_default())
        .filter_map(|a| a["value"].as_i64())
        .collect();
    assert!(!domains.contains(&38), "{domains:?}");
}

/// The file is made, named by its content, and written again when what is there is another.
#[test]
fn the_file_is_made_by_its_content_and_made_again_when_it_is_changed() {
    let fs = Rooted::temp().unwrap();
    let scratch = os::fixture("/scratch");
    let at = put(&fs, &scratch).unwrap();
    assert!(at.to_string_lossy().contains(&SHA256[..16]));
    assert_eq!(fs.read(&at).unwrap(), PROFILE.as_bytes());
    fs.write_atomic(&at, b"{}", Perms::Exact(Mode::FILE))
        .unwrap();
    assert_eq!(put(&fs, &scratch).unwrap(), at);
    assert_eq!(fs.read(&at).unwrap(), PROFILE.as_bytes());
}
