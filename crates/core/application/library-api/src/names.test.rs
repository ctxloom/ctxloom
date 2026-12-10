//! The library's resource names (OD-40, B1).

use super::*;
use crate::NameRefused;
use coded_diagnostic::Diagnostic as _;
use daemon_proto::v1;

const P: &str = "projects/calm-otter";

/// A bundle's resource name places it by origin (project, remote, companion or home), and its origin enum is derived from the same catalog text.
#[test]
fn test_a_bundles_name_says_its_origin() {
    assert_eq!(bundle_name(P, "demo"), "projects/calm-otter/bundles/demo");
    assert_eq!(
        bundle_name(P, "ctxloom+local:demo"),
        "projects/calm-otter/bundles/demo"
    );
    assert_eq!(
        bundle_name(P, "acme/rules"),
        "projects/calm-otter/remotes/acme/bundles/rules"
    );
    assert_eq!(
        bundle_name(P, "ctxloom+companion:taskloom"),
        "projects/calm-otter/companions/taskloom/bundles/loadout"
    );
    assert_eq!(
        bundle_name("users/me", "ctxloom"),
        "users/me/bundles/ctxloom"
    );
    assert_eq!(origin("demo", false), v1::bundle::Origin::Project);
    assert_eq!(origin("ctxloom", true), v1::bundle::Origin::Builtin);
    assert_eq!(origin("acme/rules", false), v1::bundle::Origin::Remote);
    assert_eq!(
        origin("ctxloom+companion:taskloom", false),
        v1::bundle::Origin::Companion
    );
}

/// An item's resource name sits below its bundle's, with prompts named commands and mcp named mcpServers; references that name no valid item yield none.
#[test]
fn test_an_items_name_is_below_its_bundles() {
    assert_eq!(
        reference_name(P, "demo#fragments/x").as_deref(),
        Some("projects/calm-otter/bundles/demo/fragments/x")
    );
    assert_eq!(
        reference_name(P, "demo#prompts/review").as_deref(),
        Some("projects/calm-otter/bundles/demo/commands/review")
    );
    assert_eq!(
        reference_name(P, "ctxloom+companion:acme#fragments/f").as_deref(),
        Some("projects/calm-otter/companions/acme/bundles/loadout/fragments/f")
    );
    assert_eq!(
        item_name(P, "demo", "mcp", "tree-sitter"),
        "projects/calm-otter/bundles/demo/mcpServers/tree-sitter"
    );
    assert_eq!(reference_name(P, "demo"), None);
    assert_eq!(reference_name(P, "demo#widgets/x"), None);
    assert_eq!(reference_name(P, "demo#fragments/a/b"), None);
    assert_eq!(
        reference_name(P, "https://github.com/acme/x@bundles/y#profiles/p"),
        None
    );
}

/// A configured reference becomes a resource name where its text says which place it names, and keeps its text where it does not.
#[test]
fn test_a_reference_is_a_name_where_its_text_places_it() {
    assert_eq!(
        profile_ref(P, "base"),
        "projects/calm-otter/bundles/project/profiles/base"
    );
    assert_eq!(
        profile_ref(P, "vendor/kit#profiles/reach"),
        "projects/calm-otter/remotes/vendor/bundles/kit/profiles/reach"
    );
    assert_eq!(profile_ref(P, "acme/base"), "acme/base");
    assert_eq!(bundle_ref(P, "demo"), "projects/calm-otter/bundles/demo");
    assert_eq!(
        bundle_ref(P, "team/runbook"),
        "projects/calm-otter/remotes/team/bundles/runbook"
    );
    assert_eq!(
        bundle_ref(P, "demo#fragments/x"),
        "projects/calm-otter/bundles/demo/fragments/x"
    );
    let url = "https://github.com/acme/x@bundles/y";
    assert_eq!(bundle_ref(P, url), url);
}

/// A reference with an empty bundle, a version or another scheme keeps its text, and a companion reference is named as that companion's loadout.
#[test]
fn test_a_reference_that_names_no_bundle_keeps_its_text() {
    assert_eq!(reference_name(P, "#fragments/x"), None);
    assert_eq!(bundle_ref(P, "#fragments/x"), "#fragments/x");
    assert_eq!(bundle_ref(P, ""), "");
    assert_eq!(bundle_ref(P, "kit@v1"), "kit@v1");
    assert_eq!(bundle_ref(P, "host:kit"), "host:kit");
    assert_eq!(
        bundle_ref(P, "ctxloom+companion:taskloom"),
        "projects/calm-otter/companions/taskloom/bundles/loadout"
    );
    assert_eq!(
        bundle_ref(P, "ctxloom+local:demo"),
        "projects/calm-otter/bundles/demo"
    );
}

