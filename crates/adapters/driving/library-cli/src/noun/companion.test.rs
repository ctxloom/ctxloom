//! `companion`'s tests, beside its verbs.

mod read {
    use crate::tests::*;

    /// `companion list` answers `ListCompanionsResponse` with each companion's name, program, whether it resolves and its state, and the bare noun lists the same.
    #[test]
    fn test_companion_list() {
        let companions = json_of(&["companion", "list"]);
        assert_eq!(
            companions,
            serde_json::json!({"companions": [{
                "name": "projects/calm-otter/companions/acme",
                "bin": "ctxloom-companion-acme",
                "resolves": true,
                "state": "STATE_ENABLED",
            }]})
        );
        assert_eq!(json_of(&["companion"]), companions);
        assert!(text_of(&["companion"]).contains("found"));
        let none = go(&["companion", "list"], JSON, &["schema_version: 9\n"]);
        assert_eq!(none.json(), serde_json::json!({"companions": []}));
    }
}

mod write {
    use crate::tests::write_verbs::*;
    use crate::tests::{How, TEXT};

    /// Companion add, disable, enable and remove each say what changed (or that nothing did), a removal previews until `--yes`, and json answers the companion as the write leaves it with `applied`.
    #[test]
    fn test_companion_verbs() {
        let (library, mem) = world();
        mem.set_companion_loadout("acme", "run:\n  version: 1.0.0\n");
        assert_eq!(
            text(&library, &["companion", "add", "acme"]),
            "Registered companion 'acme' (its program ctxloom-companion-acme answers)\n"
        );
        assert_eq!(
            text(&library, &["companion", "add", "acme"]),
            "Companion 'acme' is already registered (ctxloom-companion-acme)\n"
        );
        assert!(refused_code(&library, &["companion", "add", "a/b"], TEXT).contains("companion"));
        assert_eq!(
            text(&library, &["companion", "remove", "acme"]),
            "Would remove companion \"acme\".\n\nNothing was removed. Re-run with --yes to apply:\n  ctxloom companion remove acme --yes\n"
        );
        // OD-40: a removal's preview is `DeleteCompanionResponse`, `applied`
        // false and the command that applies.
        assert_eq!(
            json(&library, &["companion", "remove", "acme"]),
            serde_json::json!({
                "companion": {"name": "projects/calm-otter/companions/acme"},
                "applied": false,
                "apply_command": "ctxloom companion remove acme --yes",
                "needs": [crate::tests::confirm_need("companion \"acme\"")],
            })
        );
        // Disable and enable answer a write's response (owner 2026-11-18,
        // night): the companion as the write leaves it, applied when its
        // state changed.
        assert_eq!(
            text(&library, &["companion", "disable", "acme"]),
            "Companion 'acme' is disabled\n"
        );
        assert_eq!(
            text(&library, &["companion", "disable", "acme"]),
            "Companion 'acme' is already disabled\n"
        );
        assert_eq!(
            json(&library, &["companion", "enable", "acme"]),
            serde_json::json!({
                "companion": {
                    "name": "projects/calm-otter/companions/acme",
                    "bin": "ctxloom-companion-acme",
                    "state": "STATE_ENABLED",
                },
                "applied": true,
            })
        );
        assert_eq!(
            text(&library, &["companion", "rm", "acme", "--yes"]),
            "Removed companion 'acme'\n"
        );
        assert!(
            refused_code(&library, &["companion", "enable", "acme"], TEXT)
                .contains("companion-not-registered")
        );
        // An add is `CreateCompanionResponse`: the companion as registered (its
        // program answered the probe, so it resolves), applied when the
        // registration is new; the same again changes nothing.
        let added = serde_json::json!({
            "companion": {
                "name": "projects/calm-otter/companions/acme",
                "bin": "ctxloom-companion-acme",
                "resolves": true,
                "state": "STATE_ENABLED",
            },
            "applied": true,
        });
        let add = ["companion", "add", "acme"];
        assert_eq!(json(&library, &add), added);
        let mut again = added.clone();
        again["applied"] = serde_json::json!(false);
        assert_eq!(json(&library, &add), again);
        assert_eq!(
            json(&library, &["companion", "rm", "acme", "--yes"]),
            serde_json::json!({
                "companion": {"name": "projects/calm-otter/companions/acme"},
                "applied": true,
            })
        );
    }

