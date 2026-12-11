use file_system::{Fs, Perms, Rooted};

use super::{check, daemon_unreachable_from, guest_beside, is_static_elf, static_elf};
use crate::error::LibError;
use coded_diagnostic::Diagnostic;

fn with_file(bytes: &[u8]) -> (Rooted, std::path::PathBuf) {
    let fs = Rooted::temp().expect("a root");
    let path = std::path::PathBuf::from("/ctxloom-guest");
    fs.write_atomic(&path, bytes, Perms::Exact(os::Mode::from_bits(0o644)))
        .expect("the file");
    (fs, path)
}

/// An ELF64 header and one program header of `kind`.
fn elf_with(kind: u32) -> Vec<u8> {
    let mut bytes = static_elf();
    bytes[64..68].copy_from_slice(&kind.to_le_bytes());
    bytes
}

/// A statically linked ELF passes the guest check.
#[test]
fn a_static_executable_is_a_runnable_guest() {
    let (fs, path) = with_file(&static_elf());
    assert_eq!(check(&fs, &path), Ok(()));
}

/// An ELF naming a dynamic interpreter cannot run in a bare container and is refused with the guest-unusable error.
#[test]
fn an_executable_that_names_a_dynamic_interpreter_is_not_a_guest() {
    const PT_INTERP: u32 = 3;
    assert!(is_static_elf(&static_elf()));
    assert!(!is_static_elf(&elf_with(PT_INTERP)));
    let (fs, path) = with_file(&elf_with(PT_INTERP));
    let refused = check(&fs, &path).unwrap_err();
    assert_eq!(refused.code(), "ctxloom-compose-container-guest-unusable");
    assert_eq!(
        refused,
        LibError::ContainerGuestUnusable {
            path: path.display().to_string()
        }
    );
}

/// A script or empty input is not a guest and is refused.
#[test]
fn a_file_that_is_not_an_elf_is_not_a_guest() {
    assert!(!is_static_elf(b"#!/bin/sh\nexec ctxloom\n"));
    assert!(!is_static_elf(&[]));
    let (fs, path) = with_file(b"#!/bin/sh\n");
    assert!(matches!(
        check(&fs, &path),
        Err(LibError::ContainerGuestUnusable { .. })
    ));
}

/// An ELF truncated inside its program headers is not read as static.
#[test]
fn a_program_header_table_cut_short_is_not_a_guest() {
    let mut bytes = static_elf();
    bytes.truncate(66);
    assert!(!is_static_elf(&bytes));
}

/// A missing guest file is refused with the same guest-unusable error.
#[test]
fn an_absent_guest_is_refused_with_the_same_code() {
    let fs = Rooted::temp().expect("a root");
    let absent = std::path::PathBuf::from("/nothing-here");
    assert!(matches!(
        check(&fs, &absent),
        Err(LibError::ContainerGuestUnusable { .. })
    ));
}

/// A loopback TCP daemon endpoint is flagged unreachable from inside a container, where loopback is the container's own.
#[test]
fn a_loopback_tcp_endpoint_is_unreachable_from_a_container() {
    for endpoint in [
        "https://127.0.0.1:38831",
        "http://127.0.0.1:38831",
        "https://localhost:38831",
        "https://[::1]:38831",
        "https://127.1.2.3:9",
    ] {
        assert!(daemon_unreachable_from(endpoint), "{endpoint}");
    }
}

/// Unix sockets, named hosts, LAN addresses and unparseable endpoints are not flagged, so only loopback TCP is refused.
#[test]
fn an_endpoint_a_container_can_dial_is_not_refused() {
    for endpoint in [
        "unix:///run/ctxloom/s",
        "https://host.containers.internal:38831",
        "https://192.168.1.5:38831",
        "https://10.0.0.1:1",
        "not an endpoint",
        "",
    ] {
        assert!(!daemon_unreachable_from(endpoint), "{endpoint}");
    }
}

/// The guest binary is looked for beside the daemon's own program; a path with no parent has none.
#[test]
fn the_guest_binary_is_installed_beside_the_daemons_own_program() {
    assert_eq!(
        guest_beside(std::path::Path::new("/h/.local/lib/ctxloom/ctxloom")),
        Some(std::path::PathBuf::from(
            "/h/.local/lib/ctxloom/ctxloom-guest"
        ))
    );
    assert_eq!(guest_beside(std::path::Path::new("/")), None);
}
