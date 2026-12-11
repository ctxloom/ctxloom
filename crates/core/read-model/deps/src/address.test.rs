use super::*;

/// A remote is stored under the address its URL format stands for: owner/repo
/// is GitHub, ssh is converted to https, and file URLs and whitespace-padded
/// input are accepted.
#[test]
fn test_a_remote_is_stored_under_the_address_its_url_formats_stand_for() {
    for (raw, stored) in [
        ("alice/ctxloom", "https://github.com/alice/ctxloom"),
        (
            "https://github.com/alice/ctxloom",
            "https://github.com/alice/ctxloom",
        ),
        (
            "https://git.example.com/corp/ctxloom",
            "https://git.example.com/corp/ctxloom",
        ),
        (
            "git@github.com:alice/ctxloom.git",
            "https://github.com/alice/ctxloom.git",
        ),
        ("file:///srv/bundles.git", "file:///srv/bundles.git"),
        ("  https://h/o/r  ", "https://h/o/r"),
    ] {
        assert_eq!(stored_url(raw).as_deref(), Ok(stored), "{raw}");
    }
}

/// An address that names no repository is refused where it is written, naming
/// the text given.
#[test]
fn test_an_address_that_names_no_repository_is_refused() {
    for raw in ["", "bundles", "f", "~/bundles.git", "https://", "git@host"] {
        let refused = stored_url(raw).expect_err(raw);
        assert!(
            matches!(&refused, DepsError::NoRepository { url, .. } if url == raw.trim()),
            "{raw}: {refused:?}"
        );
    }
}

/// Different spellings of one repository (scheme, case, trailing slash, .git,
/// ssh, shorthand) share one repository key; different repositories and non-
/// addresses do not.
#[test]
fn test_two_spellings_of_one_repository_share_a_key() {
    let spellings = [
        "https://github.com/o/r",
        "https://GitHub.com/o/r/",
        "https://github.com/o/r.git",
        "git@github.com:o/r.git",
        "o/r",
    ];
    let keys: Vec<_> = spellings
        .iter()
        .map(|s| repository_key(&stored_url(s).expect(s)))
        .collect();
    assert!(
        keys.iter().all(|k| k.as_deref() == Some("github.com/o/r")),
        "{keys:?}"
    );
    assert_eq!(
        repository_key("file:///srv/r.git").as_deref(),
        Some("file:///srv/r")
    );
    assert!(same_repository("https://h/o/r", "git@h:o/r.git"));
    assert!(!same_repository("https://h/o/r", "https://h/o/s"));
    assert!(!same_repository("bundles", "bundles"));
    assert!(!same_repository("https://h/o/r", "file:///h/o/r"));
}

/// Every spelling of a repository caches in one directory named by its host and
/// path, a degenerate address caches nowhere, and nothing climbs out of the
/// cache root.
#[test]
fn test_a_clone_is_cached_under_the_repository_s_host_and_path() {
    let segments = |url: &str| cache_segments(url);
    assert_eq!(
        segments("https://github.com/o/r.git"),
        Some(vec![
            "github.com".to_string(),
            "o".to_string(),
            "r".to_string()
        ])
    );
    assert_eq!(
        segments("file:///tmp/a/r/remote.git"),
        Some(["tmp", "a", "r", "remote"].map(String::from).to_vec())
    );
    assert_eq!(
        segments("git@github.com:o/r.git"),
        segments("https://github.com/o/r")
    );
    assert_eq!(segments("https://"), None);
    assert_eq!(segments("bundles"), None);
    // The cache root itself is never an answer, and nothing climbs out of it.
    assert_eq!(segments("file:///"), None);
    assert_eq!(
        segments("file:///a/../../etc/x"),
        Some(["a", "etc", "x"].map(String::from).to_vec())
    );
}

/// A colon in a cache segment is an underscore on every OS, so a port or a
/// Windows drive gives one cache layout everywhere (owner ruling 2026-11-12).
#[test]
fn test_a_colon_in_a_cache_segment_is_an_underscore_on_every_os() {
    assert_eq!(
        cache_segments("https://host:8443/o/r.git"),
        Some(["host_8443", "o", "r"].map(String::from).to_vec())
    );
    assert_eq!(
        cache_segments("file:///C:/work/r/remote.git"),
        Some(["C_", "work", "r", "remote"].map(String::from).to_vec())
    );
    assert_eq!(
        cache_segments("file:///a/b:c:d/r.git"),
        Some(["a", "b_c_d", "r"].map(String::from).to_vec())
    );
}

