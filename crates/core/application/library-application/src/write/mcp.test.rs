//! `mcp.feature`'s write scenarios at the application port.

use std::collections::BTreeMap;
use std::sync::Arc;

use library::write::mcp::McpPatch;

use crate::fakes::{plain, Mem, Setup, CONFIG, ENVELOPE};
use crate::write::mcp::server_file;
use crate::write::views::McpEdited;
use crate::Library;

fn world() -> (Library, Arc<Mem>) {
    let (library, mem) = Setup {
        bundles: &[(
            "demo",
            &[
                ENVELOPE,
                (
                    "mcp/tools.yaml",
                    "command: echo\nargs:\n  - KEEP-THIS-ARGUMENT\nnotes: KEEP-THESE-NOTES\n",
                ),
            ],
        )],
        layers: &[CONFIG],
        ..Setup::default()
    }
    .fixture();
    mem.set_editor(|_, content| Ok(content.replace("command: echo", "command: EDITED-BY-TEST")));
    (library, mem)
}

fn err<T>(out: crate::Outcome<T>) -> String {
    format!("{:?}", out.result.err().expect("an error"))
}

fn patch() -> McpPatch {
    McpPatch::default()
}

/// mcp.feature: A name the bundle lacks is created as a remote server
#[test]
fn test_set_creates_a_server_the_bundle_lacks_as_its_one_file() {
    let (library, mem) = world();
    let done = library
        .mcp_set(
            &plain(),
            "demo#mcp/search",
            &McpPatch {
                url: Some("https://mcp.example.com/v1".to_string()),
                headers: Some(BTreeMap::from([("X-Team".to_string(), "core".to_string())])),
                tags: Some(vec!["search-index".to_string()]),
                notes: Some("Team search index".to_string()),
                installation: Some("Ask core for a seat".to_string()),
                ..patch()
            },
        )
        .result
        .unwrap();
    assert_eq!(
        (
            done.status.as_str(),
            done.bundle.as_str(),
            done.name.as_str(),
            done.path.as_str()
        ),
        (
            "created",
            "demo",
            "search",
            "/p/.ctxloom/content/bundles/v2/demo/bundle.yaml"
        )
    );
    // owner T27: what is said about it is in its one file, no sidecar.
    assert_eq!(
        mem.text("demo", "mcp/search.yaml").unwrap(),
        "url: https://mcp.example.com/v1\nheaders:\n  X-Team: core\ntags:\n  - search-index\nnotes: Team search index\ninstallation: Ask core for a seat\n"
    );
    assert_eq!(mem.text("demo", "mcp/.search.meta.yaml"), None);
    assert_eq!(
        mem.text("demo", "mcp/tools.yaml").unwrap(),
        "command: echo\nargs:\n  - KEEP-THIS-ARGUMENT\nnotes: KEEP-THESE-NOTES\n"
    );
}

/// mcp.feature: Updating an existing server replaces its arguments and keeps what was not passed
#[test]
fn test_set_updates_what_it_names_and_keeps_the_rest() {
    let (library, mem) = world();
    let done = library
        .mcp_set(
            &plain(),
            "demo#mcp/tools",
            &McpPatch {
                command: Some("search-mcp".to_string()),
                args: Some(vec!["--stdio".to_string()]),
                env: Some(BTreeMap::from([(
                    "LOG_LEVEL".to_string(),
                    "debug".to_string(),
                )])),
                ..patch()
            },
        )
        .result
        .unwrap();
    assert_eq!(done.status, "updated");
    assert_eq!(
        mem.text("demo", "mcp/tools.yaml").unwrap(),
        "command: search-mcp\nargs:\n  - --stdio\nenv:\n  LOG_LEVEL: debug\nnotes: KEEP-THESE-NOTES\n"
    );
}

/// mcp.feature: Clearing the old target in the same call moves a server to the session endpoint
#[test]
fn test_set_can_clear_the_old_target_and_name_the_new_one_together() {
    let (library, mem) = world();
    library
        .mcp_set(
            &plain(),
            "demo#mcp/tools",
            &McpPatch {
                command: Some(String::new()),
                args: Some(vec![]),
                served_by: Some("session-endpoint".to_string()),
                ..patch()
            },
        )
        .result
        .unwrap();
    assert_eq!(
        mem.text("demo", "mcp/tools.yaml").unwrap(),
        "served_by: session-endpoint\nnotes: KEEP-THESE-NOTES\n"
    );
}

