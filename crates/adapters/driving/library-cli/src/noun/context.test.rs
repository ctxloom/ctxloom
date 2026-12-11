//! `context`'s tests, beside its verbs.

mod read {
    use crate::tests::*;

    /// `context assemble` takes profiles, fragments and tags, names its profiles in the json, refuses a tag matching nothing, the bare noun assembles, and on-demand fragments end the text as a premise index.
    #[test]
    fn test_context_assemble_takes_profiles_fragments_and_tags() {
        let by_profile = json_under(&["context", "assemble", "-p", "dev"], "assembled_context");
        assert_eq!(
            by_profile["profiles"],
            serde_json::json!(["projects/calm-otter/bundles/project/profiles/dev"])
        );
        assert_eq!(
            json_under(
                &["context", "assemble", "--profile", "dev"],
                "assembled_context"
            ),
            by_profile
        );
        let by_fragment = json_under(
            &["context", "assemble", "-f", "demo#fragments/golang"],
            "assembled_context",
        );
        assert_eq!(by_fragment["context"], "GO-RULES");
        let several = json_under(
            &[
                "context",
                "assemble",
                "-f",
                "demo#fragments/golang,demo#fragments/testing",
            ],
            "assembled_context",
        );
        assert_eq!(several["fragments"].as_array().unwrap().len(), 2);
        let by_tag = go(
            &[
                "context",
                "assemble",
                "-f",
                "demo#fragments/golang",
                "-t",
                "nosuch",
            ],
            JSON,
            BARE,
        );
        assert_eq!(by_tag.refused(), "library-application-no-fragments:48");
        assert_eq!(json_under(&["context"], "assembled_context"), by_profile);
        // On demand (config.premised) the held-back `golang` is offered in the
        // premise index, which ends the context.
        let text = text_of(&["context", "assemble", "-p", "dev"]);
        assert!(text.contains("short form\n"), "{text}");
        assert!(
            text.ends_with("demo#fragments/golang: when editing Go code\n"),
            "{text}"
        );
    }

    /// `context assemble` json is the whole `AssembledContext`: the context, its token estimate and each fragment named with the form used, and a distilled form is used where it is fresh.
    #[test]
    fn test_context_assemble_json_is_the_assembled_context() {
        assert_eq!(
            json_under(
                &["context", "assemble", "-f", "demo#fragments/golang"],
                "assembled_context"
            ),
            serde_json::json!({
                "context": "GO-RULES",
                "tokens": 2,
                "fragments": [{
                    "fragment": "projects/calm-otter/bundles/demo/fragments/golang",
                    "form": "FORM_ORIGINAL",
                }],
            })
        );
        let distilled = json_under(
            &["context", "assemble", "-f", "demo#fragments/dist"],
            "assembled_context",
        );
        assert_eq!(
            distilled["fragments"],
            serde_json::json!([{
                "fragment": "projects/calm-otter/bundles/demo/fragments/dist",
                "form": "FORM_DISTILLED",
            }])
        );
        assert_eq!(distilled["context"], "short form");
    }

    /// A fragment asked for and not found keeps the text it was asked by, beside the one that loaded.
    #[test]
    fn test_a_missing_fragment_keeps_the_text_it_was_asked_by() {
        let partly = json_under(
            &[
                "context",
                "assemble",
                "-f",
                "demo#fragments/golang",
                "-f",
                "demo#fragments/nope",
            ],
            "assembled_context",
        );
        assert_eq!(
            partly["missing_fragments"],
            serde_json::json!(["ctxloom+local:demo#fragments/nope"])
        );
        assert_eq!(
            partly["fragments"][0]["fragment"],
            "projects/calm-otter/bundles/demo/fragments/golang"
        );
        assert!(partly.get("fragments_loaded").is_none(), "{partly}");
    }

    /// Context names root at the parent the daemon gives (`users/me` outside a project), and with no daemon there is no assembly.
    #[test]
    fn test_context_names_root_at_the_parent_the_daemon_gives() {
        let home = go_in(&["context", "assemble", "-p", "dev"], JSON, BARE, &Home);
        assert_eq!(
            home.json_under("assembled_context")["profiles"],
            serde_json::json!(["users/me/bundles/project/profiles/dev"])
        );
        // Step 10a U2: the assembly is the daemon's, text or json, so with
        // no daemon there is none.
        let text = go_in(
            &["context", "assemble", "-p", "dev"],
            TEXT,
            BARE,
            &Unreachable,
        );
        assert_eq!(text.refused(), "daemon-api-unreached:32");
    }
}

// Step 10a U2: the assembly's request carries the command's global flags.
mod asks {
    use crate::tests::{asked_once, degraded};
    use daemon_proto::v1;
    #[allow(unused_imports)]
    use daemon_proto::Carries as _;

    /// The assembly request carries the command's global flags.
    #[test]
    fn test_context_assemble_carries_the_globals() {
        let (_, request) = asked_once::<v1::AssembleContextRequest>(&["context", "assemble"]);
        assert_eq!(request.caller_globals().cloned(), degraded());
    }
}

// Owner ruling 2026-11-18 (night): the json of `context assemble` carries
// the assembly's notices (a stale distilled form's among them), and they
// are said as every read's are.
mod notices {
    use daemon_proto::v1;
    #[allow(unused_imports)]
    use daemon_proto::Carries as _;

    /// An assembly keeps its notices in its message and also says them, as every read's are said.
    #[test]
    fn test_an_assembly_keeps_its_notices_in_its_message_and_says_them() {
        let stale = v1::Notice {
            code: "library-application-stale-distilled".to_string(),
            text: "stale".to_string(),
            ..v1::Notice::default()
        };
        let (message, said) = super::super::at_rest(v1::AssembledContext {
            context: "ctx".to_string(),
            notices: vec![stale.clone()],
            ..v1::AssembledContext::default()
        });
        assert_eq!(message.notices, std::slice::from_ref(&stale));
        assert_eq!(said, [stale]);
    }
}

mod refresh {
    use crate::tests::{go_served, Asks, Project, BARE, TEXT};
    use daemon_proto::v1;
    #[allow(unused_imports)]
    use daemon_proto::Carries as _;

    /// `context refresh` asks the daemon to assemble with refresh set, says it did and shows no assembly, while `context assemble` never asks for a refresh.
    #[test]
    fn test_context_refresh_asks_the_daemon_to_observe_afresh() {
        let asks = Asks::answering(
            vec![Box::new(v1::AssembledContext {
                context: "THE-CONTEXT".to_string(),
                ..v1::AssembledContext::default()
            })],
            None,
        );
        let ran = go_served(&["context", "refresh"], TEXT, BARE, &Project, Some(&asks));
        let sent = asks.requests::<v1::AssembleContextRequest>();
        let [one] = &sent[..] else { panic!("{sent:?}") };
        assert!(one.refresh);
        assert!(ran.out.contains(super::super::REFRESHED), "{}", ran.out);
        assert!(!ran.out.contains("THE-CONTEXT"), "{}", ran.out);
        let plain = Asks::default();
        go_served(&["context", "assemble"], TEXT, BARE, &Project, Some(&plain));
        assert!(plain
            .requests::<v1::AssembleContextRequest>()
            .iter()
            .all(|request| !request.refresh));
    }
}
