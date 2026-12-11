//! The fakes are the oracle the use cases are held to: what they answer is
//! held here.

use ctxloom_ports::ContentRepo;
use deps_ports::{BundleSlot, CachePath, DepsFiles, Remotes, Repository};

use super::*;

const URL: &str = "file:///srv/origin.git";

fn repo(url: &str) -> Repository {
    Repository {
        url: url.to_string(),
        cache: CachePath::new(vec!["x".to_string()]).expect("a plain name"),
    }
}

/// The fake remotes answer tags only for a repository that has been cloned, as a real cache
/// would.
#[test]
fn test_a_repository_is_read_only_once_cloned() {
    let remotes = FakeRemotes::default();
    remotes.serve(URL);
    let sha = remotes.commit(URL, &demo("1.0.0", "one"));
    remotes.tag(URL, "v1.0.0", &sha);
    assert!(remotes.tags(&repo(URL)).is_err());
    remotes.ensure(&repo(URL)).expect("clones");
    assert_eq!(remotes.tags(&repo(URL)), Ok(vec!["v1.0.0".to_string()]));
    assert!(remotes.tags(&repo("file:///srv/never.git")).is_err());
}

/// The fake remotes resolve a branch name to its commit after the clone is fetched.
#[test]
fn test_a_branch_resolves_to_its_commit() {
    let remotes = FakeRemotes::default();
    remotes.serve(URL);
    let first = remotes.commit(URL, &demo("1.0.0", "one"));
    remotes.commit(URL, &demo("2.0.0", "two"));
    remotes.branch(URL, "topic", &first);
    remotes.ensure(&repo(URL)).expect("clones");
    remotes.refresh(&repo(URL)).expect("fetches");
    assert_eq!(remotes.resolve_ref(&repo(URL), "topic"), Ok(first));
}

fn slot(identity: &str) -> BundleSlot {
    let path = || CachePath::new(vec!["x".to_string()]).expect("a plain name");
    BundleSlot {
        identity: identity.to_string(),
        repository: path(),
        bundle: path(),
    }
}

/// The fake files report the registry and lock paths the use cases expect under the project.
#[test]
fn test_the_files_say_where_they_are() {
    let files = FakeFiles::default();
    assert_eq!(files.registry_path(), "/p/.ctxloom/remotes.yaml");
    assert_eq!(files.lock_path(), "/p/.ctxloom/lock.yaml");
}

/// The fake files' prune names only identities none of whose installed trees is kept by the
/// lock.
#[test]
fn test_a_prune_names_only_identities_no_tree_of_which_is_kept() {
    let files = FakeFiles::default();
    let tree = RepoTree::new();
    let none = std::collections::BTreeSet::new();
    files
        .install(&slot("kept"), "a", &tree, &none)
        .expect("installs");
    files
        .install(&slot("gone"), "b", &tree, &none)
        .expect("installs");
    // `kept` is locked at a commit other than the installed one.
    let gone = files
        .prune(&[("kept".to_string(), "other".to_string())])
        .expect("prunes");
    assert_eq!(gone, vec!["gone".to_string()]);
    assert!(files.installed_identities().is_empty());
}

/// The fake files report a place as existing only when it is a directory made or a bundle
/// placed, not a path beneath it.
#[test]
fn test_a_place_exists_as_a_directory_or_as_a_placed_bundle() {
    let files = FakeFiles::default();
    assert!(!files.exists("/d"));
    files.directory("/d");
    assert!(files.exists("/d"));
    assert!(!files.exists("/d/x"));
}

/// The fake content has a root only once a bundle is placed, and says where a bundle's manifest
/// lives.
#[test]
fn test_the_content_has_a_root_only_with_bundles() {
    let content = FakeContent::default();
    assert!(!content.has_root().expect("answers"));
    content.bundle("project", &[ENVELOPE]);
    assert!(content.has_root().expect("answers"));
    assert_eq!(
        content.manifest_path("demo"),
        "/p/.ctxloom/content/bundles/v2/demo/bundle.yaml"
    );
}
