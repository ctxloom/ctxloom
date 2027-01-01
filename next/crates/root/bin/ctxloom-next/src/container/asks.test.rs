//! What a companion's directories come to in a box: looked at with real directories and real links, as the person's machine has them.
#![allow(
    clippy::disallowed_methods,
    reason = "the tests plant links and directories as a companion's data has them, with the system's own calls"
)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::Fs;
use test_dir::TestDir;

use super::*;
use crate::companions::By;

struct World {
    root: TestDir,
    fs: Arc<dyn Fs>,
    own: PathBuf,
    made_of: Vec<PathBuf>,
}

fn world() -> World {
    let root = TestDir::new("asks");
    let os = os::host();
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os, Path::new(os::host().flavor().top())).unwrap());
    let base = std::fs::canonicalize(root.path()).unwrap();
    // ctxloom's own directory and the tree that lies in it, the project beside, with its version control.
    let own = base.join("home/.ctxloom-next");
    let tree = own.join("trees/swift-otter");
    let project = base.join("home/project");
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::create_dir_all(base.join("home/.acme/projects/beta")).unwrap();
    std::fs::create_dir_all(base.join("home/.acme/one")).unwrap();
    World {
        fs,
        own,
        made_of: vec![tree, project.join(".git"), project.join(".claude")],
        root,
    }
}

fn ask(world: &World, by: By, dirs: &[(&Path, bool)]) -> CompanionAsk {
    let _ = world;
    CompanionAsk {
        name: "acme".to_owned(),
        by,
        directories: dirs
            .iter()
            .map(|(p, w)| Asked {
                path: p.display().to_string(),
                writable: *w,
            })
            .collect(),
        variables: Vec::new(),
    }
}

fn judged(world: &World, asks: &[CompanionAsk]) -> Given {
    judge_asks(
        &*world.fs,
        asks,
        std::slice::from_ref(&world.own),
        &world.made_of,
    )
}

fn base(world: &World) -> PathBuf {
    std::fs::canonicalize(world.root.path()).unwrap()
}

#[test]
fn a_directory_of_a_companion_the_person_registered_is_mounted_at_its_own_path_as_it_says() {
    let w = world();
    let beta = base(&w).join("home/.acme/projects/beta");
    let one = base(&w).join("home/.acme/one");
    let given = judged(&w, &[ask(&w, By::Person, &[(&beta, true), (&one, false)])]);
    assert_eq!(given.not_mounted, Vec::<String>::new());
    assert_eq!(given.mounts.len(), 2);
    let of = |p: &Path| given.mounts.iter().find(|m| m.inside == p).unwrap();
    assert!(of(&beta).write);
    assert_eq!(of(&beta).outside, beta);
    assert!(!of(&one).write);
    assert_eq!(
        given.listed,
        [
            Listed {
                companion: "acme".to_owned(),
                path: beta,
                writable: true
            },
            Listed {
                companion: "acme".to_owned(),
                path: one,
                writable: false
            },
        ]
    );
}

#[test]
fn what_only_the_project_registers_gets_no_directory_and_the_person_is_told_that_her_own_registering_is_missing(
) {
    let w = world();
    let beta = base(&w).join("home/.acme/projects/beta");
    let given = judged(&w, &[ask(&w, By::Project, &[(&beta, true)])]);
    assert!(given.mounts.is_empty());
    assert!(given.listed.is_empty());
    assert_eq!(given.not_mounted.len(), 1);
    assert!(given.not_mounted[0].contains("acme"));
    assert!(given.not_mounted[0].contains(&beta.display().to_string()));
    assert!(
        given.not_mounted[0].contains("register"),
        "{:?}",
        given.not_mounted
    );
}

#[test]
fn a_path_that_is_not_absolute_and_one_that_is_not_there_and_one_that_is_no_directory_are_named_and_the_rest_is_mounted(
) {
    let w = world();
    let one = base(&w).join("home/.acme/one");
    let gone = base(&w).join("home/.acme/gone");
    let file = base(&w).join("home/.acme/a-file");
    std::fs::write(&file, b"x").unwrap();
    let given = judged(
        &w,
        &[CompanionAsk {
            name: "acme".to_owned(),
            by: By::Person,
            directories: vec![
                Asked {
                    path: "~/.acme/one".to_owned(),
                    writable: true,
                },
                Asked {
                    path: gone.display().to_string(),
                    writable: true,
                },
                Asked {
                    path: file.display().to_string(),
                    writable: false,
                },
                Asked {
                    path: one.display().to_string(),
                    writable: false,
                },
            ],
            variables: Vec::new(),
        }],
    );
    assert_eq!(given.mounts.len(), 1);
    assert_eq!(given.mounts[0].inside, one);
    assert_eq!(given.not_mounted.len(), 3, "{:?}", given.not_mounted);
    assert!(
        given.not_mounted[0].contains("~/.acme/one")
            && given.not_mounted[0].contains("not absolute")
    );
    assert!(given.not_mounted[1].contains("does not exist"));
    assert!(given.not_mounted[2].contains("not a directory"));
}

