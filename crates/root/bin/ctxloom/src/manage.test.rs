//! Plain tests for what init.feature does not cover (the features run in
//! `gherkin_surfaces.test.rs`).

use super::library::Project;

/// `init --dry-run`: what init would create, creating none of it.
#[test]
fn test_init_dry_run_says_what_it_would_do_and_does_nothing() {
    let project = Project::bare();
    let ran = project.run(&["init", "--dry-run", "--engine", "mock"]);
    ran.succeeds();
    let doc = ran.json();
    assert!(doc["app_dir"].as_str().unwrap().ends_with("/.ctxloom"));
    assert!(doc.get("existed").is_none(), "{doc}");
    project.file_is_absent(".ctxloom/config.yaml");
    project.file_is_absent(".ctxloom/.gitignore");
}