/// The lock key is the version-less canonical reference of a bundle, with the
/// repository path kept as written; an unusable address or an empty bundle has
/// none.
#[test]
fn test_the_canonical_reference_to_a_bundle_of_a_repository() {
    for (url, bundle, want) in [
        (
            "file:///tmp/x/remote.git",
            "demo",
            "ctxloom+file:///tmp/x/remote.git//bundles/demo",
        ),
        (
            "https://github.com/o/r",
            "demo",
            "ctxloom+git://github.com/o/r//bundles/demo",
        ),
        (
            "https://github.com/o/r.git",
            "a/b",
            "ctxloom+git://github.com/o/r.git//bundles/a/b",
        ),
        (
            "https://Example.com/o/r.git",
            "x",
            "ctxloom+git://example.com/o/r.git//bundles/x",
        ),
    ] {
        assert_eq!(canonical_ref(url, bundle).as_deref(), Some(want), "{url}");
    }
    assert_eq!(canonical_ref("bundles", "x"), None);
    assert_eq!(canonical_ref("file:///x", ""), None);
}

/// Absolute and relative paths are local paths; bare words, owner/repo, URLs,
/// home-relative paths and empty text are addresses.
#[test]
fn test_a_local_path_is_told_from_an_address() {
    for yes in ["/srv/bundles.git", "./bundles.git", "../bundles.git"] {
        assert!(is_local_path(yes), "{yes}");
    }
    for no in [
        "bundles",
        "alice/ctxloom",
        "file:///x",
        "https://h/o/r",
        "~/x",
        "",
    ] {
        assert!(!is_local_path(no), "{no}");
    }
}

fn detail(raw: &str) -> String {
    match stored_url(raw).expect_err(raw) {
        DepsError::NoRepository { detail, .. } => detail,
        other => panic!("{raw}: {other:?}"),
    }
}

/// A refused address says why: a bare word, an unsupported scheme or shape, a
/// home-relative path, a local path, or a missing host and path.
#[test]
fn test_a_refused_address_says_which_way_it_went_wrong() {
    for raw in ["", "bundles"] {
        assert!(detail(raw).contains("bare word"), "{raw}");
    }
    for raw in [
        "ftp://h/o/r",
        "a:b",
        "git@h:",
        "u@:o/r",
        "a/b@h:o/r",
        "owner/",
        "git@host://x",
    ] {
        assert!(
            detail(raw).contains("https, http or file URL"),
            "{raw}: {}",
            detail(raw)
        );
    }
    assert!(detail("~/x").contains("absolute path"));
    assert!(detail("/abs/path").contains("resolved to the repository"));
    assert!(detail("https://").contains("no host and path"));
}

/// Dot and dot-dot count as local paths while three dots, hidden names and a
/// bare tilde do not.
#[test]
fn test_a_path_on_this_machine_is_recognised() {
    for raw in ["/a", "./a", "../a", ".", ".."] {
        assert!(is_local_path(raw), "{raw}");
    }
    for raw in ["a", "a/b", "...", ".a", "~"] {
        assert!(!is_local_path(raw), "{raw}");
    }
}

/// An http address names an owner and a repository, tolerating .git, a trailing
/// slash and a port.
#[test]
fn test_an_http_address_names_an_owner_and_a_repository() {
    for (url, want) in [
        ("https://github.com/acme/hub", ("acme", "hub")),
        ("https://github.com/acme/hub.git", ("acme", "hub")),
        ("https://github.com/acme/hub/", ("acme", "hub")),
        ("http://ghe.corp.test:8080/acme/hub.git", ("acme", "hub")),
    ] {
        assert_eq!(
            owner_repo(url),
            Some((want.0.to_string(), want.1.to_string())),
            "{url}"
        );
    }
}

/// An address without exactly an owner and a repository, or not http, names
/// none.
#[test]
fn test_an_address_that_is_not_an_owner_and_a_repository_names_none() {
    for url in [
        "https://github.com/acme",
        "https://github.com/acme/hub/extra",
        "https://github.com/",
        "https://github.com",
        "file:///srv/acme/hub.git",
        "ssh://git@github.com/acme/hub",
        "acme/hub",
        "",
    ] {
        assert_eq!(owner_repo(url), None, "{url}");
    }
}

/// An empty owner or empty repository segment names none.
#[test]
fn test_an_empty_owner_or_an_empty_repository_names_none() {
    for url in [
        "https://github.com//hub",
        "https://github.com/acme/.git",
        "https://github.com/acme//",
        "https://github.com///",
    ] {
        assert_eq!(owner_repo(url), None, "{url}");
    }
}

