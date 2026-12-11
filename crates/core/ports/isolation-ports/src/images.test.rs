//! Which image a container runs: the base setting and the project's
//! devcontainer decide where it comes from (explicit setting, else the
//! devcontainer, else ctxloom's fallback), and the tag says what went into it.

use super::*;

fn dockerfile(path: &str) -> Devcontainer {
    Devcontainer {
        path: path.to_string(),
        compose: false,
        containerfile: "/p/.devcontainer/Dockerfile".to_string(),
        context: "/p/.devcontainer".to_string(),
    }
}

/// With no base setting and no devcontainer the image is ctxloom's fallback.
#[test]
fn an_unset_base_with_no_devcontainer_is_the_fallback() {
    assert_eq!(source_of(None, None), Ok(Source::Fallback));
}

/// With no base setting a detected devcontainer is adopted as the image source.
#[test]
fn an_unset_base_adopts_the_projects_devcontainer() {
    let dc = dockerfile(".devcontainer/devcontainer.json");
    assert_eq!(
        source_of(None, Some(&dc)),
        Ok(Source::Devcontainer(dc.clone()))
    );
}

/// the demotion: an explicit word outranks what is detected, and a detected
/// devcontainer is never replaced by the default unless the user says so
#[test]
fn an_explicit_ctxloom_base_outranks_a_detected_devcontainer() {
    let dc = dockerfile(".devcontainer/devcontainer.json");
    assert_eq!(source_of(Some("ctxloom"), Some(&dc)), Ok(Source::Fallback));
}

/// An explicit image reference is a local image whether or not the project has
/// a devcontainer.
#[test]
fn an_explicit_image_ref_is_a_local_image_whatever_the_project_has() {
    let dc = dockerfile(".devcontainer/devcontainer.json");
    assert_eq!(
        source_of(Some("my-base:1"), Some(&dc)),
        Ok(Source::Local("my-base:1".to_string()))
    );
    assert_eq!(
        source_of(Some("my-base:1"), None),
        Ok(Source::Local("my-base:1".to_string()))
    );
}

/// Asking for the `devcontainer` base when the project has none is refused.
#[test]
fn an_explicit_devcontainer_base_without_one_is_refused() {
    assert_eq!(
        source_of(Some("devcontainer"), None),
        Err(ImageError::DevcontainerMissing)
    );
}

/// A compose-based devcontainer is refused wherever it would become the base,
/// and does not trouble a base that does not use it.
#[test]
fn a_compose_devcontainer_is_refused_where_it_would_be_the_base() {
    let dc = Devcontainer {
        path: ".devcontainer/devcontainer.json".to_string(),
        compose: true,
        containerfile: String::new(),
        context: String::new(),
    };
    let refused = Err(ImageError::ComposeDevcontainer {
        path: dc.path.clone(),
    });
    assert_eq!(source_of(None, Some(&dc)), refused);
    assert_eq!(source_of(Some("devcontainer"), Some(&dc)), refused);
    // a base that does not use it is not troubled by it
    assert_eq!(source_of(Some("ctxloom"), Some(&dc)), Ok(Source::Fallback));
    assert_eq!(
        source_of(Some("x:1"), Some(&dc)),
        Ok(Source::Local("x:1".to_string()))
    );
}

/// A base that is not a valid image reference is refused with the value named,
/// while ordinary references with registries, tags and digests are accepted.
#[test]
fn a_base_that_is_no_image_ref_is_refused_naming_it() {
    for bad in ["", " ", "a b", "-rm", "a;b", "a\nb", "$(x)", "a'b"] {
        assert_eq!(
            source_of(Some(bad), None),
            Err(ImageError::BaseInvalid {
                value: bad.to_string()
            }),
            "{bad:?}"
        );
    }
    for good in [
        "img",
        "img:1.2",
        "reg.example:5000/team/img:tag",
        "img@sha256:ab",
    ] {
        assert!(source_of(Some(good), None).is_ok(), "{good}");
    }
}

/// An image identity is twelve lowercase hex digits.
#[test]
fn the_identity_is_twelve_lowercase_hex_digits() {
    let id = identity(&[b"base", b"layer"]);
    assert_eq!(id.len(), 12);
    assert!(id
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
}

/// the first 12 hex of sha256 over the parts, each led by its length as a big-endian u64; the expected
/// value is computed independently (python hashlib)
#[test]
fn the_identity_is_the_sha256_of_the_length_prefixed_parts() {
    assert_eq!(identity(&[b"a", b"bc"]), "3fafa1cf2f19");
}

/// Changing any part changes the identity, regrouping bytes across parts
/// changes it too, and the same parts always give the same identity.
#[test]
fn editing_any_part_changes_the_identity_and_part_boundaries_matter() {
    let base = identity(&[b"base", b"layer"]);
    assert_ne!(base, identity(&[b"base2", b"layer"]));
    assert_ne!(base, identity(&[b"base", b"layer2"]));
    assert_ne!(identity(&[b"ab", b"c"]), identity(&[b"a", b"bc"]));
    assert_eq!(base, identity(&[b"base", b"layer"]));
}

/// The image tag is `ctxloom-agent-<engine>:<identity>`.
#[test]
fn the_tag_names_the_engine_and_the_identity() {
    assert_eq!(
        tag("claude-code", "0123456789ab"),
        "ctxloom-agent-claude-code:0123456789ab"
    );
}

/// Every diagnostic sample carries an `isolation-ports-` prefixed code.
#[test]
fn every_sample_has_a_message() {
    for sample in diagnostic_samples() {
        assert!(
            sample.code().starts_with("isolation-ports-"),
            "{}",
            sample.code()
        );
    }
}
