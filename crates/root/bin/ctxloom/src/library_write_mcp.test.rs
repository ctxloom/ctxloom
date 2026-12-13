//! Go's acceptance scenarios for the mcp noun's write side (S2),
//! `tests/acceptance/features/cli/mcp.feature` at release/0.7 ca14d6046,
//! ported: each test names its scenario. Not here: `materialize` (S9), and
//! the listing of ctxloom's own server (its loadout text waits for the cut
//! list, D8/D24).
//!
//! `mcp server edit` answers in text only (Go's format debt): an explicit
//! `--format json` is refused before anything is written.

use super::library::{reports_as, Editor, Project};

const DEMO: &str = ".ctxloom/content/bundles/v2/demo";

/// Go's `the project already has the bundle "demo"` with the `mcp` section the
/// scenarios declare (`tools`: command echo, one argument, notes), as the
/// tree keeps it: one file (owner T27; Go kept the notes in a sidecar).
fn demo_with_tools(project: &Project, description: &str) {
    project.write(
        &format!("{DEMO}/bundle.yaml"),
        &format!("schema_version: 4\nversion: 1.0.0\ndescription: {description}\n"),
    );
    project.write(
        &format!("{DEMO}/mcp/tools.yaml"),
        "command: echo\nargs:\n  - KEEP-THIS-ARGUMENT\nnotes: KEEP-THESE-NOTES\n",
    );
}

/// mcp.feature: Scenario: Editing a bundle's MCP server writes the editor's
/// result back
#[test]
fn test_editing_a_bundles_mcp_server_writes_the_editors_result_back() {
    let project = Project::with_editor(Editor::Command);
    demo_with_tools(&project, "mcp edit fixture");
    let ran = project.run(&["bundle", "mcp-server", "edit", "demo#mcp/tools"]);
    ran.succeeds().contains("Updated MCP server");
    assert_eq!(
        ran.stdout,
        "Updated MCP server \"tools\" in bundle \"demo\"\n"
    );
    project
        .file_contains(&format!("{DEMO}/mcp/tools.yaml"), "EDITED-BY-TEST")
        .file_contains(&format!("{DEMO}/mcp/tools.yaml"), "KEEP-THIS-ARGUMENT")
        .file_contains(&format!("{DEMO}/mcp/tools.yaml"), "KEEP-THESE-NOTES");
}

/// mcp.feature: Scenario: Editing an MCP server that does not exist fails
/// instead of creating one
#[test]
fn test_editing_an_mcp_server_that_does_not_exist_fails_instead_of_creating_one() {
    let project = Project::with_editor(Editor::Command);
    project
        .run(&["bundle", "mcp-server", "edit", "demo#mcp/absent"])
        .fails()
        .contains("not found");
    demo_with_tools(&project, "x");
    let before = project.tree(DEMO);
    project
        .run(&["bundle", "mcp-server", "edit", "demo#mcp/absent"])
        .fails()
        .contains("MCP server not found: absent");
    assert_eq!(project.tree(DEMO), before);
}

/// cli/bundle_items.go runBundleMCPEdit (documented condition): an editor that
/// changes nothing says so; one that empties the file, or leaves what is not a
/// server, is refused and the server survives; json, asked for by name, is
/// `UpdateMcpServerResponse` (OD-40).
#[test]
fn test_an_mcp_edit_that_changes_nothing_or_breaks_the_server_leaves_it_alone() {
    let project = Project::initialized();
    demo_with_tools(&project, "x");
    let before = project.tree(DEMO);
    assert_eq!(
        project
            .run(&["bundle", "mcp-server", "edit", "demo#mcp/tools"])
            .stdout,
        "No changes made.\n"
    );
    assert_eq!(project.tree(DEMO), before);
    project
        .run(&[
            "bundle",
            "mcp-server",
            "edit",
            "demo#mcp/tools",
            "--format",
            "json",
        ])
        .succeeds()
        .contains("\"applied\": false");
    let empties = Project::with_editor(Editor::Empties);
    demo_with_tools(&empties, "x");
    let before = empties.tree(DEMO);
    empties
        .run(&["bundle", "mcp-server", "edit", "demo#mcp/tools"])
        .fails()
        .contains("aborted: the edited MCP config is empty; bundle \"demo\" was not changed");
    assert_eq!(empties.tree(DEMO), before);
    let marker = Project::with_editor(Editor::Marker);
    demo_with_tools(&marker, "x");
    let before = marker.tree(DEMO);
    marker
        .run(&["bundle", "mcp-server", "edit", "demo#mcp/tools"])
        .fails();
    assert_eq!(marker.tree(DEMO), before);
}

