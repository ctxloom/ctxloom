//! The isolation section's two home-only readers: the project's maps and the
//! WSL distribution. Pure parses of the HOME layer's text; the project layer's
//! copy (refused by the loader) is never a source.

use super::{maps_of, wsl_distro_of, Access, HomeView};

const HOME: &str = "/home/u";

const TEXT: &str = "schema_version: 10\nisolation:\n  wsl_distro: Ubuntu\n  projects:\n    swift-brook:\n      maps:\n        - host: ~/data\n          to: /data\n          access: rw\n          ctxloom_home: as-is\n        - host: /srv/shared\n        - host: '~'\n    calm-river:\n      maps: []\n    bare-id: {}\n";

/// A project's map entry reads its host (with `~` expanded), target, access and
/// ctxloom-home view.
#[test]
fn a_map_is_its_host_its_target_its_access_and_its_view_of_the_ctxloom_home() {
    let maps = maps_of(TEXT, HOME, "swift-brook").expect("an entry");
    assert_eq!(maps.len(), 3);
    assert_eq!(maps[0].host, "/home/u/data");
    assert_eq!(maps[0].to.as_deref(), Some("/data"));
    assert_eq!(maps[0].access, Access::ReadWrite);
    assert_eq!(maps[0].ctxloom_home, HomeView::AsIs);
}

/// A map that omits access is read-only and one that omits the home view is masked, so
/// the safe choice is the default.
#[test]
fn an_omitted_access_is_read_only_and_an_omitted_view_is_masked() {
    let maps = maps_of(TEXT, HOME, "swift-brook").unwrap();
    assert_eq!(maps[1].host, "/srv/shared");
    assert_eq!(maps[1].to, None);
    assert_eq!(maps[1].access, Access::ReadOnly);
    assert_eq!(maps[1].ctxloom_home, HomeView::Masked);
}

/// A host of a bare `~` expands to the home directory, and no host keeps a literal tilde.
#[test]
fn a_literal_tilde_never_survives_the_expansion() {
    let maps = maps_of(TEXT, HOME, "swift-brook").unwrap();
    assert_eq!(maps[2].host, "/home/u");
    assert!(maps.iter().all(|m| !m.host.contains('~')));
}

/// An unknown project, absent isolation section or unparseable text is no entry, while an
/// empty or missing map list is an entry with no maps.
#[test]
fn no_entry_is_none_and_an_empty_or_absent_list_is_an_entry_with_no_maps() {
    assert_eq!(maps_of(TEXT, HOME, "nobody"), None);
    assert_eq!(maps_of(TEXT, HOME, "calm-river"), Some(Vec::new()));
    assert_eq!(maps_of(TEXT, HOME, "bare-id"), Some(Vec::new()));
    assert_eq!(maps_of("schema_version: 10\n", HOME, "swift-brook"), None);
    assert_eq!(maps_of("not: [valid", HOME, "swift-brook"), None);
}

/// A map entry with no host is skipped rather than invented.
#[test]
fn an_entry_without_a_host_is_not_a_map() {
    let text =
        "schema_version: 11\nisolation:\n  projects:\n    p:\n      maps:\n        - to: /x\n        - host: /ok\n";
    let maps = maps_of(text, HOME, "p").unwrap();
    assert_eq!(maps.len(), 1);
    assert_eq!(maps[0].host, "/ok");
}

/// The WSL distribution is the home text's isolation member; absent, blank or unparseable
/// text gives none.
#[test]
fn the_wsl_distro_is_the_home_texts_isolation_member() {
    assert_eq!(wsl_distro_of(TEXT).as_deref(), Some("Ubuntu"));
    assert_eq!(wsl_distro_of("isolation:\n  base: ctxloom\n"), None);
    assert_eq!(wsl_distro_of("isolation:\n  wsl_distro: ''\n"), None);
    assert_eq!(wsl_distro_of("not: [valid"), None);
}