/// A bundle's resource name reads back as the catalog name it was made from, and names that are not its own come back unchanged.
#[test]
fn a_bundle_s_name_reads_back_as_its_catalog_name() {
    for catalog in ["demo", "acme/rules", "ctxloom+companion:acme-tool"] {
        let name = super::bundle_name("projects/p", catalog);
        assert_eq!(super::catalog_name("projects/p", &name), catalog, "{name}");
    }
    assert_eq!(super::catalog_name("users/me", "users/me/bundles/x"), "x");
    assert_eq!(
        super::catalog_name("projects/p", "other/thing"),
        "other/thing"
    );
    assert_eq!(
        super::catalog_name("projects/p", "projects/p/odd/x"),
        "projects/p/odd/x"
    );
}

/// Every bundle text a command takes becomes a target and reads back exactly as typed, escaping slashes and percents, so refusals say what the user wrote.
#[test]
fn every_bundle_text_a_command_takes_reads_back_as_typed() {
    let parent = "projects/calm-otter";
    for (text, target) in [
        ("demo", "/bundles/demo"),
        ("vendor/kit", "/remotes/vendor/bundles/kit"),
        ("ctxloom+companion:acme", "/companions/acme/bundles/loadout"),
        ("ctxloom+local:demo", "/bundles/ctxloom+local:demo"),
        (
            "demo#fragments/testing",
            "/bundles/demo#fragments%2Ftesting",
        ),
        (
            "github.com/o/r.git/kit",
            "/bundles/github.com%2Fo%2Fr.git%2Fkit",
        ),
        ("50%/x", "/bundles/50%25%2Fx"),
    ] {
        assert_eq!(super::bundle_target(text).unwrap(), target, "{text}");
        let name = format!("{parent}{target}");
        assert_eq!(
            super::bundle_under(parent, &name).as_deref(),
            Some(text),
            "{name}"
        );
    }
    assert_eq!(super::bundle_under(parent, "users/me/bundles/demo"), None);
    assert_eq!(super::bundle_under(parent, parent), None);
}

/// Every item reference a command takes becomes a target and reads back exactly as typed, including references with odd or missing item paths.
#[test]
fn every_item_reference_a_command_takes_reads_back_as_typed() {
    let parent = "users/me";
    for (reference, target) in [
        ("demo#fragments/testing", "/bundles/demo/fragments/testing"),
        (
            "ctxloom#prompts/distill",
            "/bundles/ctxloom/prompts/distill",
        ),
        (
            "vendor/kit#profiles/reach",
            "/remotes/vendor/bundles/kit/profiles/reach",
        ),
        ("not-a-real-reference", "/bundles/not-a-real-reference"),
        ("demo#fragments", "/bundles/demo/-/fragments"),
        ("demo#a/b/c", "/bundles/demo/-/a%2Fb%2Fc"),
        ("demo#-/x", "/bundles/demo/-/-%2Fx"),
        ("demo#", "/bundles/demo/-/"),
        (
            "ctxloom+companion:acme#fragments/rules",
            "/companions/acme/bundles/loadout/fragments/rules",
        ),
    ] {
        assert_eq!(
            super::reference_target(reference).unwrap(),
            target,
            "{reference}"
        );
        let name = format!("{parent}{target}");
        assert_eq!(
            super::reference_under(parent, &name).as_deref(),
            Some(reference),
            "{name}"
        );
    }
}

/// Every profile text a command takes becomes a target and reads back exactly as typed.
#[test]
fn every_profile_text_a_command_takes_reads_back_as_typed() {
    let parent = "projects/calm-otter";
    for (text, target) in [
        ("dev", "/profiles/dev"),
        ("a/b", "/profiles/a%2Fb"),
        ("50%", "/profiles/50%25"),
        ("", "/profiles/"),
        ("demo#profiles/x", "/bundles/demo/profiles/x"),
        (
            "ctxloom+local:project#profiles/dev",
            "/bundles/ctxloom+local:project/profiles/dev",
        ),
        (
            "vendor/kit#profiles/reach",
            "/remotes/vendor/bundles/kit/profiles/reach",
        ),
    ] {
        assert_eq!(super::profile_target(text).unwrap(), target, "{text}");
        let name = format!("{parent}{target}");
        assert_eq!(
            super::profile_under(parent, &name).as_deref(),
            Some(text),
            "{name}"
        );
    }
    assert_eq!(super::profile_under(parent, "users/me/profiles/x"), None);
}

