//! The files of a run are written, read back, and removed with the run.

#![allow(
    clippy::disallowed_methods,
    reason = "the test looks at what real programs (the stand-in curl, tar) left on the disk of its own temporary tree, as it lies there"
)]

use std::sync::Arc;

use container_ports::{PlanFile, RunFiles};
use file_system::{Fs, Rooted};

use super::FileRunFiles;

fn file(name: &str, text: &str) -> PlanFile {
    PlanFile {
        name: name.to_owned(),
        text: text.to_owned(),
    }
}

#[test]
fn the_files_are_written_into_a_directory_of_their_own_and_read_back() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let files = FileRunFiles::new(fs.clone(), os::fixture("/files"));
    let one = files
        .put(
            "o1",
            &[file("config.yaml", "{}"), file("acl.yaml", "{\"a\":1}")],
        )
        .unwrap();
    let two = files.put("o1", &[file("config.yaml", "{}")]).unwrap();
    assert_ne!(one.dir, two.dir, "a directory for each run");
    assert_eq!(
        one.read_back,
        vec![file("config.yaml", "{}"), file("acl.yaml", "{\"a\":1}")]
    );
    assert_eq!(
        std::fs::read_to_string(one.dir.join("acl.yaml")).unwrap(),
        "{\"a\":1}"
    );
}

#[test]
fn a_name_that_leads_out_of_the_directory_is_refused_and_writes_nothing() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let files = FileRunFiles::new(fs.clone(), os::fixture("/files"));
    for bad in ["../x", "a/b", "", ".."] {
        assert!(files.put("o1", &[file(bad, "x")]).is_err(), "{bad:?}");
    }
    assert!(!fs.exists(&os::fixture("/x")).unwrap_or(false));
}

#[test]
fn dropping_the_directory_removes_it() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let files = FileRunFiles::new(fs.clone(), os::fixture("/files"));
    let placed = files.put("o1", &[file("config.yaml", "{}")]).unwrap();
    // The tree of the test is rooted: the directory is named in its own words, as the program with the real file system names it by the
    // path that `put` answered.
    let name = placed.dir.file_name().unwrap();
    files.drop_dir(&os::fixture("/files").join(name)).unwrap();
    assert!(!placed.dir.exists());
}

#[test]
fn the_directories_of_an_owner_that_was_killed_are_removed_by_its_name_and_nobody_else_s_are() {
    use container_ports::{PlanFile, RunFiles};
    let fs = std::sync::Arc::new(file_system::Rooted::temp().unwrap());
    let files = FileRunFiles::new(fs, os::fixture("/files"));
    let one = [PlanFile {
        name: "a".into(),
        text: "1".into(),
    }];
    let mine = files.put("ctxloom-x-1", &one).unwrap().dir;
    let theirs = files.put("ctxloom-x-10", &one).unwrap().dir;
    files.drop_owned("ctxloom-x-1");
    assert!(!mine.exists());
    assert!(theirs.exists(), "another owner's directory went");
}