#[test]
fn ctxloom_s_own_directory_what_lies_in_it_and_what_lies_above_it_are_refused_by_name_and_the_other_directory_is_mounted(
) {
    let w = world();
    let acme = base(&w).join("home/.acme/one");
    let inside = w.own.join("trees");
    let above = base(&w).join("home");
    for (refused, says) in [
        (w.own.clone(), "ctxloom's own directory"),
        (inside, "lies in ctxloom's own directory"),
        (above, "holds ctxloom's own directory"),
    ] {
        let given = judged(
            &w,
            &[ask(&w, By::Person, &[(&acme, true), (&refused, true)])],
        );
        assert_eq!(given.mounts.len(), 1, "{refused:?}");
        assert_eq!(given.mounts[0].inside, acme);
        assert_eq!(given.not_mounted.len(), 1, "{refused:?}");
        assert!(
            given.not_mounted[0].contains("refused"),
            "{:?}",
            given.not_mounted
        );
        assert!(given.not_mounted[0].contains(&refused.display().to_string()));
        assert!(
            given.not_mounted[0].contains(says),
            "{:?}",
            given.not_mounted
        );
    }
}

#[test]
fn a_link_in_the_path_is_looked_through_before_it_is_decided() {
    let w = world();
    let b = base(&w);
    // A link that leads into ctxloom's own directory, and one above it; a link to an ordinary directory is mounted where it leads.
    let into = b.join("home/.acme/into");
    std::os::unix::fs::symlink(w.own.join("trees"), &into).unwrap();
    let up = b.join("home/.acme/up");
    std::os::unix::fs::symlink(b.join("home"), &up).unwrap();
    let fine = b.join("home/.acme/fine");
    std::os::unix::fs::symlink(b.join("home/.acme/one"), &fine).unwrap();
    let through = b.join("home/.acme/into/swift-otter");
    let given = judged(
        &w,
        &[ask(
            &w,
            By::Person,
            &[(&into, true), (&up, true), (&through, true), (&fine, false)],
        )],
    );
    assert_eq!(given.not_mounted.len(), 3, "{:?}", given.not_mounted);
    assert_eq!(given.mounts.len(), 1);
    assert_eq!(given.mounts[0].inside, fine);
    assert_eq!(given.mounts[0].outside, b.join("home/.acme/one"));
}

#[test]
fn what_the_box_is_made_of_is_not_covered_nor_entered_by_a_directory_of_a_companion() {
    let w = world();
    let b = base(&w);
    let project = b.join("home/project");
    std::fs::create_dir_all(project.join(".claude")).unwrap();
    let tree = w.made_of[0].clone();
    // Above the project's version control, the version control itself, a protected directory, inside one, and the worktree.
    for refused in [
        project.clone(),
        project.join(".git"),
        project.join(".git/hooks"),
        project.join(".claude"),
        tree.clone(),
    ] {
        if !refused.exists() {
            std::fs::create_dir_all(&refused).unwrap();
        }
        let given = judge_asks(
            &*w.fs,
            &[ask(&w, By::Person, &[(&refused, true)])],
            &[],
            &w.made_of,
        );
        assert!(given.mounts.is_empty(), "{refused:?}");
        assert_eq!(given.not_mounted.len(), 1, "{refused:?}");
        assert!(given.not_mounted[0].contains("refused"));
    }
}

#[test]
fn the_mounts_come_a_directory_before_what_lies_in_it() {
    let w = world();
    let b = base(&w);
    let beta = b.join("home/.acme/projects/beta");
    let projects = b.join("home/.acme/projects");
    let given = judged(
        &w,
        &[ask(&w, By::Person, &[(&beta, true), (&projects, false)])],
    );
    let insides: Vec<&Path> = given.mounts.iter().map(|m| m.inside.as_path()).collect();
    assert_eq!(insides, [projects.as_path(), beta.as_path()]);
}

#[test]
fn the_start_lists_the_companions_and_each_directory_with_what_is_writable() {
    let given = Given {
        mounts: Vec::new(),
        listed: vec![
            Listed {
                companion: "taskloom".to_owned(),
                path: PathBuf::from("/h/.taskloom/projects/p"),
                writable: true,
            },
            Listed {
                companion: "taskloom".to_owned(),
                path: PathBuf::from("/h/.taskloom/more"),
                writable: false,
            },
            Listed {
                companion: "acme".to_owned(),
                path: PathBuf::from("/h/.acme"),
                writable: true,
            },
        ],
        not_mounted: Vec::new(),
    };
    assert_eq!(
        mounted_line(&["acme", "ltk", "taskloom"], &given),
        "mounted: acme, ltk, taskloom; for acme /h/.acme (writable); for taskloom /h/.taskloom/projects/p (writable), /h/.taskloom/more (read-only)"
    );
    assert_eq!(mounted_line(&["ltk"], &Given::default()), "mounted: ltk");
}
