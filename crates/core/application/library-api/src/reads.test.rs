use client_args::Flags;
use library_application::fakes::{Setup, ENVELOPE};

use super::{get_bundle, get_loadout, get_mcp_server, list_agents, list_profiles, list_skills};

const PARENT: &str = "projects/calm-otter";

const DEMO: &[(&str, &str)] = &[
    ENVELOPE,
    (
        "skills/reviewer/SKILL.md",
        "---\nname: reviewer\ndescription: Reviews code\n---\nSKILL-BODY\n",
    ),
    (
        "skills/zz-dir/SKILL.md",
        "---\nname: renamed\ndescription: Renamed\n---\nBODY\n",
    ),
    (
        "skills/reviewer/.meta.yaml",
        "tags: [\"ctxloom:link_id=pair\"]\n",
    ),
];

const PROJECT: &[(&str, &str)] = &[
    ENVELOPE,
    ("profiles/dev.yaml", "description: dev\nbundles: [demo]\n"),
];

const SERVED: &[(&str, &str)] = &[
    ENVELOPE,
    ("mcp/tree-sitter.yaml", "command: ts\nargs: [--stdio]\n"),
];

const AGENTS: &str = "schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n    profiles: [dev]\ndefault_agent: dev\n";

fn library(layers: &[&str]) -> library_application::Library {
    Setup {
        bundles: &[("demo", DEMO), ("project", PROJECT), ("served", SERVED)],
        layers,
        ..Setup::default()
    }
    .library()
}

/// Agents are answered as resources under the parent, each with its engine resource and whether it is the default.
#[test]
fn the_agents_are_answered_under_the_parent_the_default_marked() {
    let listed = list_agents(
        &library(&[AGENTS]),
        &Flags::default(),
        PARENT,
        &Default::default(),
    )
    .result
    .unwrap();
    assert_eq!(listed.agents.len(), 1);
    let dev = &listed.agents[0];
    assert_eq!(dev.name, "projects/calm-otter/agents/dev");
    assert_eq!(dev.engine, "projects/calm-otter/engines/claude-code");
    assert_eq!(dev.default, Some(true));
}

/// With no agents configured the listing is empty, not an error.
#[test]
fn no_agent_is_an_empty_listing() {
    let listed = list_agents(
        &library(&["schema_version: 9\n"]),
        &Flags::default(),
        PARENT,
        &Default::default(),
    )
    .result
    .unwrap();
    assert!(listed.agents.is_empty());
}

/// Profiles are answered below the bundle that ships them.
#[test]
fn the_profiles_are_answered_below_the_bundle_that_ships_them() {
    let listed = list_profiles(
        &library(&[AGENTS]),
        &Flags::default(),
        PARENT,
        &Default::default(),
    )
    .result
    .unwrap();
    let names: Vec<&str> = listed.profiles.iter().map(|p| p.name.as_str()).collect();
    assert!(
        names.contains(&"projects/calm-otter/bundles/project/profiles/dev"),
        "{names:?}"
    );
}

/// Skills are answered below their bundle with their tags and both their id and frontmatter display name.
#[test]
fn the_skills_are_answered_with_their_tags_below_their_bundle() {
    let listed = list_skills(
        &library(&[AGENTS]),
        &Flags::default(),
        PARENT,
        &Default::default(),
    )
    .result
    .unwrap();
    assert_eq!(listed.skills.len(), 2, "{listed:?}");
    let reviewer = &listed.skills[0];
    // Owner ruling 2026-11-17: its frontmatter name beside its id.
    assert_eq!(reviewer.display_name, "reviewer");
    assert_eq!(
        listed.skills[1].name,
        "projects/calm-otter/bundles/demo/skills/zz-dir"
    );
    assert_eq!(listed.skills[1].display_name, "renamed");
    assert_eq!(
        reviewer.name,
        "projects/calm-otter/bundles/demo/skills/reviewer"
    );
    assert!(
        reviewer.tags.iter().any(|t| t == "ctxloom:link_id=pair"),
        "{reviewer:?}"
    );
}

