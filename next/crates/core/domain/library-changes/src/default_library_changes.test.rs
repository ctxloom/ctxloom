//! What a library's record decides, on the state alone: no store, no bus.

use super::*;

fn file(path: &str, id: &str) -> File {
    File {
        path: path.to_string(),
        id: id.to_string(),
    }
}

fn changed(file: &str, before: &str, after: &str) -> Changed {
    Changed {
        file: file.to_string(),
        before: before.to_string(),
        after: after.to_string(),
    }
}

/// A library record and what happened to it, each decision folded as the store would fold it.
struct Scene(DefaultLibraryChanges);

impl Scene {
    fn seen(files: &[File]) -> Scene {
        let mut scene = Scene(DefaultLibraryChanges::default());
        let baseline = scene.0.baseline(files).expect("a first sight is told");
        scene.0.fold_baselined(&baseline);
        scene
    }

    fn record(&mut self, change: &str, files: &[Changed]) -> Option<ChangeRecorded> {
        let event = self.0.record(change, files)?;
        self.0.fold_recorded(&event);
        Some(event)
    }

    fn observe(&mut self, files: &[File]) -> Option<ChangeRecorded> {
        let event = self.0.observe(files)?;
        self.0.fold_recorded(&event);
        Some(event)
    }
}

#[test]
fn test_the_first_sight_is_told_once() {
    let mut scene = Scene::seen(&[file("a", "1")]);

    assert_eq!(scene.0.baseline(&[file("a", "2")]), None);
    assert_eq!(scene.observe(&[file("a", "1")]), None);
}

#[test]
fn test_a_command_s_change_is_one_record_however_often_it_is_told() {
    let mut scene = Scene::seen(&[file("a", "1")]);
    let files = [changed("a", "1", "2")];

    let first = scene.record("c1", &files).expect("recorded");
    let again = scene.record("c1", &files);

    assert_eq!(first.by, BY_CTXLOOM);
    assert_eq!(first.files, files.to_vec());
    assert_eq!(again, None);
}

#[test]
fn test_what_the_command_changed_is_not_found_again_as_somebody_else_s() {
    let mut scene = Scene::seen(&[file("a", "1")]);
    scene.record("c1", &[changed("a", "1", "2")]);

    assert_eq!(scene.observe(&[file("a", "2")]), None);
}

#[test]
fn test_a_change_by_hand_is_found_once_and_is_somebody_else_s() {
    let mut scene = Scene::seen(&[file("a", "1"), file("b", "1")]);

    let found = scene
        .observe(&[file("a", "2"), file("b", "1")])
        .expect("found");
    let twice = scene.observe(&[file("a", "2"), file("b", "1")]);

    assert_eq!(found.by, BY_OTHER);
    assert_eq!(found.files, vec![changed("a", "1", "2")]);
    assert_eq!(twice, None);
}

#[test]
fn test_a_file_that_appeared_and_one_that_went_are_changes_with_an_empty_side() {
    let mut scene = Scene::seen(&[file("a", "1")]);

    let found = scene.observe(&[file("b", "9")]).expect("found");

    assert_eq!(
        found.files,
        vec![changed("a", "1", ""), changed("b", "", "9")]
    );
}

#[test]
fn test_nothing_is_found_before_the_first_sight() {
    let scene = DefaultLibraryChanges::default();

    assert_eq!(scene.observe(&[file("a", "1")]), None);
}

#[test]
fn test_a_change_that_touched_no_file_is_no_record() {
    let mut scene = Scene::seen(&[]);

    assert_eq!(scene.record("c1", &[]), None);
}

#[test]
fn test_no_record_holds_a_text() {
    // The messages have ids and paths and nothing else: there is no field that could hold a file's text.
    let event = ChangeRecorded {
        change: "c".into(),
        by: BY_CTXLOOM.into(),
        files: vec![changed("a", "1", "2")],
    };
    let fields = format!("{event:?}");
    assert!(
        !fields.contains("text") && !fields.contains("content"),
        "{fields}"
    );
}
