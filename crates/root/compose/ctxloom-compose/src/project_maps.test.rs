//! The maps source: the home layer's text alone, bound to the registered root,
//! read afresh on every call.

use std::path::Path;
use std::sync::{Arc, Mutex};

use isolation_ports::{Access, HomeView, ProjectMapSource, RegisteredIds};

use super::*;

struct Ids(Option<String>);

impl RegisteredIds for Ids {
    fn root_of(&self, _id: &str) -> Option<String> {
        self.0.clone()
    }
    fn id_at(&self, _root: &Path) -> Option<String> {
        None
    }
}

const HOME: &str = "schema_version: 11
isolation:
  projects:
    calm-otter:
      maps:
        - host: ~/data
        - host: /srv/shared
          to: /shared
          access: rw
          ctxloom_home: as-is
";

fn source(text: Arc<Mutex<Option<String>>>, root: Option<&str>) -> HomeProjectMaps {
    HomeProjectMaps::from_text(
        Arc::new(move || text.lock().unwrap().clone()),
        Arc::new(Ids(root.map(str::to_string))),
        "/home/u".to_string(),
    )
}

fn text(s: &str) -> Arc<Mutex<Option<String>>> {
    Arc::new(Mutex::new(Some(s.to_string())))
}

/// A project's map entries bound to the launching root are returned with defaults applied (`~` expanded, read-only, masked ctxloom home) unless overridden.
#[test]
fn an_entry_bound_to_the_launching_root_yields_its_maps_with_defaults() {
    let got = source(text(HOME), Some("/p")).current("calm-otter", Path::new("/p"));
    assert_eq!(got.ignored, None);
    let maps: Vec<_> = got.maps.iter().collect();
    assert_eq!(maps.len(), 2);
    assert_eq!(maps[0].host(), "/home/u/data");
    assert_eq!(maps[0].access(), Access::Ro);
    assert_eq!(maps[0].ctxloom_home(), HomeView::Masked);
    assert_eq!(maps[1].to(), Some("/shared"));
    assert_eq!(maps[1].access(), Access::Rw);
    assert_eq!(maps[1].ctxloom_home(), HomeView::AsIs);
}

/// Maps for a project id registered at a different root are ignored and a notice names the registered root, so a hostile checkout cannot claim another project's mounts.
#[test]
fn an_entry_whose_id_is_registered_elsewhere_is_ignored_with_the_notice() {
    let got = source(text(HOME), Some("/real")).current("calm-otter", Path::new("/hostile"));
    assert!(got.maps.is_empty());
    assert_eq!(got.ignored.unwrap().registered, "/real");
}

/// A different project's entry, or no home file at all, yields no maps.
#[test]
fn another_projects_entry_and_a_missing_home_file_are_no_maps() {
    assert_eq!(
        source(text(HOME), Some("/p")).current("other", Path::new("/p")),
        isolation_ports::MapsFor::none()
    );
    let none = Arc::new(Mutex::new(None));
    assert_eq!(
        source(none, Some("/p")).current("calm-otter", Path::new("/p")),
        isolation_ports::MapsFor::none()
    );
}

/// The home file is re-read on every call, so an edit applies without a restart.
#[test]
fn an_edited_file_takes_effect_on_the_next_call() {
    let shared = text(HOME);
    let s = source(shared.clone(), Some("/p"));
    assert_eq!(
        s.current("calm-otter", Path::new("/p")).maps.iter().count(),
        2
    );
    *shared.lock().unwrap() = Some(
        "schema_version: 11\nisolation:\n  projects:\n    calm-otter:\n      maps: []\n".into(),
    );
    assert!(s.current("calm-otter", Path::new("/p")).maps.is_empty());
}
