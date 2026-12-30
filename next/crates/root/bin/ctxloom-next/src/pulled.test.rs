use coded_diagnostic::Diagnostic;
use deps_ports::{CachePath, Remotes, Repository};

use super::NoRemotes;

#[test]
fn test_every_call_that_would_reach_a_remote_or_write_is_refused_by_its_name() {
    let repo = Repository {
        url: "https://example.org/owner/repo".to_owned(),
        cache: CachePath::new(vec!["repo".to_owned()]).expect("a path"),
    };
    let refused = NoRemotes.refresh(&repo).expect_err("refused");
    assert_eq!(refused.code(), "ctxloom-next-remote-refused");
    assert!(format!("{refused:?}").contains("refresh"), "{refused:?}");
    assert!(NoRemotes.ensure(&repo).is_err());
    assert!(NoRemotes
        .publish(&repo, &Default::default(), &Default::default(), "m")
        .is_err());
}