/// An MCP server is answered by its name; a bundle with a single server answers it whatever id is asked, and a bundle without one is a missing view.
#[test]
fn a_bundles_server_is_answered_by_its_own_name() {
    let lib = library(&["schema_version: 9\n"]);
    let ask = |name: &str| {
        let request = daemon_proto::v1::GetMcpServerRequest {
            name: format!("{PARENT}{}", crate::names::reference_target(name).unwrap()),
            ..Default::default()
        };
        get_mcp_server(&lib, &Flags::default(), PARENT, &request).result
    };
    let server = ask("served#mcp/tree-sitter").unwrap();
    assert_eq!(
        server.name,
        "projects/calm-otter/bundles/served/mcpServers/tree-sitter"
    );
    assert_eq!(server.command, "ts");
    assert_eq!(server.args, ["--stdio"]);
    // A bundle of one server answers it whatever the ID (Go's view).
    assert_eq!(ask("served#mcp/other").unwrap().command, "ts");
    assert!(matches!(
        ask("demo#mcp/none"),
        Err(library_application::AppError::ViewMissing { .. })
    ));
}

/// Asking for an item path as a content view of a bundle is refused as the view refuses it.
#[test]
fn a_bundle_views_item_path_is_refused_as_the_view_refuses_it() {
    let lib = library(&["schema_version: 9\n"]);
    let request = daemon_proto::v1::GetBundleRequest {
        name: format!(
            "{PARENT}{}",
            crate::names::reference_target("demo#fragments").unwrap()
        ),
        view: daemon_proto::v1::bundle::View::Content as i32,
        ..Default::default()
    };
    let read = get_bundle(&lib, &Flags::default(), PARENT, &request).result;
    assert!(
        matches!(read, Err(library_application::AppError::ViewPath { .. })),
        "{read:?}"
    );
}

/// The loadout is ctxloom's own, answered under the parent with its run bundle's version, tags, author and session-endpoint MCP server.
#[test]
fn the_loadout_is_ctxloom_s_own_answered_under_the_parent() {
    let read = get_loadout(
        &library(&[AGENTS]),
        &Flags::default(),
        PARENT,
        &Default::default(),
    );
    assert!(read.notices.is_empty());
    let loadout = read.result.unwrap();
    assert_eq!(loadout.name, "projects/calm-otter/loadout");
    let run = loadout.run.expect("its run: bundle");
    assert_eq!(run.version, "1.0.0");
    assert_eq!(run.tags, ["core", "mcp", "isolation"]);
    assert_eq!(run.author, "ctxloom");
    assert_eq!(
        run.mcp_servers,
        [daemon_proto::v1::LoadoutMcpServer {
            id: "ctxloom".into(),
            served_by: "session-endpoint".into(),
        }]
    );
}

/// Outside a project the loadout is answered under the home's parent.
#[test]
fn outside_a_project_the_loadout_is_the_home_s() {
    let loadout = get_loadout(
        &library(&[]),
        &Flags::default(),
        "users/me",
        &Default::default(),
    )
    .result
    .unwrap();
    assert_eq!(loadout.name, "users/me/loadout");
}

fn keys(document: &Option<daemon_proto::google::protobuf::Value>) -> Vec<String> {
    use daemon_proto::google::protobuf::value::Kind;
    match document.as_ref().and_then(|d| d.kind.as_ref()) {
        Some(Kind::StructValue(fields)) => fields.fields.keys().cloned().collect(),
        other => panic!("an object, not {other:?}"),
    }
}

/// The effective config is answered whole or as one named section under the parent.
#[test]
fn the_config_is_answered_whole_or_one_section_under_the_parent() {
    use daemon_proto::v1::{config::View, GetConfigRequest};
    let lib = library(&["schema_version: 9\neditor:\n  command: vim\n"]);
    let ask = |section: &str| {
        let request = GetConfigRequest {
            view: View::Effective as i32,
            section: section.to_string(),
            ..Default::default()
        };
        super::get_config(&lib, &Flags::default(), PARENT, &request)
            .result
            .unwrap()
    };
    let editor = ask("editor");
    assert_eq!(editor.name, "projects/calm-otter/config");
    assert_eq!(keys(&editor.document), ["command"]);
    let whole = keys(&ask("").document);
    assert!(whole.contains(&"schema_version".to_string()), "{whole:?}");
}

