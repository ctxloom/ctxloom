//! A write planned: a tree written outside ctxloom's trees is taken aside, and a library that cannot
//! be read, or is never given to the plan, is the station's failure, said as it is.

use library_application::{Library, Outcome};

use super::{outside_of, planned, write_outside, LibraryAccess, Reading};
use crate::StationError;

/// Step 10b (D2's EXCEPTION): a tree written outside ctxloom's trees is
/// taken aside, the write itself, no step of any tree; beside a tree's
/// change it is more than one change, refused.
#[test]
fn test_a_tree_outside_is_taken_aside_alone_and_refused_beside_a_change() {
    use library_application::write::recording::Planned;
    let outside = Planned::Outside {
        dir: "/work/exported/demo".to_string(),
        files: vec![ctxloom_ports::Put::file("bundle.yaml", "x")],
    };
    let (rest, taken) = outside_of(vec![outside.clone()]);
    assert!(rest.is_empty());
    let (dir, files) = taken.unwrap().expect("taken aside");
    assert_eq!(dir, "/work/exported/demo");
    assert_eq!(files.len(), 1);
    let layer = Planned::Layer {
        scope: ctxloom_ports::Scope::Project,
        text: "a: b\n".to_string(),
        base_oid: String::new(),
    };
    let (rest, taken) = outside_of(vec![layer.clone()]);
    assert_eq!(rest, std::slice::from_ref(&layer));
    assert_eq!(taken.unwrap(), None);
    let (_, taken) = outside_of(vec![outside, layer]);
    assert!(matches!(
        taken,
        Err(library_tree::LibraryTreeRejection::OneChangePerCall { .. })
    ));
}

/// A port that fails to open the library: what it said comes back as it was, and the plan is never run.
struct Refuses;

impl LibraryAccess for Refuses {
    fn read(
        &self,
        _: &str,
        _: &[(String, String)],
        _: &mut dyn FnMut(&Library),
    ) -> Result<(), StationError> {
        Err(StationError::Failed {
            detail: "no library here".to_string(),
        })
    }
}

/// A port that opens nothing and says nothing: the library was not read.
struct Silent;

impl LibraryAccess for Silent {
    fn read(
        &self,
        _: &str,
        _: &[(String, String)],
        _: &mut dyn FnMut(&Library),
    ) -> Result<(), StationError> {
        Ok(())
    }
}

fn reading(access: &dyn LibraryAccess) -> Reading<'_> {
    Reading {
        access,
        at: "/work/demo",
        env: &[],
    }
}

/// A port's own failure is the plan's failure, unchanged, and the plan never runs.
#[test]
fn test_a_library_that_will_not_open_fails_the_plan_as_it_said() {
    let ran = std::cell::Cell::new(false);
    let plan = |_: &Library, _: &(), _: bool| -> Outcome<()> {
        ran.set(true);
        Outcome {
            result: Ok(()),
            notices: Vec::new(),
        }
    };
    let error = planned(reading(&Refuses), &(), true, &plan).err().unwrap();
    assert!(matches!(error, StationError::Failed { detail } if detail == "no library here"));
    assert!(!ran.get());
}

/// A port that never hands the library over leaves the plan unread, and the station says so rather than answering empty.
#[test]
fn test_a_library_never_handed_over_is_not_read() {
    let plan = |_: &Library, _: &(), _: bool| -> Outcome<()> {
        Outcome {
            result: Ok(()),
            notices: Vec::new(),
        }
    };
    let error = planned(reading(&Silent), &(), true, &plan).err().unwrap();
    assert!(
        matches!(error, StationError::Failed { detail } if detail == "the library was not read")
    );
    let error = write_outside(reading(&Silent), "/out", &[]).err().unwrap();
    assert!(
        matches!(error, StationError::Failed { detail } if detail == "the library was not read")
    );
}