/// An address, its repository key and its lock key (for the bundle `b`).
type Pinned = (&'static str, &'static str, Option<&'static str>);

const PINNED: &[Pinned] = &[
    (
        "https://github.com/o/r",
        "github.com/o/r",
        Some("ctxloom+git://github.com/o/r//bundles/b"),
    ),
    (
        "https://GitHub.com/o/r/",
        "github.com/o/r",
        Some("ctxloom+git://github.com/o/r//bundles/b"),
    ),
    (
        "https://github.com:8443/acme/hub",
        "github.com:8443/acme/hub",
        Some("ctxloom+git://github.com:8443/acme/hub//bundles/b"),
    ),
    (
        "https://GitHub.com:443/acme/hub",
        "github.com:443/acme/hub",
        Some("ctxloom+git://github.com/acme/hub//bundles/b"),
    ),
    (
        "http://github.com:80/acme/hub",
        "github.com:80/acme/hub",
        Some("ctxloom+git://github.com:80/acme/hub//bundles/b"),
    ),
    (
        "https://[::1]:8443/acme/hub",
        "[::1]:8443/acme/hub",
        Some("ctxloom+git://[::1]:8443/acme/hub//bundles/b"),
    ),
    (
        "https://github.com:/acme/hub",
        "github.com:/acme/hub",
        Some("ctxloom+git://github.com/acme/hub//bundles/b"),
    ),
    (
        "https://g\u{131}thub.com/acme/hub",
        "g\u{131}thub.com/acme/hub",
        Some("ctxloom+git://g\u{131}thub.com/acme/hub//bundles/b"),
    ),
    (
        "https://github.com/acme/hub?x=1",
        "github.com/acme/hub?x=1",
        Some("ctxloom+git://github.com/acme/hub%3Fx=1//bundles/b"),
    ),
    (
        "https://github.com/acme/hub#frag",
        "github.com/acme/hub",
        Some("ctxloom+git://github.com/acme/hub%23frag//bundles/b"),
    ),
    (
        "https://github.com/acme/h%75b",
        "github.com/acme/h%75b",
        Some("ctxloom+git://github.com/acme/h%2575b//bundles/b"),
    ),
    (
        "https://github.com/%61cme/hub",
        "github.com/%61cme/hub",
        Some("ctxloom+git://github.com/%2561cme/hub//bundles/b"),
    ),
    (
        "https://github.com/acme/hub%2Fx",
        "github.com/acme/hub%2Fx",
        Some("ctxloom+git://github.com/acme/hub%252Fx//bundles/b"),
    ),
    (
        "https://github.com/./acme/hub",
        "github.com/./acme/hub",
        Some("ctxloom+git://github.com/acme/hub//bundles/b"),
    ),
    (
        "https://github.com/acme/hub.git?ref=x",
        "github.com/acme/hub.git?ref=x",
        Some("ctxloom+git://github.com/acme/hub.git%3Fref=x//bundles/b"),
    ),
    (
        "https://user@github.com/acme/hub",
        "user@github.com/acme/hub",
        None,
    ),
    (
        "file:///tmp/x/remote.git",
        "file:///tmp/x/remote",
        Some("ctxloom+file:///tmp/x/remote.git//bundles/b"),
    ),
];

/// The lock key is persisted, so every address form the parser has accepted
/// keeps exactly its stored text, repository key and lock key; odd forms are
/// pinned as they are because a lockfile may hold them.
#[test]
fn test_every_accepted_address_form_keeps_the_key_it_has_always_had() {
    for &(raw, key, canonical) in PINNED {
        assert_eq!(
            stored_url(raw).as_deref(),
            Ok(raw),
            "{raw}: stored as written"
        );
        assert_eq!(
            repository_key(raw).as_deref(),
            Some(key),
            "{raw}: repository key"
        );
        assert_eq!(
            canonical_ref(raw, "b").as_deref(),
            canonical,
            "{raw}: lock key"
        );
    }
}

/// A query, a fragment, a dot segment or user info is not part of the
/// repository's owner or name, as a URL parser reads the address.
#[test]
fn test_a_query_a_fragment_or_a_dot_segment_is_not_part_of_the_owner_or_repository() {
    for url in [
        "https://github.com/acme/hub?x=1",
        "https://github.com/acme/hub#frag",
        "https://github.com/acme/hub.git?ref=x",
        "https://github.com/./acme/hub",
        "https://github.com/x/../acme/hub",
        "https://user:pw@github.com/acme/hub",
    ] {
        assert_eq!(
            owner_repo(url),
            Some(("acme".to_string(), "hub".to_string())),
            "{url}"
        );
    }
}

/// A query or fragment straight after the host ends the authority, leaving no
/// owner or repository.
#[test]
fn test_a_query_or_fragment_straight_after_the_host_leaves_no_owner_or_repository() {
    for url in [
        "https://github.com?x/acme/hub",
        "https://github.com#x/acme/hub",
    ] {
        assert_eq!(owner_repo(url), None, "{url}");
    }
}

/// An address a URL parser refuses (a bad port, a host containing a query) is
/// refused where it is written rather than stored to fail at the first fetch.
#[test]
fn test_an_address_a_url_parser_refuses_is_not_stored() {
    for raw in [
        "https://github.com?x/acme/hub",
        "https://github.com:99999/o/r",
        "https://github.com:port/o/r",
    ] {
        let refused = stored_url(raw).expect_err(raw);
        assert!(
            matches!(&refused, DepsError::NoRepository { url, .. } if url == raw),
            "{raw}: {refused:?}"
        );
    }
}