/// mcp.feature: A set that would leave two targets is refused and saves nothing
#[test]
fn test_a_set_that_leaves_two_targets_or_none_is_refused_and_saves_nothing() {
    let (library, mem) = world();
    let two = McpPatch {
        url: Some("https://mcp.example.com/v1".to_string()),
        ..patch()
    };
    let said = err(library.mcp_set(&plain(), "demo#mcp/tools", &two));
    assert!(
        said.contains("McpInvalid") && said.contains("more than one of command"),
        "{said}"
    );
    let none = McpPatch {
        command: Some(String::new()),
        args: Some(vec![]),
        ..patch()
    };
    assert!(err(library.mcp_set(&plain(), "demo#mcp/tools", &none))
        .contains("none of command, url or served_by"));
    let bad_url = McpPatch {
        command: Some(String::new()),
        args: Some(vec![]),
        url: Some("ftp://x".to_string()),
        ..patch()
    };
    assert!(err(library.mcp_set(&plain(), "demo#mcp/tools", &bad_url))
        .contains("url scheme must be http or https"));
    assert_eq!(mem.writes(), 0);
}

/// `mcp set` refuses a reference that is not `<bundle>#mcp/<name>` and a bundle that does not exist, writing nothing.
#[test]
fn test_set_refuses_a_reference_that_is_not_one_and_a_bundle_nobody_has() {
    let (library, mem) = world();
    let p = McpPatch {
        notes: Some("n".to_string()),
        ..patch()
    };
    for bad in [
        "demo",
        "demo#fragments/x",
        "demo#mcp/",
        "demo#mcp/a/b",
        "#mcp/x",
        "demo#mcp/.x",
    ] {
        assert!(
            err(library.mcp_set(&plain(), bad, &p)).contains("McpReference"),
            "{bad}"
        );
    }
    assert!(err(library.mcp_set(&plain(), "nodemo#mcp/tools", &p)).contains("BundleNotFound"));
    assert_eq!(mem.writes(), 0);
}

/// An `mcp set` that restates what the server already has writes nothing and keeps its notes.
#[test]
fn test_set_with_a_patch_that_changes_nothing_writes_nothing() {
    let (library, mem) = world();
    let same = McpPatch {
        command: Some("echo".to_string()),
        notes: Some("KEEP-THESE-NOTES".to_string()),
        ..patch()
    };
    let done = library
        .mcp_set(&plain(), "demo#mcp/tools", &same)
        .result
        .unwrap();
    assert_eq!(done.status, "updated");
    assert_eq!(mem.writes(), 0);
}

/// mcp.feature: Editing a bundle's MCP server writes the editor's result back
#[test]
fn test_edit_writes_the_editors_result_back_and_keeps_the_rest() {
    let (library, mem) = world();
    let done = library.mcp_edit(&plain(), "demo#mcp/tools").result.unwrap();
    assert_eq!(
        done,
        McpEdited::Updated {
            name: "tools".to_string(),
            bundle: "demo".to_string()
        }
    );
    assert_eq!(
        mem.text("demo", "mcp/tools.yaml").unwrap(),
        "command: EDITED-BY-TEST\nargs:\n  - KEEP-THIS-ARGUMENT\nnotes: KEEP-THESE-NOTES\n"
    );
    assert_eq!(
        mem.edits(),
        [(
            "tools.yaml".to_string(),
            "command: echo\nargs:\n  - KEEP-THIS-ARGUMENT\nnotes: KEEP-THESE-NOTES\n".to_string()
        )]
    );
}