/// The text of a plainly named resource such as an agent becomes a target and reads back as typed, and a name of another collection does not.
#[test]
fn a_named_resource_text_reads_back_as_typed() {
    let parent = "users/me";
    for (text, target) in [
        ("dev", "/agents/dev"),
        ("a/b", "/agents/a%2Fb"),
        ("", "/agents/"),
    ] {
        assert_eq!(
            super::named_target("agents", text).unwrap(),
            target,
            "{text}"
        );
        let name = format!("{parent}{target}");
        assert_eq!(
            super::named_under(parent, "agents", &name).as_deref(),
            Some(text)
        );
    }
    assert_eq!(
        super::named_under(parent, "agents", "users/me/engines/x"),
        None
    );
}

/// A resource name prints as the short harp-free reference a person types, and names that place nothing keep their text.
#[test]
fn test_a_resource_name_reads_as_its_short_reference() {
    // Owner ruling 2026-11-17 (U2): text prints the short, harp-free
    // reference a person types; json keeps the resource name.
    for (name, short) in [
        ("projects/able-baker/bundles/demo", "demo"),
        ("users/me/bundles/demo", "demo"),
        (
            "projects/able-baker/remotes/vendor/bundles/kit",
            "vendor/kit",
        ),
        (
            "projects/able-baker/companions/tl/bundles/loadout",
            "ctxloom+companion:tl",
        ),
        (
            "projects/able-baker/bundles/project/profiles/dev",
            "project#profiles/dev",
        ),
        (
            "projects/able-baker/remotes/vendor/bundles/kit/profiles/reach",
            "vendor/kit#profiles/reach",
        ),
        (
            "projects/able-baker/bundles/demo/fragments/style",
            "demo#fragments/style",
        ),
        (
            "projects/able-baker/bundles/demo/commands/review",
            "demo#commands/review",
        ),
        (
            "projects/able-baker/bundles/demo/mcpServers/tree-sitter",
            "demo#mcp/tree-sitter",
        ),
        ("projects/able-baker/bundles/demo/skills/s", "demo#skills/s"),
        // A reference that names no place keeps its text (OQ-16).
        ("https://example.com/x.git", "https://example.com/x.git"),
        ("dev", "dev"),
        (
            "projects/able-baker/engines/claude-code",
            "projects/able-baker/engines/claude-code",
        ),
    ] {
        assert_eq!(super::short_reference(name), short, "{name}");
    }
}

/// A skill reference becomes the resource name of that skill below its bundle.
#[test]
fn a_skill_reference_names_its_skill() {
    assert_eq!(
        super::reference_name("projects/p", "demo#skills/reviewer").as_deref(),
        Some("projects/p/bundles/demo/skills/reviewer")
    );
}

/// A full resource name of the right kind passes through whole as a target, since the names ctxloom prints are names a command takes back.
#[test]
fn test_a_full_name_of_the_right_kind_is_a_target_as_it_is() {
    let p = "projects/able-baker";
    for (built, name) in [
        (
            super::profile_target("projects/able-baker/bundles/project/profiles/captain"),
            "projects/able-baker/bundles/project/profiles/captain",
        ),
        (
            super::profile_target("projects/able-baker/remotes/v/bundles/kit/profiles/reach"),
            "projects/able-baker/remotes/v/bundles/kit/profiles/reach",
        ),
        (
            super::named_target("agents", "projects/able-baker/agents/developer"),
            "projects/able-baker/agents/developer",
        ),
        (
            super::named_target("engines", "projects/able-baker/engines/claude-code"),
            "projects/able-baker/engines/claude-code",
        ),
        (
            super::named_target("remotes", "projects/able-baker/remotes/personal"),
            "projects/able-baker/remotes/personal",
        ),
        (
            super::bundle_target("projects/able-baker/remotes/v/bundles/kit"),
            "projects/able-baker/remotes/v/bundles/kit",
        ),
        (
            super::reference_target("projects/able-baker/bundles/demo/fragments/style"),
            "projects/able-baker/bundles/demo/fragments/style",
        ),
    ] {
        assert_eq!(built.as_deref(), Ok(name));
        assert_eq!(super::join(p, name).as_deref(), Ok(name), "{name}");
    }
}

/// Short text is a target below its parent, including a remote's bundle whose remote happens to be called projects.
#[test]
fn test_short_text_is_a_target_below_its_parent_as_ever() {
    assert_eq!(super::profile_target("dev").as_deref(), Ok("/profiles/dev"));
    assert_eq!(
        super::named_target("agents", "dev").as_deref(),
        Ok("/agents/dev")
    );
    assert_eq!(super::bundle_target("demo").as_deref(), Ok("/bundles/demo"));
    // A remote's bundle, whose remote is called `projects`, is short text.
    assert_eq!(
        super::bundle_target("projects/kit").as_deref(),
        Ok("/remotes/projects/bundles/kit")
    );
    assert_eq!(
        super::join("users/me", "/agents/dev").as_deref(),
        Ok("users/me/agents/dev")
    );
    assert_eq!(super::join("projects/p", "").as_deref(), Ok("projects/p"));
}

