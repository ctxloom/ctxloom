//! The root classes of a mount source (design 6.2): what no map or project may
//! expose, and the engine socket under the user's home that is covered instead.

use super::*;

fn unix<'a>(home: &'a str, sockets: &'a [String]) -> SourceRules<'a> {
    SourceRules {
        platform: Platform::Unix,
        home,
        engine_sockets: sockets,
    }
}

fn exposes_root(source: &str) -> Result<Vec<String>, SourceRefusal> {
    Err(SourceRefusal::ExposesRoot {
        source: source.to_string(),
    })
}

#[test]
fn a_project_under_the_home_is_accepted_with_nothing_to_cover() {
    assert_eq!(
        check_source("/home/u/proj", &unix("/home/u", &[])),
        Ok(vec![])
    );
}

#[test]
fn the_home_itself_and_etc_root_and_tmp_are_not_refused() {
    for ok in ["/home/u", "/etc", "/root", "/tmp/x"] {
        assert_eq!(check_source(ok, &unix("/home/u", &[])), Ok(vec![]), "{ok}");
    }
}

#[test]
fn the_filesystem_root_is_refused() {
    assert_eq!(check_source("/", &unix("/home/u", &[])), exposes_root("/"));
}

#[test]
fn a_system_root_and_anything_under_it_is_refused() {
    for bad in [
        "/proc",
        "/proc/1/root",
        "/sys",
        "/dev",
        "/boot",
        "/run",
        "/run/user/1000",
        "/var/run",
        "/var/lib/docker/volumes",
        "/var/lib/containers",
        "/var/lib/containerd",
        "/var/lib/kubelet",
        "/var/snap/x",
    ] {
        assert_eq!(
            check_source(bad, &unix("/home/u", &[])),
            exposes_root(bad),
            "{bad}"
        );
    }
}

#[test]
fn a_system_root_is_matched_by_component_not_by_prefix() {
    for ok in ["/procfs/x", "/var/lib/dockerish", "/var/runner"] {
        assert_eq!(check_source(ok, &unix("/home/u", &[])), Ok(vec![]), "{ok}");
    }
}

#[test]
fn a_strict_ancestor_of_the_home_is_refused() {
    assert_eq!(
        check_source("/home", &unix("/home/u", &[])),
        exposes_root("/home")
    );
    assert_eq!(
        check_source("/home/", &unix("/home/u", &[])),
        exposes_root("/home/")
    );
}

#[test]
fn a_windows_drive_root_and_the_users_directory_are_refused_whatever_the_case() {
    let rules = SourceRules {
        platform: Platform::Windows,
        home: r"C:\Users\U",
        engine_sockets: &[],
    };
    assert_eq!(check_source(r"C:\", &rules), exposes_root(r"C:\"));
    assert_eq!(check_source("c:/", &rules), exposes_root("c:/"));
    assert_eq!(check_source(r"c:\users", &rules), exposes_root(r"c:\users"));
    assert_eq!(check_source(r"C:\USERS\u\proj", &rules), Ok(vec![]));
}

#[test]
fn a_source_holding_a_socket_outside_the_home_is_refused_naming_the_socket() {
    let sockets = ["/srv/engine.sock".to_string()];
    assert_eq!(
        check_source("/srv", &unix("/home/u", &sockets)),
        Err(SourceRefusal::ExposesEngineSocket {
            source: "/srv".into(),
            socket: "/srv/engine.sock".into()
        })
    );
    assert_eq!(
        check_source("/srv/other", &unix("/home/u", &sockets)),
        Ok(vec![])
    );
}

#[test]
fn a_socket_under_the_home_is_covered_not_refused() {
    let sockets = ["/home/u/.colima/docker.sock".to_string()];
    assert_eq!(
        check_source("/home/u", &unix("/home/u", &sockets)),
        Ok(vec!["/home/u/.colima/docker.sock".to_string()])
    );
    assert_eq!(
        check_source("/home/u/proj", &unix("/home/u", &sockets)),
        Ok(vec![])
    );
}

#[test]
fn the_socket_itself_as_a_source_is_refused() {
    let sockets = ["/srv/engine.sock".to_string()];
    assert!(check_source("/srv/engine.sock", &unix("/home/u", &sockets)).is_err());
}

#[test]
fn the_refusals_carry_stable_codes_and_args() {
    use coded_diagnostic::Diagnostic;
    let r = SourceRefusal::ExposesRoot { source: "/".into() };
    assert_eq!(r.code(), "isolation-ports-mount-exposes-root");
    let s = SourceRefusal::ExposesEngineSocket {
        source: "/srv".into(),
        socket: "/srv/e.sock".into(),
    };
    assert_eq!(s.code(), "isolation-ports-mount-exposes-engine-socket");
    assert_eq!(s.args().len(), 2);
}
