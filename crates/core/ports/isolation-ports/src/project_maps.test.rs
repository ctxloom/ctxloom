//! The user's directory maps for one project: none means the project alone, an
//! omitted access is read-only, and a map binds to its project's registered root.

use super::*;

fn map(host: &str) -> UserMap {
    UserMap::for_test(host)
}

/// With no maps listed a run sees the project alone.
#[test]
fn no_maps_means_the_project_alone() {
    let maps = ProjectMaps::default();
    assert!(maps.is_empty());
    assert_eq!(maps.iter().count(), 0);
    assert_eq!(maps, ProjectMaps::empty());
}

/// A map that omits its access is read-only, masks the ctxloom home and has no
/// explicit target.
#[test]
fn a_map_access_omitted_is_ro() {
    let m = map("/data");
    assert_eq!(m.access(), Access::Ro);
    assert_eq!(m.ctxloom_home(), HomeView::Masked);
    assert_eq!(m.to(), None);
    assert_eq!(m.host(), "/data");
}

/// A map built with explicit target, access and home view keeps each of them.
#[test]
fn a_chosen_map_keeps_every_word_it_was_given() {
    let m = UserMap::chosen_in_home_layer(
        "/d".into(),
        Some("/mnt/d".into()),
        Access::Rw,
        HomeView::AsIs,
    );
    assert_eq!(m.to(), Some("/mnt/d"));
    assert_eq!(m.access(), Access::Rw);
    assert_eq!(m.ctxloom_home(), HomeView::AsIs);
}

/// Maps stay in the order the user listed them.
#[test]
fn the_maps_keep_the_order_they_were_listed_in() {
    let maps = ProjectMaps::of(vec![map("/b"), map("/a")]);
    let hosts: Vec<&str> = maps.iter().map(UserMap::host).collect();
    assert_eq!(hosts, ["/b", "/a"]);
    assert!(!maps.is_empty());
}

/// A map entry applies when its project's registered root is the root being
/// launched.
#[test]
fn an_entry_whose_registered_root_is_the_launching_root_applies() {
    let maps = ProjectMaps::of(vec![map("/a")]);
    let got = bind(Some(maps.clone()), Some("/p"), "calm-otter", "/p");
    assert_eq!(
        got,
        MapsFor {
            maps,
            ignored: None
        }
    );
}

/// A project with no map entry gets no maps and no notice.
#[test]
fn no_entry_is_no_maps_and_raises_nothing() {
    assert_eq!(bind(None, Some("/p"), "calm-otter", "/p"), MapsFor::none());
    assert_eq!(
        bind(None, Some("/other"), "calm-otter", "/p"),
        MapsFor::none()
    );
}

/// A map entry whose registered root differs from the launching root is
/// ignored, with the project, registered and launching roots recorded for the
/// notice.
#[test]
fn an_entry_claimed_by_another_root_is_ignored_with_the_notice_facts() {
    let entry = Some(ProjectMaps::of(vec![map("/a")]));
    let got = bind(entry, Some("/registered"), "calm-otter", "/hostile");
    assert!(got.maps.is_empty());
    assert_eq!(
        got.ignored,
        Some(MapsIgnored {
            project: "calm-otter".into(),
            registered: "/registered".into(),
            launching: "/hostile".into()
        })
    );
}

/// A project with no registered root gets no maps and raises no notice.
#[test]
fn a_project_with_no_registered_root_gets_no_maps() {
    let entry = Some(ProjectMaps::of(vec![map("/a")]));
    let got = bind(entry, None, "calm-otter", "/p");
    assert!(got.maps.is_empty());
    assert_eq!(got.ignored, None);
}
