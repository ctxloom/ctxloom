//! The secret-files layer: each `${file:PATH}` source of a contained child's
//! environment is one read-only file mount at `/run/secrets/<NAME>`, the
//! Docker/Podman secrets location. A source that is not a plain file is
//! refused, never mounted as something else.

use coded_diagnostic::Diagnostic;

use super::*;
use crate::tree_fake_test_support::FakeTree;
use crate::{Access, LayerAt};

const TOKEN: &str = "/h/.config/secrets/claude-token";

fn declared(tree: &FakeTree, files: &[(&str, &str)]) -> Result<Vec<LayerMount>, LayerRefusal> {
    SecretFilesLayer::of(
        files
            .iter()
            .map(|(name, host)| ((*name).to_string(), (*host).to_string()))
            .collect(),
    )
    .mounts(&LayerAt { implicit: &[] }, tree)
}

/// A secret file is one read-only mount at `/run/secrets/<VARIABLE>`.
#[test]
fn a_secret_file_is_one_read_only_mount_at_run_secrets_under_its_variables_name() {
    let tree = FakeTree::new().file(TOKEN, "fake");
    let got = declared(&tree, &[("CLAUDE_CODE_OAUTH_TOKEN", TOKEN)]).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].layer().as_str(), "secret-files");
    assert_eq!(got[0].host(), TOKEN);
    assert_eq!(got[0].target(), "/run/secrets/CLAUDE_CODE_OAUTH_TOKEN");
    assert_eq!(got[0].access(), Access::Ro);
}

/// A secret source that is absent or a directory is refused as unavailable, and
/// a link is refused by the link-safe walk.
#[test]
fn a_secret_file_that_is_absent_a_directory_or_a_link_is_refused() {
    let absent = FakeTree::new().dir("/h/.config/secrets");
    let refused = declared(&absent, &[("T", TOKEN)]).unwrap_err();
    assert_eq!(
        refused,
        LayerRefusal::SecretFileUnavailable {
            path: TOKEN.to_string()
        }
    );
    assert_eq!(refused.code(), "isolation-ports-secret-file-unavailable");
    let dir = FakeTree::new().dir(TOKEN);
    assert!(matches!(
        declared(&dir, &[("T", TOKEN)]),
        Err(LayerRefusal::SecretFileUnavailable { .. })
    ));
    let link = FakeTree::new().link(TOKEN);
    assert!(matches!(
        declared(&link, &[("T", TOKEN)]),
        Err(LayerRefusal::Walk(_))
    ));
}

/// With no secret files the layer declares no mounts.
#[test]
fn no_secret_file_is_no_mount() {
    assert!(declared(&FakeTree::new(), &[]).unwrap().is_empty());
}
