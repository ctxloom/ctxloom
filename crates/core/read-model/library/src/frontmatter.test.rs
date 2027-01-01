//! Ported from Go's `internal/adapters/content/frontmatter_test.go`
//! (860336c4e).

use super::*;

/// A body holding its own `---` rule and mustaches comes back byte for byte after the
/// front matter is split off.
#[test]
fn test_a_body_with_its_own_rule_and_mustaches_is_not_corrupted() {
    let body = "Intro paragraph.\n\n---\n\nAfter the rule: {{ not_a_template }} and {{{ triple }}}.\n\n---\n";
    let raw = format!("---\ntags:\n  - edge-case\n---\n{body}");
    let split = split_front_matter(&raw).expect("front matter is found");
    assert_eq!(split.meta.trim(), "tags:\n  - edge-case");
    assert_eq!(split.body, body);
}

/// No fence, an unclosed fence or a fence not on the first line is not front matter;
/// reading it as such would swallow the document into metadata.
#[test]
fn test_absent_and_unterminated_front_matter_is_none() {
    for (what, raw) in [
        ("no fence at all", "# Just a heading\n\nSome prose.\n"),
        // An unterminated block must NOT be read as front matter: that would
        // swallow the whole document into metadata and leave an empty body.
        (
            "unterminated",
            "---\ntags:\n  - a\n\nstill prose, no closing fence\n",
        ),
        (
            "fence not on the first line",
            "\n---\ntags: [a]\n---\nbody\n",
        ),
    ] {
        assert_eq!(split_front_matter(raw), None, "{what}");
    }
}

/// A fence line may carry trailing blanks and a CRLF file's fences are still fences.
#[test]
fn test_a_fence_line_may_end_in_blanks_or_a_carriage_return() {
    let split = split_front_matter("---  \r\ntags: [a]\r\n---\t\r\nbody\r\n").expect("fenced");
    assert_eq!(split.meta, "tags: [a]\r\n");
    assert_eq!(split.body, "body\r\n");
}

/// Sidecar detection, stem extraction and sidecar path building handle nested names, and
/// a bare `.meta.yaml` is no sidecar.
#[test]
fn test_path_helpers() {
    let cases = [
        ("fragments/solid.md", false, "solid"),
        ("fragments/solid.distilled.md", false, "solid"),
        ("fragments/.solid.meta.yaml", true, "solid"),
        ("fragments/.solid.distilled.meta.yaml", true, "solid"),
        ("mcp/postgres.yaml", false, "postgres"),
        ("mcp/.postgres.meta.yaml", true, "postgres"),
        ("hooks/pre_tool/guard.yaml", false, "guard"),
        ("skills/.code-reviewer.meta.yaml", true, "code-reviewer"),
        ("skills/code-reviewer/SKILL.md", false, "SKILL"),
    ];
    for (path, is_meta, stem) in cases {
        assert_eq!(is_meta_path(path), is_meta, "is_meta_path({path})");
        assert_eq!(stem_of(path), stem, "stem_of({path})");
    }
    assert_eq!(meta_path("mcp/postgres.yaml"), "mcp/.postgres.meta.yaml");
    // paths.go MetaPathForName: the dot goes on the LAST segment of a name
    // that holds a separator, or the sidecar lands in a hidden directory.
    assert_eq!(
        meta_path_for_name("hooks", "pre_tool/guard"),
        "hooks/pre_tool/.guard.meta.yaml"
    );
    // paths.go IsMetaPath: the bare `.meta.yaml` is no sidecar.
    assert!(!is_meta_path("fragments/..meta.yaml"));
}

/// A skills declared name and description are those of its front matter.
#[test]
fn a_skills_declared_name_and_description_are_those_of_its_front_matter() {
    let text = "---\nname: review\ndescription: \"reviews: all of it\"\n---\nBODY\n";
    assert_eq!(
        skill_declared(text),
        ("review".to_string(), "reviews: all of it".to_string())
    );
    // Without front matter, or with some that is not YAML, it declares nothing.
    for text in ["BODY\n", "---\na: [b\n---\nBODY\n", "---\nname: x\n"] {
        assert_eq!(
            skill_declared(text),
            (String::new(), String::new()),
            "{text}"
        );
    }
}