/// mcp.feature: Scenario: A name the bundle lacks is created as a remote
/// server
#[test]
fn test_a_name_the_bundle_lacks_is_created_as_a_remote_server() {
    let project = Project::initialized();
    demo_with_tools(&project, "mcp set fixture");
    let manifest = project.shown(&format!("{DEMO}/bundle.yaml"));
    let ran = project.run(&[
        "bundle",
        "mcp-server",
        "edit",
        "demo#mcp/search",
        "--url",
        "https://mcp.example.com/v1",
        "--notes",
        "Team search index",
        "--installation",
        "Ask core for a seat",
    ]);
    ran.succeeds();
    // OD-40: `UpdateMcpServerResponse`, made where the bundle lacked it.
    let doc = ran.json();
    assert_eq!(reports_as(&doc, "created"), "true");
    assert_eq!(reports_as(&doc, "applied"), "true");
    assert!(
        reports_as(&doc, "mcp_server.name").ends_with("/bundles/demo/mcpServers/search"),
        "{doc}"
    );
    assert_eq!(reports_as(&doc, "path"), manifest);
    // `--header` and `--tag` are dropped (owner ruling); the notes and
    // installation are in the server's one file (owner T27), so the server
    // is one write, one call (T29).
    assert_eq!(
        project.read(&format!("{DEMO}/mcp/search.yaml")).as_deref(),
        Some("url: https://mcp.example.com/v1\nnotes: Team search index\ninstallation: Ask core for a seat\n")
    );
    assert_eq!(project.read(&format!("{DEMO}/mcp/.search.meta.yaml")), None);
    project.file_contains(&format!("{DEMO}/mcp/tools.yaml"), "KEEP-THIS-ARGUMENT");
}

/// mcp.feature: Scenario: Updating an existing server replaces its arguments
/// and keeps what was not passed
#[test]
fn test_updating_an_existing_server_replaces_its_arguments_and_keeps_what_was_not_passed() {
    let project = Project::initialized();
    demo_with_tools(&project, "mcp set fixture");
    let ran = project.run(&[
        "bundle",
        "mcp-server",
        "edit",
        "demo#mcp/tools",
        "--command",
        "search-mcp",
        "--arg=--stdio",
        "--env",
        "LOG_LEVEL=debug",
    ]);
    ran.succeeds();
    assert_eq!(reports_as(&ran.json(), "applied"), "true");
    assert!(super::library::at(&ran.json(), "created").is_none());
    project
        .file_contains(&format!("{DEMO}/mcp/tools.yaml"), "command: search-mcp")
        .file_contains(&format!("{DEMO}/mcp/tools.yaml"), "--stdio")
        .file_contains(&format!("{DEMO}/mcp/tools.yaml"), "LOG_LEVEL: debug")
        .file_lacks(&format!("{DEMO}/mcp/tools.yaml"), "KEEP-THIS-ARGUMENT")
        .file_contains(&format!("{DEMO}/mcp/tools.yaml"), "KEEP-THESE-NOTES");
    let text = project.run(&[
        "bundle",
        "mcp-server",
        "edit",
        "demo#mcp/tools",
        "--notes",
        "n",
        "--format",
        "text",
    ]);
    assert_eq!(text.stdout, "Set MCP server \"tools\" in bundle \"demo\"\n");
}

