//! Each served verb's `--format json` value is the proto3 JSON of the
//! `ctxloom.v2` message the daemon served, and its `type` names that message
//! (uncurious-flame, the library-cli slice).

use crate::tests::*;

/// The `type` of the document `line` prints under json.
fn type_of(line: &[&str]) -> String {
    let ran = go(line, JSON, BARE);
    assert!(ran.code() < 32, "{line:?}: a success, said {}", ran.err);
    ran.document()["type"]
        .as_str()
        .unwrap_or_else(|| panic!("{line:?}: a typed document: {}", ran.out))
        .to_string()
}

/// Each served read verb's JSON `type` names the `ctxloom.v2` message the daemon served.
#[test]
fn test_every_served_read_names_its_v2_message() {
    let reads: &[(&[&str], &str)] = &[
        (&["config", "show"], "GetConfigResponse"),
        (&["bundle", "list"], "ListBundlesResponse"),
        (&["bundle", "show", "demo"], "GetBundleResponse"),
        (
            &["bundle", "show", "demo#fragments/dist"],
            "GetFragmentResponse",
        ),
        (
            &["bundle", "show", "demo#commands/review"],
            "GetCommandResponse",
        ),
        (
            &["bundle", "show", "demo#skills/reviewer"],
            "GetSkillResponse",
        ),
        (
            &["bundle", "show", "demo#mcp/tree-sitter"],
            "GetMcpServerResponse",
        ),
        (
            &["bundle", "show", "project#profiles/dev"],
            "GetProfileResponse",
        ),
        (&["bundle", "fragment", "list"], "ListFragmentsResponse"),
        (
            &["bundle", "fragment", "show", "demo#fragments/golang"],
            "GetFragmentResponse",
        ),
        (
            &["bundle", "fragment", "premises"],
            "GetPremiseIndexResponse",
        ),
        (&["bundle", "command", "list"], "ListCommandsResponse"),
        (
            &["bundle", "command", "show", "demo#commands/review"],
            "GetCommandResponse",
        ),
        (&["bundle", "skill", "list"], "ListSkillsResponse"),
        (
            &["bundle", "skill", "show", "demo#skills/reviewer"],
            "GetSkillResponse",
        ),
        (&["profile", "list"], "ListProfilesResponse"),
        (&["profile", "show", "dev"], "GetProfileResponse"),
        (&["engine", "list"], "ListEnginesResponse"),
        (&["engine", "show", "claude-code"], "GetEngineResponse"),
        (&["bundle", "mcp-server", "list"], "ListMcpServersResponse"),
        (&["companion", "list"], "ListCompanionsResponse"),
        (&["search", "golang"], "SearchLibraryResponse"),
        (
            &["context", "assemble", "-p", "dev"],
            "AssembleContextResponse",
        ),
        (&["run", "--dry-run", "hello"], "CreateRunResponse"),
    ];
    for (line, message) in reads {
        assert_eq!(type_of(line), format!("ctxloom.v2.{message}"), "{line:?}");
    }
}

/// A served read's enum values print as the v2 prefixed names (such as `ORIGIN_PROJECT`).
#[test]
fn test_a_served_reads_enum_values_are_v2s_prefixed_names() {
    let list = json_of(&["bundle", "list"]);
    assert_eq!(list["bundles"][0]["origin"], "ORIGIN_PROJECT");
}