/// An `mcp edit` that changes nothing, empties the file or leaves an invalid server writes nothing.
#[test]
fn test_an_edit_that_changes_nothing_empties_or_breaks_the_server_writes_nothing() {
    let (library, mem) = world();
    mem.set_editor(|_, content| Ok(content.to_string()));
    assert_eq!(
        library.mcp_edit(&plain(), "demo#mcp/tools").result.unwrap(),
        McpEdited::Unchanged
    );
    mem.set_editor(|_, _| Ok(String::new()));
    assert!(err(library.mcp_edit(&plain(), "demo#mcp/tools")).contains("McpEditEmpty"));
    mem.set_editor(|_, content| Ok(format!("{content}not_a_key: 1\n")));
    assert!(err(library.mcp_edit(&plain(), "demo#mcp/tools")).contains("McpEditInvalid"));
    mem.set_editor(|_, _| Ok("url: https://x\ncommand: echo\n".to_string()));
    assert!(err(library.mcp_edit(&plain(), "demo#mcp/tools")).contains("McpInvalid"));
    assert_eq!(mem.writes(), 0);
}

/// mcp.feature: Editing an MCP server that does not exist fails instead of creating one
#[test]
fn test_edit_of_a_server_nobody_ships_fails_before_the_editor_runs() {
    let (library, mem) = world();
    assert!(err(library.mcp_edit(&plain(), "demo#mcp/absent")).contains("McpServerNotFound"));
    assert!(err(library.mcp_edit(&plain(), "nodemo#mcp/tools")).contains("BundleNotFound"));
    assert!(err(library.mcp_edit(&plain(), "demo")).contains("McpReference"));
    assert!(mem.edits().is_empty());
    assert_eq!(mem.writes(), 0);
}

/// OQ-6 (design §1.3): a server `mcp server set` creates is named by an ID;
/// one the bundle already ships is set by its name as it is.
#[test]
fn test_set_refuses_to_create_a_server_whose_name_is_no_id() {
    let (library, mem) = world();
    let p = McpPatch {
        url: Some("https://mcp.example.com".to_string()),
        ..patch()
    };
    for bad in [
        "Upper",
        "under_score",
        "dot.ted",
        "two words",
        "9lead",
        "trail-",
        "a-very-long-name-that-runs-past-sixty-three-characters-xxxxxxxxxx",
    ] {
        let got = err(library.mcp_set(&plain(), &format!("demo#mcp/{bad}"), &p));
        assert!(got.contains("BadId"), "{bad:?}: {got}");
    }
    assert_eq!(mem.writes(), 0);
}

/// An update that may not create (AIP-134 `allow_missing` false) of a name
/// the bundle lacks is refused McpNotFound, naming the reference, and saves
/// nothing; one of a server the bundle holds changes it as a set does.
#[test]
fn test_an_update_that_may_not_create_refuses_a_missing_server_and_saves_nothing() {
    let (library, _mem) = world();
    let url = || McpPatch {
        url: Some("https://mcp.example.com/v1".to_string()),
        ..patch()
    };
    let refused = library.mcp_update(&plain(), "demo#mcp/search", &url(), false);
    let refused = refused.result.expect_err("refused");
    assert!(
        matches!(&refused, crate::AppError::McpNotFound { name } if name == "demo#mcp/search"),
        "{refused:?}"
    );
    assert!(err(library.mcp_edit(&plain(), "demo#mcp/search")).contains("McpServerNotFound"));
    let updated = library
        .mcp_update(
            &plain(),
            "demo#mcp/tools",
            &McpPatch {
                notes: Some("changed".to_string()),
                ..patch()
            },
            false,
        )
        .result
        .unwrap();
    assert_eq!(updated.status, "updated");
}

/// A token-looking literal, put together here so no scanner sees one in the source.
fn token() -> String {
    ["sk-ant", "oat01", "Zx9Qw3Lm7Rt2Vb5Nc8Hd1Kf4Gj6"].join("-")
}

// The Captain's ruling on secrets: a literal that looks like a secret is said, never refused and
// never rewritten.

