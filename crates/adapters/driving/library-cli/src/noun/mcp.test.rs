//! `mcp`'s tests, beside its verbs.

mod read {
    use crate::tests::*;

    /// `mcp-server list` and `show` answer `ListMcpServersResponse` with each server below its bundle, `show` taking a name or a reference, and the bare noun lists.
    #[test]
    fn test_mcp_server_list_and_show_and_the_bare_noun_lists() {
        // OD-40: `ListMcpServersResponse`, each server below its bundle; a
        // show is the list filtered by the ID (design §3.5).
        let servers = json_of(&["bundle", "mcp-server", "list"]);
        assert_eq!(
            servers["mcp_servers"][0]["name"],
            "projects/calm-otter/bundles/demo/mcpServers/tree-sitter"
        );
        assert_eq!(servers["mcp_servers"][0]["command"], "tree-sitter");
        assert_eq!(json_of(&["bundle", "mcp-server"]), servers);
        let shown = json_of(&["bundle", "mcp-server", "show", "tree-sitter"]);
        assert_eq!(
            shown["mcp_servers"][0]["name"],
            "projects/calm-otter/bundles/demo/mcpServers/tree-sitter"
        );
        assert_eq!(shown["mcp_servers"][0]["args"][0], "--stdio");
        assert!(shown.get("found").is_none());
        assert!(text_of(&["bundle", "mcp-server", "show", "tree-sitter"])
            .starts_with("MCP Server: tree-sitter\n"));
        // Every item is shown by its reference, as `edit` takes it: the
        // server's name after `#mcp/` is the ID the listing is filtered by.
        assert_eq!(
            json_of(&["bundle", "mcp-server", "show", "demo#mcp/tree-sitter"]),
            shown
        );
        // A bare `mcp-server` lists, as every bare noun does.
        assert_eq!(json_of(&["bundle", "mcp-server"]), servers);
    }
}

mod write {
    use crate::tests::write_verbs::*;
    use crate::tests::TEXT;

    /// `mcp-server edit` with flags sets the server's command, args, env, notes and installation (or url, clearing the rest), and json says whether the server was created.
    #[test]
    fn test_mcp_set_edit_and_the_bare_noun() {
        let (library, mem) = world();
        assert_eq!(
            text(
                &library,
                &[
                    "bundle",
                    "mcp-server",
                    "edit",
                    "demo#mcp/tools",
                    "--command",
                    "run",
                    "--arg",
                    "-x",
                    "--arg",
                    "y",
                    "--env",
                    "A=1",
                    "--env",
                    "B=2",
                    "--notes",
                    "n",
                    "--installation",
                    "i",
                ]
            ),
            "Set MCP server \"tools\" in bundle \"demo\"\n"
        );
        let file = mem.text("demo", "mcp/tools.yaml").unwrap();
        assert!(file.contains("command: run"), "{file}");
        assert!(file.contains("- -x") && file.contains("- y"), "{file}");
        assert!(
            file.contains("A: 1") && file.contains("B: \"2\"") || file.contains("B: 2"),
            "{file}"
        );
        let doc = json(
            &library,
            &[
                "bundle",
                "mcp-server",
                "edit",
                "demo#mcp/tools",
                "--command",
                "",
                "--arg",
                "",
                "--env",
                "",
                "--url",
                "https://x.example/v1",
            ],
        );
        // `UpdateMcpServerResponse`: the server set, not made (it was there).
        assert_eq!(
            doc["mcp_server"]["name"],
            "projects/calm-otter/bundles/demo/mcpServers/tools"
        );
        assert_eq!(doc["applied"], true);
        assert!(doc.get("created").is_none(), "{doc}");
        let made = json(
            &library,
            &[
                "bundle",
                "mcp-server",
                "edit",
                "demo#mcp/fresh",
                "--command",
                "f",
            ],
        );
        assert_eq!(made["created"], true, "{made}");
        let file = mem.text("demo", "mcp/tools.yaml").unwrap();
        assert!(
            file.contains("url: https://x.example/v1") && !file.contains("command"),
            "{file}"
        );
    }