    /// ctxloom's own loadout document, its structure and none of the
    /// owner's text (D24, D8).
    const LOADOUT: &str = "run:\n  version: 1.0.0\n  tags:\n    - core\n    - mcp\n    - isolation\n  author: ctxloom\n  mcp:\n    ctxloom:\n      served_by: session-endpoint\n";

    /// `loadout` prints the daemon's loadout as one yaml document whatever the output format, and refuses any other format by name.
    #[test]
    fn test_loadout_is_the_one_yaml_document() {
        let (library, _) = world();
        let said = text(&library, &["loadout"]);
        assert_eq!(said, LOADOUT);
        let off_a_terminal = run_on(
            &library,
            &["loadout"],
            How {
                explicit: None,
                ..TEXT
            },
        );
        assert_eq!(off_a_terminal.out, LOADOUT);
        let ran = run_on(
            &library,
            &["loadout", "--format", "yaml"],
            How {
                explicit: None,
                ..TEXT
            },
        );
        assert_eq!(ran.out, LOADOUT);
        let ran = run_on(
            &library,
            &["loadout", "--format", "toml"],
            How {
                explicit: None,
                ..TEXT
            },
        );
        assert!(ran.refused().contains("loadout-format"));
        // Off a terminal the format is json: the refusal is the document's
        // `error`, and nothing of the loadout is on standard output.
        assert!(ran.document()["value"].is_null(), "{}", ran.out);
        assert!(!ran.out.contains(LOADOUT));
    }
}

// Step 10a U2: each read's request carries the command's global flags.
mod asks {
    use crate::tests::{asked_once, degraded};
    use daemon_proto::v1;
    #[allow(unused_imports)]
    use daemon_proto::Carries as _;

    /// Companion and loadout reads carry the command's global flags.
    #[test]
    fn test_companion_reads_carry_the_globals() {
        let (_, list) = asked_once::<v1::ListCompanionsRequest>(&["companion", "list"]);
        assert_eq!(list.caller_globals().cloned(), degraded());
        let (_, loadout) = asked_once::<v1::GetLoadoutRequest>(&["loadout"]);
        assert_eq!(loadout.caller_globals().cloned(), degraded());
    }
}

// Step 10b U3: `companion add` asks the daemon's `CreateCompanion` with the
// name, once.
mod add_asked {
    use crate::tests::{asked_once, degraded};
    use daemon_proto::v1;
    #[allow(unused_imports)]
    use daemon_proto::Carries as _;

    /// `companion add` asks `CreateCompanion` once with the name.
    #[test]
    fn test_companion_add_asks_create_companion_with_its_name() {
        let (under, asked) =
            asked_once::<v1::CreateCompanionRequest>(&["companion", "add", "acme"]);
        assert_eq!(under, "");
        assert_eq!(asked.companion_id, "acme");
        assert!(!asked.validate_only);
        assert_eq!(asked.caller_globals().cloned(), degraded());
    }

    /// `companion enable` and `disable` ask the daemon once, by the companion's name, and apply rather than preview.
    #[test]
    fn test_companion_enable_and_disable_ask_the_daemon_by_name() {
        let (under, asked) =
            asked_once::<v1::EnableCompanionRequest>(&["companion", "enable", "acme"]);
        assert_eq!(under, "/companions/acme");
        assert!(!asked.validate_only);
        assert_eq!(asked.caller_globals().cloned(), degraded());
        let (under, asked) =
            asked_once::<v1::DisableCompanionRequest>(&["companion", "disable", "acme"]);
        assert_eq!(under, "/companions/acme");
        assert!(!asked.validate_only);
        assert_eq!(asked.caller_globals().cloned(), degraded());
    }
}