/// A full name of another kind is refused as a wrong-kind error naming what was expected and found.
#[test]
fn test_a_full_name_of_another_kind_is_refused_as_that_kind() {
    let agent = "projects/able-baker/agents/developer";
    assert_eq!(
        super::profile_target(agent),
        Err(NameRefused::WrongKind {
            name: agent.to_string(),
            expected: "profile",
            found: "agent",
        })
    );
    let profile = "projects/able-baker/bundles/project/profiles/captain";
    assert_eq!(
        super::named_target("agents", profile),
        Err(NameRefused::WrongKind {
            name: profile.to_string(),
            expected: "agent",
            found: "profile",
        })
    );
    assert_eq!(
        super::bundle_target(profile),
        Err(NameRefused::WrongKind {
            name: profile.to_string(),
            expected: "bundle",
            found: "profile",
        })
    );
}

/// A name that fits no resource shape is refused as malformed.
#[test]
fn test_a_full_name_of_no_shape_is_refused_as_malformed() {
    for name in [
        "projects/able-baker/agents",
        "projects/able-baker/agents/a/b",
        "projects/able-baker/widgets/x",
        "projects/able-baker/bundles/demo/fragments",
        "users/me/nothing/here",
    ] {
        assert_eq!(
            super::named_target("agents", name),
            Err(NameRefused::Malformed {
                name: name.to_string()
            }),
            "{name}"
        );
    }
}

/// A name in another project is refused naming both that project and the acting one.
#[test]
fn test_a_name_in_another_project_is_refused_naming_both() {
    assert_eq!(
        super::join("projects/able-baker", "projects/calm-otter/agents/dev"),
        Err(NameRefused::ForeignProject {
            name: "projects/calm-otter/agents/dev".to_string(),
            project: "projects/calm-otter".to_string(),
            acting: "projects/able-baker".to_string(),
        })
    );
    assert_eq!(
        super::join("users/me", "projects/calm-otter/agents/dev")
            .unwrap_err()
            .code(),
        "library-api-name-foreign-project"
    );
}

/// A run's agent and profile are accepted as short text or full names and converted to what a person types, with empty staying empty and bad names refused.
#[test]
fn test_a_run_names_its_agent_and_profile_as_a_person_types_them() {
    let p = "projects/able-baker";
    assert_eq!(
        super::agent_text(p, "developer").as_deref(),
        Ok("developer")
    );
    assert_eq!(
        super::agent_text(p, "projects/able-baker/agents/developer").as_deref(),
        Ok("developer")
    );
    assert_eq!(super::profile_text(p, "captain").as_deref(), Ok("captain"));
    assert_eq!(
        super::profile_text(p, "projects/able-baker/bundles/project/profiles/captain").as_deref(),
        Ok("project#profiles/captain")
    );
    assert_eq!(
        super::profile_text(
            p,
            "projects/able-baker/remotes/v/bundles/kit/profiles/reach"
        )
        .as_deref(),
        Ok("v/kit#profiles/reach")
    );
    // Empty (none asked) stays empty.
    assert_eq!(super::agent_text(p, "").as_deref(), Ok(""));
    assert!(matches!(
        super::agent_text(p, "projects/calm-otter/agents/developer"),
        Err(NameRefused::ForeignProject { .. })
    ));
    assert!(matches!(
        super::agent_text(p, "projects/able-baker/engines/x"),
        Err(NameRefused::WrongKind { .. })
    ));
    assert!(matches!(
        super::profile_text(p, "projects/able-baker/agents/x"),
        Err(NameRefused::WrongKind { .. })
    ));
}

/// A remote is accepted as its resource name or as typed, and the plain name goes to the use case either way.
#[test]
fn a_remote_is_its_name_from_a_resource_name_or_as_typed() {
    assert_eq!(
        super::remote_text("projects/calm-otter/remotes/origin"),
        "origin"
    );
    assert_eq!(super::remote_text("users/me/remotes/origin"), "origin");
    assert_eq!(super::remote_text("origin"), "origin");
    assert_eq!(super::remote_text(""), "");
}

/// A resource name's parent is its first two segments, or the whole name when it has no more.
#[test]
fn a_names_parent_is_its_first_two_segments() {
    assert_eq!(
        super::parent_of("projects/calm-otter/bundles/demo"),
        "projects/calm-otter"
    );
    assert_eq!(super::parent_of("users/me"), "users/me");
}