/// mcp.feature: Scenario: Clearing the old target in the same call moves a
/// server to a remote endpoint
#[test]
fn test_clearing_the_old_target_in_the_same_call_moves_a_server_to_a_remote_endpoint() {
    let project = Project::initialized();
    demo_with_tools(&project, "mcp set fixture");
    project
        .run(&[
            "bundle",
            "mcp-server",
            "edit",
            "demo#mcp/tools",
            "--command=",
            "--arg=",
            "--url",
            "https://mcp.example.com/v1",
        ])
        .succeeds();
    assert_eq!(
        project.read(&format!("{DEMO}/mcp/tools.yaml")).as_deref(),
        Some("url: https://mcp.example.com/v1\nnotes: KEEP-THESE-NOTES\n"),
        "the notes, in the server's one file, are not passed and stay"
    );
}

/// mcp.feature: Scenario: A set that would leave two targets is refused and
/// saves nothing
#[test]
fn test_a_set_that_would_leave_two_targets_is_refused_and_saves_nothing() {
    let project = Project::initialized();
    demo_with_tools(&project, "mcp set fixture");
    let before = project.tree(DEMO);
    project
        .run(&[
            "bundle",
            "mcp-server",
            "edit",
            "demo#mcp/tools",
            "--url",
            "https://mcp.example.com/v1",
        ])
        .fails()
        .contains("more than one of command (with args), url and served_by is set");
    project
        .file_lacks(&format!("{DEMO}/mcp/tools.yaml"), "mcp.example.com")
        .file_contains(&format!("{DEMO}/mcp/tools.yaml"), "command: echo");
    assert_eq!(project.tree(DEMO), before);
    project
        .run(&[
            "bundle",
            "mcp-server",
            "edit",
            "nodemo#mcp/tools",
            "--command",
            "x",
        ])
        .fails()
        .contains("bundle not found: nodemo");
}

/// mcp.feature: Scenario Outline: The bare noun lists the servers a project
/// registers
#[test]
fn test_the_bare_noun_lists_what_mcp_server_list_lists() {
    let project = Project::initialized().on_gos_catalog();
    project.bundle("demo");
    project
        .run(&["bundle", "edit", "demo", "--add-mcp-server", "tree-sitter"])
        .succeeds();
    let bare = project.run(&["bundle", "mcp-server", "--format", "json"]);
    let listed = project.run(&["bundle", "mcp-server", "list", "--format", "json"]);
    assert_eq!(bare.succeeds().stdout, listed.succeeds().stdout);
    for format in ["json", "text"] {
        let bare = project.run(&["bundle", "mcp-server", "--format", format]);
        let listed = project.run(&["bundle", "mcp-server", "list", "--format", format]);
        assert_eq!(bare.succeeds().stdout, listed.succeeds().stdout, "{format}");
    }
}

/// R-secrets-warn-only: a literal that looks like a secret in a server's env is written as the
/// user gave it, the command succeeds (exit 0), and the output says so, naming the server's own file
/// and pointing at a reference.
#[test]
fn test_a_secret_looking_literal_in_an_env_is_written_as_given_and_said_with_exit_0() {
    let project = Project::initialized();
    demo_with_tools(&project, "mcp set fixture");
    // Put together here, so no scanner reads a token in the source.
    let token = ["sk-ant", "oat01", "Zx9Qw3Lm7Rt2Vb5Nc8Hd1Kf4Gj6"].join("-"); // gitleaks:allow
    let ran = project.run(&[
        "bundle",
        "mcp-server",
        "edit",
        "demo#mcp/tools",
        "--env",
        &format!("API_KEY={token}"),
    ]);
    ran.succeeds()
        .contains("env.API_KEY")
        .contains("mcp/tools.yaml")
        .contains("literal that looks like a secret")
        .contains("${env:NAME}");
    assert!(!ran.stdout.contains(&token) && !ran.stderr.contains(&token));
    project.file_contains(&format!("{DEMO}/mcp/tools.yaml"), &token);
}