/// Only the set view asks for what the layers explicitly set; the effective and unspecified views do not.
#[test]
fn only_the_set_view_asks_for_what_the_layers_set() {
    use daemon_proto::v1::{config::View, GetConfigRequest};
    let asked = |view: View| {
        super::only_set(&GetConfigRequest {
            view: view as i32,
            ..Default::default()
        })
    };
    assert!(asked(View::Set));
    assert!(!asked(View::Effective));
    assert!(!asked(View::Unspecified));
}

/// A read carries the request's degraded, no-companions and config-set flags, and a library notice becomes a wire notice with a code and its text.
#[test]
fn a_read_s_flags_and_notices_are_carried_as_the_request_and_answer_say_them() {
    let flags = Flags {
        degraded: true,
        no_companions: true,
        config_set: vec!["a=b".to_string()],
        ..Flags::default()
    };
    let globals = super::globals_of(&flags);
    assert!(globals.degraded);
    assert!(globals.no_companions);
    assert_eq!(globals.config_set, ["a=b"]);
    let notice = super::notice_of(&library_application::Notice::Finding {
        text: "TEXT".to_string(),
        remedy: "REMEDY".to_string(),
    });
    assert!(!notice.code.is_empty());
    assert!(notice.text.contains("TEXT"), "{notice:?}");
}

fn notice(code: &str, reference: &str) -> daemon_proto::v1::Notice {
    daemon_proto::v1::Notice {
        code: code.to_string(),
        args: vec![daemon_proto::v1::NeedArg {
            name: "reference".to_string(),
            value: reference.to_string(),
        }],
        ..daemon_proto::v1::Notice::default()
    }
}

/// Any command other than doctor says stale distilled forms as one count line instead of one notice each, leaving other notices as they were.
#[test]
fn test_stale_distilled_notices_are_said_as_one_count_line() {
    use coded_diagnostic::Diagnostic;
    let stale = "library-application-stale-distilled";
    let other = "library-application-mcp-server-shadowed";
    let said = super::said_all(&[
        notice(stale, "demo#fragments/a"),
        notice(other, "x"),
        notice(stale, "demo#fragments/b"),
        notice(stale, "demo#commands/c"),
    ]);
    let codes: Vec<&str> = said.iter().map(|n| n.code()).collect();
    assert_eq!(
        codes,
        [other, "library-application-stale-distilled-count"],
        "the other notice is said as it was; the three stale ones are one count"
    );
    let count = said[1].args();
    assert!(
        format!("{count:?}").contains('3'),
        "the count says how many: {count:?}"
    );
}

/// When no stale-distilled notice is present no count line is added.
#[test]
fn test_no_stale_notice_says_no_count_line() {
    use coded_diagnostic::Diagnostic;
    let said = super::said_all(&[notice("library-application-mcp-server-shadowed", "x")]);
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].code(), "library-application-mcp-server-shadowed");
}

/// Only a session's own MCP server asks as a launched session, so its context_assemble leaves out the companions' fragments again, while a CLI assemble is the whole context.
#[test]
fn only_a_sessions_mcp_server_asks_as_a_launched_session() {
    use daemon_proto::v1;
    let asked = |kind: Option<v1::client::Kind>| v1::AssembleContextRequest {
        caller: Some(v1::Caller {
            client: kind.map(|kind| v1::Client {
                kind: kind as i32,
                ..v1::Client::default()
            }),
            ..v1::Caller::default()
        }),
        ..v1::AssembleContextRequest::default()
    };
    assert!(super::held_launch(&asked(Some(v1::client::Kind::Mcp))));
    assert!(!super::held_launch(&asked(Some(v1::client::Kind::Cli))));
    assert!(!super::held_launch(&asked(None)));
    assert!(!super::held_launch(&v1::AssembleContextRequest::default()));
}