/// A literal that looks like a secret, set in an env or a header, is written as given and said in
/// a notice that names the field and points at a reference; one that does not look like one is not.
#[test]
fn test_a_secret_looking_literal_is_written_as_given_and_warned_of() {
    let (library, mem) = world();
    let out = library.mcp_set(
        &plain(),
        "demo#mcp/docs",
        &McpPatch {
            url: Some("https://docs.example/mcp".to_string()),
            env: Some(BTreeMap::from([
                ("API_KEY".to_string(), token()),
                ("LEVEL".to_string(), "debug".to_string()),
            ])),
            headers: Some(BTreeMap::from([(
                "Authorization".to_string(),
                format!("Bearer {}", token()),
            )])),
            ..patch()
        },
    );
    out.result.unwrap();
    let said: Vec<(String, String)> = out
        .notices
        .iter()
        .filter_map(|n| match n {
            crate::Notice::EnvSecretLiteral { path, file } => Some((path.clone(), file.clone())),
            _ => None,
        })
        .collect();
    let paths: Vec<&str> = said.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(paths, ["env.API_KEY", "headers.Authorization"]);
    // It names the file that holds the literal: the server's own.
    assert!(
        said.iter().all(|(_, file)| file.ends_with("mcp/docs.yaml")),
        "{said:?}"
    );
    let file = mem.text("demo", "mcp/docs.yaml").unwrap();
    assert!(file.contains(&token()), "written as given: {file}");
}

/// A reference in an env or a header, and a plain value, say nothing.
#[test]
fn test_a_reference_or_a_plain_value_is_not_warned_of() {
    let (library, _mem) = world();
    let out = library.mcp_set(
        &plain(),
        "demo#mcp/docs",
        &McpPatch {
            url: Some("https://docs.example/mcp".to_string()),
            env: Some(BTreeMap::from([(
                "API_KEY".to_string(),
                "${env:API_KEY}".to_string(),
            )])),
            headers: Some(BTreeMap::from([("X-Team".to_string(), "core".to_string())])),
            ..patch()
        },
    );
    out.result.unwrap();
    assert!(!out
        .notices
        .iter()
        .any(|n| matches!(n, crate::Notice::EnvSecretLiteral { .. })));
}

/// A `${secret:..}` reference, and a value that mixes a reference with text, are references: neither is a literal that looks like a secret.
#[test]
fn test_a_secret_reference_and_a_mixed_value_are_not_warned_of() {
    let (library, _mem) = world();
    let out = library.mcp_set(
        &plain(),
        "demo#mcp/docs",
        &McpPatch {
            url: Some("https://docs.example/mcp".to_string()),
            env: Some(BTreeMap::from([(
                "API_KEY".to_string(),
                "${secret:env.API_KEY}".to_string(),
            )])),
            headers: Some(BTreeMap::from([(
                "Authorization".to_string(),
                "Bearer ${env:API_TOKEN}".to_string(),
            )])),
            ..patch()
        },
    );
    out.result.unwrap();
    assert!(!out
        .notices
        .iter()
        .any(|n| matches!(n, crate::Notice::EnvSecretLiteral { .. })));
}

/// An `mcp edit` whose editor leaves a secret-looking literal in an env or a header writes it as given and says so, once, naming the server's file.
#[test]
fn test_an_edit_that_leaves_a_secret_looking_literal_is_warned_of() {
    let (library, mem) = world();
    let literal = token();
    let edited = format!("command: echo\nenv:\n  API_KEY: {literal}\n");
    mem.set_editor(move |_, _| Ok(edited.clone()));
    let out = library.mcp_edit(&plain(), "demo#mcp/tools");
    out.result.unwrap();
    let said: Vec<(String, String)> = out
        .notices
        .iter()
        .filter_map(|n| match n {
            crate::Notice::EnvSecretLiteral { path, file } => Some((path.clone(), file.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].0, "env.API_KEY");
    assert!(said[0].1.ends_with("mcp/tools.yaml"), "{said:?}");
    assert!(mem
        .text("demo", "mcp/tools.yaml")
        .unwrap()
        .contains(&literal));
}

/// The file a server lives in is `mcp/<name>.yaml` beside the bundle's manifest, with no leading `/` when the manifest has no directory.
#[test]
fn test_the_servers_file_is_beside_the_manifest_whatever_its_directory() {
    assert_eq!(server_file("demo/bundle.yaml", "x"), "demo/mcp/x.yaml");
    assert_eq!(server_file("a\\b\\bundle.yaml", "x"), "a\\b/mcp/x.yaml");
    assert_eq!(server_file("bundle.yaml", "x"), "mcp/x.yaml");
    assert_eq!(server_file("", "x"), "mcp/x.yaml");
}
