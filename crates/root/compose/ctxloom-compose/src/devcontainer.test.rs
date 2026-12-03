//! Finding the project's devcontainer where the spec puts it.

use std::path::{Path, PathBuf};

use coded_diagnostic::Diagnostic;
use file_system::{Fs, Perms, Rooted};
use os::Mode;

use super::{detect, without_comments};

struct Project {
    fs: Rooted,
    root: PathBuf,
}

fn project() -> Project {
    Project {
        fs: Rooted::temp().unwrap(),
        root: os::fixture("/proj"),
    }
}

impl Project {
    fn put(&self, rel: &str, text: &str) {
        let path = self.root.join(rel);
        self.fs
            .create_dir_all(path.parent().unwrap(), Mode::DIR)
            .unwrap();
        self.fs
            .write_atomic(&path, text.as_bytes(), Perms::Exact(Mode::from_bits(0o644)))
            .unwrap();
    }

    fn found(&self) -> Option<isolation_ports::Devcontainer> {
        detect(&self.fs, &self.root).unwrap()
    }
}

fn at(root: &Path, rel: &str) -> String {
    root.join(rel).display().to_string()
}

#[test]
fn a_project_with_no_devcontainer_has_none() {
    assert_eq!(project().found(), None);
}

#[test]
fn a_dockerfile_build_names_the_dockerfile_and_its_context() {
    let p = project();
    p.put(
        ".devcontainer/devcontainer.json",
        r#"{"build": {"dockerfile": "Dockerfile", "context": ".."}}"#,
    );
    let found = p.found().unwrap();
    assert_eq!(found.path, at(&p.root, ".devcontainer/devcontainer.json"));
    assert!(!found.compose);
    assert_eq!(found.containerfile, at(&p.root, ".devcontainer/Dockerfile"));
    assert_eq!(found.context, p.root.display().to_string());
}

#[test]
fn the_context_defaults_to_the_devcontainers_own_directory() {
    let p = project();
    p.put(
        ".devcontainer/devcontainer.json",
        r#"{"build": {"dockerfile": "Containerfile"}}"#,
    );
    assert_eq!(p.found().unwrap().context, at(&p.root, ".devcontainer"));
}

#[test]
fn the_older_top_level_dockerfile_spelling_is_read() {
    let p = project();
    p.put(".devcontainer.json", r#"{"dockerFile": "Dockerfile"}"#);
    let found = p.found().unwrap();
    assert_eq!(found.path, at(&p.root, ".devcontainer.json"));
    assert_eq!(found.containerfile, at(&p.root, "Dockerfile"));
}

#[test]
fn a_compose_devcontainer_is_marked_compose() {
    let p = project();
    p.put(
        ".devcontainer/devcontainer.json",
        r#"{"dockerComposeFile": "compose.yml", "service": "app"}"#,
    );
    assert!(p.found().unwrap().compose);
}

#[test]
fn an_image_only_devcontainer_names_no_dockerfile() {
    let p = project();
    p.put(".devcontainer.json", r#"{"image": "mcr/base:ubuntu"}"#);
    let found = p.found().unwrap();
    assert!(!found.compose);
    assert!(found.containerfile.is_empty());
}

#[test]
fn comments_in_the_json_are_allowed_and_strings_keep_their_slashes() {
    let p = project();
    p.put(
        ".devcontainer/devcontainer.json",
        "// the project's\n{\n  /* build */ \"build\": {\"dockerfile\": \"a/*b*/c\"} // end\n}\n",
    );
    assert_eq!(
        p.found().unwrap().containerfile,
        at(&p.root, ".devcontainer/a/*b*/c")
    );
    assert_eq!(
        without_comments("\"a\\\"//b\" /* x */ 1"),
        "\"a\\\"//b\"  1"
    );
}

#[test]
fn the_dot_devcontainer_directory_file_wins_over_the_root_file() {
    let p = project();
    p.put(".devcontainer.json", r#"{"dockerFile": "Root"}"#);
    p.put(
        ".devcontainer/devcontainer.json",
        r#"{"build": {"dockerfile": "Dir"}}"#,
    );
    assert!(p
        .found()
        .unwrap()
        .containerfile
        .ends_with("/.devcontainer/Dir"));
}

#[test]
fn a_single_folder_devcontainer_is_found() {
    let p = project();
    p.put(
        ".devcontainer/rust/devcontainer.json",
        r#"{"build": {"dockerfile": "Dockerfile"}}"#,
    );
    let found = p.found().unwrap();
    assert_eq!(
        found.path,
        at(&p.root, ".devcontainer/rust/devcontainer.json")
    );
    assert_eq!(
        found.containerfile,
        at(&p.root, ".devcontainer/rust/Dockerfile")
    );
}

#[test]
fn two_folder_devcontainers_are_ambiguous_and_refused() {
    let p = project();
    p.put(".devcontainer/a/devcontainer.json", "{}");
    p.put(".devcontainer/b/devcontainer.json", "{}");
    let refused = detect(&p.fs, &p.root).unwrap_err();
    assert_eq!(refused.code(), "ctxloom-compose-devcontainer-ambiguous");
    let shown = refused.to_string();
    assert!(shown.contains("/a/") && shown.contains("/b/"), "{shown}");
}

#[test]
fn a_direct_devcontainer_settles_what_the_folders_would_leave_ambiguous() {
    let p = project();
    p.put(".devcontainer/a/devcontainer.json", "{}");
    p.put(".devcontainer/b/devcontainer.json", "{}");
    p.put(".devcontainer.json", r#"{"dockerFile": "D"}"#);
    assert_eq!(p.found().unwrap().path, at(&p.root, ".devcontainer.json"));
}

#[test]
fn a_devcontainer_that_is_not_json_is_unreadable() {
    let p = project();
    p.put(".devcontainer.json", "{ not json");
    let refused = detect(&p.fs, &p.root).unwrap_err();
    assert_eq!(refused.code(), "ctxloom-compose-devcontainer-unreadable");
}