    /// `mcp-server edit` refuses a malformed flag pair, says nothing changed when nothing did, and round-trips the file through the editor, answering `UpdateMcpServerResponse` when json is asked for.
    #[test]
    fn test_mcp_edit_round_trips_and_a_bad_pair_is_refused() {
        let (library, mem) = world();
        for flags in [
            &["--command", "run"][..],
            &["--command", "", "--url", "https://x.example/v1"],
        ] {
            let mut line = vec!["bundle", "mcp-server", "edit", "demo#mcp/tools"];
            line.extend(flags);
            let _ = text(&library, &line);
        }
        let bad = refused_code(
            &library,
            &[
                "bundle",
                "mcp-server",
                "edit",
                "demo#mcp/tools",
                "--env",
                "nope",
            ],
            TEXT,
        );
        assert!(bad.contains("flag-pair"), "{bad}");
        assert_eq!(
            text(
                &library,
                &["bundle", "mcp-server", "edit", "demo#mcp/tools"]
            ),
            "No changes made.\n"
        );
        mem.set_editor(|_, content| {
            Ok(content.replace("https://x.example/v1", "https://y.example/v1"))
        });
        assert_eq!(
            text(
                &library,
                &["bundle", "mcp-server", "edit", "demo#mcp/tools"]
            ),
            "Updated MCP server \"tools\" in bundle \"demo\"\n"
        );
        // Asked for by name, the edit answers `UpdateMcpServerResponse`.
        mem.set_editor(|_, content| Ok(content.to_string()));
        let ran = run_on(
            &library,
            &["bundle", "mcp-server", "edit", "demo#mcp/tools"],
            JSON_EXPLICIT,
        );
        let edited = ran.json();
        assert_eq!(edited["applied"], false);
        assert_eq!(
            edited["mcp_server"]["name"],
            "projects/calm-otter/bundles/demo/mcpServers/tools"
        );
    }
}

// Each view's mapping to its message, field by field (OD-40): what the
// binary's tests alone reached.
mod mapping {
    use library_application::McpListRow;
    use serde_json::json;

    const PARENT: &str = "projects/p";

    fn json_of<M: serde::Serialize>(message: &M) -> serde_json::Value {
        serde_json::to_value(message).unwrap()
    }

    /// A shown server is its whole resource: command, args, env, url, served-by, notes and installation, named under its bundle.
    #[test]
    fn test_a_shown_server_is_its_whole_resource() {
        let show = library_application::McpShow {
            name: "tree".to_string(),
            found: true,
            entries: vec![library_application::McpRow {
                name: "tree".to_string(),
                command: "tree-sitter".to_string(),
                args: vec!["--stdio".to_string()],
                env: [("K".to_string(), "v".to_string())].into(),
                url: "https://mcp.example".to_string(),
                served_by: "acme".to_string(),
                source: "demo".to_string(),
                notes: "a note".to_string(),
                installation: "npm i tree".to_string(),
            }],
        };
        assert_eq!(
            json_of(&library_api::resources::servers_shown(PARENT, &show)),
            json!({"mcp_servers": [{
                "name": "projects/p/bundles/demo/mcpServers/tree",
                "command": "tree-sitter",
                "args": ["--stdio"],
                "env": {"K": "v"},
                "url": "https://mcp.example",
                "served_by": "acme",
                "notes": "a note",
                "installation": "npm i tree",
            }]})
        );
    }

    /// A listed server is its row: command, args, url and served-by, named under its bundle.
    #[test]
    fn test_a_listed_server_is_its_row() {
        let list = library_application::McpList {
            servers: vec![McpListRow {
                name: "tree".to_string(),
                command: "tree-sitter".to_string(),
                args: vec!["--stdio".to_string()],
                url: "https://mcp.example".to_string(),
                served_by: "acme".to_string(),
                source: "demo".to_string(),
            }],
        };
        assert_eq!(
            json_of(&library_api::resources::servers_listed(PARENT, &list)),
            json!({"mcp_servers": [{
                "name": "projects/p/bundles/demo/mcpServers/tree",
                "command": "tree-sitter",
                "args": ["--stdio"],
                "url": "https://mcp.example",
                "served_by": "acme",
            }]})
        );
    }
}

// Step 10a U2: `show` is the listing of one ID, `list` of every one, each
// with the command's global flags.
mod asks {
    use crate::tests::{asked_once, degraded};
    use daemon_proto::v1;
    #[allow(unused_imports)]
    use daemon_proto::Carries as _;

    /// `show` asks the listing for one server id and `list` for none, each with the command's global flags.
    #[test]
    fn test_mcp_server_reads_ask_their_id_with_the_globals() {
        let (_, show) = asked_once::<v1::ListMcpServersRequest>(&[
            "bundle",
            "mcp-server",
            "show",
            "tree-sitter",
        ]);
        assert_eq!(show.mcp_server_id, "tree-sitter");
        assert_eq!(show.caller_globals().cloned(), degraded());
        let (_, list) = asked_once::<v1::ListMcpServersRequest>(&["bundle", "mcp-server", "list"]);
        assert_eq!(list.mcp_server_id, "");
        assert_eq!(list.caller_globals().cloned(), degraded());
    }

    /// Two bundles each carry a server named `tree-sitter`; the read of
    /// `<bundle>#mcp/tree-sitter` is addressed to that bundle, as the read's
    /// `parent`, so the daemon can tell the two apart. An empty parent would
    /// ask both at once.
    #[test]
    fn test_showing_a_bundles_server_asks_under_that_bundle() {
        let under_of = |reference: &str| {
            let (under, request) = asked_once::<v1::ListMcpServersRequest>(&[
                "bundle",
                "mcp-server",
                "show",
                reference,
            ]);
            assert_eq!(request.mcp_server_id, "tree-sitter");
            under
        };
        let demo = under_of("demo#mcp/tree-sitter");
        let other = under_of("other#mcp/tree-sitter");
        assert_eq!(demo, library_api::names::bundle_target("demo").unwrap());
        assert_eq!(other, library_api::names::bundle_target("other").unwrap());
        assert!(!demo.is_empty());
        assert_ne!(demo, other);
    }
}

// Step 10b U3: `mcp server set` asks `UpdateMcpServer` with the fields it
// was given named by its mask (empty, a clear), allowing a missing one;
// `mcp server edit` asks no mask, previewed first, then applied with the
// preview's etag.
mod writes_asked {
    use crate::tests::{asked, asked_once, degraded};
    use daemon_proto::v1;
    #[allow(unused_imports)]
    use daemon_proto::Carries as _;

    /// `mcp-server edit` with flags asks `UpdateMcpServer` with a mask naming only the fields given (an empty one is a clear), allowing a missing server.
    #[test]
    fn test_mcp_server_set_asks_its_given_fields_by_mask() {
        let (under, set) = asked_once::<v1::UpdateMcpServerRequest>(&[
            "bundle",
            "mcp-server",
            "edit",
            "demo#mcp/tools",
            "--command",
            "run",
            "--env",
            "A=1",
            "--url=",
            "--notes",
            "n",
        ]);
        assert_eq!(
            under,
            library_api::names::reference_target("demo#mcp/tools").unwrap()
        );
        assert_eq!(
            set.update_mask.unwrap().paths,
            ["command", "env", "url", "notes"]
        );
        let server = set.mcp_server.unwrap();
        assert_eq!(server.command, "run");
        assert_eq!(server.env.get("A").map(String::as_str), Some("1"));
        assert_eq!(server.url, "");
        assert!(set.allow_missing);
        assert!(!set.validate_only);
        assert_eq!(
            set.caller.as_ref().and_then(|c| c.globals.clone()),
            degraded()
        );
    }

    /// `mcp-server edit` with no flags previews first with no mask, offering to launch an editor.
    #[test]
    fn test_mcp_server_edit_previews_then_applies_with_no_mask() {
        let sent = asked::<v1::UpdateMcpServerRequest>(&[
            "bundle",
            "mcp-server",
            "edit",
            "demo#mcp/tools",
        ]);
        assert!(!sent.is_empty());
        let (_, preview) = &sent[0];
        assert!(preview.validate_only);
        assert!(preview.update_mask.is_none());
        assert!(preview.caller_presentable().is_some_and(|p| p.can_launch));
    }
}
