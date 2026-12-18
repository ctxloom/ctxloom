//! `item`'s tests, beside its verbs.

mod read {
    use crate::tests::*;

    /// Fragment and command `list` (filterable by `--bundle`, a bare noun listing), `show` as text, and `premises` answer in their v2 messages, and an unknown bundle or a kind mismatch is refused.
    #[test]
    fn test_fragment_and_command_list_show_and_premises() {
        // OD-40: `ListFragmentsResponse`; an empty list is `{}`.
        let fragments = json_of(&["bundle", "fragment", "list"]);
        assert_eq!(fragments["fragments"].as_array().unwrap().len(), 4);
        assert_eq!(
            fragments["fragments"][0]["name"],
            "projects/calm-otter/bundles/demo/fragments/ctl"
        );
        assert_eq!(fragments["fragments"][0]["reference"], "demo#fragments/ctl");
        assert_eq!(json_of(&["bundle", "fragment"]), fragments);
        assert_eq!(
            json_of(&["bundle", "fragment", "list", "--bundle", "project"]),
            serde_json::json!({"fragments": []})
        );
        assert_eq!(
            go(
                &["bundle", "fragment", "list", "--bundle", "nosuch"],
                JSON,
                BARE
            )
            .refused(),
            "library-application-no-bundle-named:48"
        );
        assert!(text_of(&["bundle", "fragment", "list"]).starts_with("Fragments (4):\n"));
        let commands = json_of(&["bundle", "command", "list"]);
        assert_eq!(
            commands["commands"][0]["name"],
            "projects/calm-otter/bundles/demo/commands/review"
        );
        assert_eq!(commands["commands"][0]["reference"], "demo#commands/review");
        assert_eq!(json_of(&["bundle", "command"]), commands);
        assert_eq!(
            text_of(&["bundle", "fragment", "show", "demo#fragments/golang"]),
            "golang\n\nGO-RULES\n"
        );
        assert_eq!(
            text_of(&["bundle", "command", "show", "demo#commands/review"]),
            "review\n\nREVIEW-BODY\n"
        );
        assert_eq!(
            text_of(&["bundle", "fragment", "show", "demo#fragments/dist", "-d"]),
            "# (distilled version)\ndist\n\nshort form\n"
        );
        assert!(!go(
            &["bundle", "fragment", "show", "demo#commands/review"],
            TEXT,
            BARE
        )
        .refused()
        .is_empty());
        // The `PremiseIndex` singleton, each entry naming its fragment.
        let premises = json_under(&["bundle", "fragment", "premises"], "premise_index");
        assert_eq!(premises["name"], "projects/calm-otter/premiseIndex");
        assert_eq!(
            premises["fragments"][0]["fragment"],
            "projects/calm-otter/bundles/demo/fragments/golang"
        );
        assert_eq!(premises["fragments"][0]["premise"], "when editing Go code");
        assert!(text_of(&["bundle", "fragment", "premises"])
            .ends_with("- demo#fragments/golang: when editing Go code\n"));
    }

    /// `show` answers the item's resource with its body as json when json is asked for by name, and stays the body's text by default.
    #[test]
    fn test_an_item_show_answers_an_asked_for_json_and_a_default_text() {
        let asked = go(
            &["bundle", "fragment", "show", "demo#fragments/golang"],
            JSON,
            BARE,
        );
        let fragment = asked.json_under("fragment");
        assert_eq!(
            fragment["name"],
            "projects/calm-otter/bundles/demo/fragments/golang"
        );
        assert_eq!(fragment["body"], "GO-RULES\n");
        let by_default = How {
            explicit: None,
            terminal: false,
            degraded: false,
        };
        let ran = go(
            &["bundle", "fragment", "show", "demo#fragments/golang"],
            by_default,
            BARE,
        );
        assert_eq!(ran.code(), 16);
        assert_eq!(ran.out, "golang\n\nGO-RULES\n");
        let command = go(
            &["bundle", "command", "show", "demo#commands/review"],
            JSON,
            BARE,
        )
        .json_under("command");
        assert_eq!(
            command["name"],
            "projects/calm-otter/bundles/demo/commands/review"
        );
        assert_eq!(command["body"], "REVIEW-BODY\n");
        let short = go(
            &["bundle", "fragment", "show", "demo#fragments/dist", "-d"],
            JSON,
            BARE,
        )
        .json_under("fragment");
        assert_eq!(short["body_is_distilled"], true);
        assert_eq!(short["body"], "short form\n");
        // S51: the distilled form's state against its source, judged now.
        assert_eq!(short["distilled"], "DISTILLED_STATE_FRESH");
        assert_eq!(fragment["distilled"], "DISTILLED_STATE_NONE");
    }
}

mod distill {
    use crate::tests::*;
    use daemon_proto::v1;
    #[allow(unused_imports)]
    use daemon_proto::Carries as _;

    /// The daemon's answer to a distill that asks its model: its run.
    fn asking(run: &str) -> v1::DistillFragmentResponse {
        v1::DistillFragmentResponse {
            fragment: Some(v1::Fragment {
                name: "projects/calm-otter/bundles/demo/fragments/golang".to_string(),
                distilled: v1::DistilledState::Fresh as i32,
                ..v1::Fragment::default()
            }),
            path: "fragments/golang.distilled.md".to_string(),
            applied: Some(false),
            run: run.to_string(),
            notices: vec![v1::Notice {
                code: "library-application-stale-distilled".to_string(),
                text: "said before".to_string(),
                ..v1::Notice::default()
            }],
            ..v1::DistillFragmentResponse::default()
        }
    }

    /// What the daemon says of the write the client asks once the run ended answered: the form
    /// written, and what the write said.
    fn written(run: &str) -> v1::DistillFragmentResponse {
        v1::DistillFragmentResponse {
            applied: Some(true),
            notices: vec![v1::Notice {
                code: "library-application-written".to_string(),
                text: "said by the write".to_string(),
                ..v1::Notice::default()
            }],
            run: run.to_string(),
            ..asking(run)
        }
    }

    /// A distill that asks the model follows the daemon's run to its end, writes the form once it ends answered, and `--again` forces the ask.
    #[test]
    fn test_a_distill_that_asks_follows_its_run_and_is_applied_once_it_ends() {
        let run = "projects/calm-otter/runs/r1";
        let asks = Asks::answering(
            vec![Box::new(asking(run)), Box::new(()), Box::new(written(run))],
            None,
        );
        let ran = go_served(
            &[
                "bundle",
                "fragment",
                "distill",
                "demo#fragments/golang",
                "--again",
            ],
            JSON,
            BARE,
            &Project,
            Some(&asks),
        );
        assert_eq!(ran.code(), 16, "{}", ran.err);
        let asked = asks.requests::<v1::DistillFragmentRequest>();
        assert_eq!(asked.len(), 2, "the ask, then the client's own write");
        assert!(asked[0].force, "-f asks again");
        assert!(asked[0].run.is_empty(), "the ask names no run");
        assert_eq!(asked[1].run, run, "the write names the run it writes");
        assert_eq!(
            asks.requests::<v1::WatchRunRequest>(),
            [v1::WatchRunRequest {
                name: run.to_string(),
                ..Default::default()
            }],
            "its run followed"
        );
        let json = ran.json();
        assert_eq!(json["applied"], true, "{json}");
        assert_eq!(json["run"], run);
        let said = ran.document().to_string();
        assert!(
            said.contains("stale-distilled"),
            "said before the run: {said}"
        );
        assert!(
            said.contains("library-application-written"),
            "said by the write: {said}"
        );
        let asks = Asks::answering(
            vec![Box::new(asking(run)), Box::new(()), Box::new(written(run))],
            None,
        );
        let ran = go_served(
            &["bundle", "fragment", "distill", "demo#fragments/golang"],
            TEXT,
            BARE,
            &Project,
            Some(&asks),
        );
        assert_eq!(
            ran.out,
            "Distilled fragment \"golang\" in bundle \"demo\" (fragments/golang.distilled.md)\n"
        );
        assert!(!asks.requests::<v1::DistillFragmentRequest>()[0].force);
    }

    /// A write the daemon refuses once the run answered (the form changed meanwhile) fails the
    /// command with that refusal, keeping what was said before it as notes.
    #[test]
    fn test_a_distill_whose_write_is_refused_fails_with_that_refusal() {
        let run = "projects/calm-otter/runs/r1";
        let asks = Asks::answering(
            vec![Box::new(asking(run)), Box::new(()), Box::new(Stale)],
            None,
        );
        let ran = go_served(
            &["bundle", "fragment", "distill", "demo#fragments/golang"],
            JSON,
            BARE,
            &Project,
            Some(&asks),
        );
        assert_eq!(ran.exit, Err("library-tree-plan-stale:48".to_string()));
        assert_eq!(asks.requests::<v1::DistillFragmentRequest>().len(), 2);
        assert!(ran.document().to_string().contains("stale-distilled"));
    }

    /// The command listens for stops before it asks the daemon to distill, so a stop arriving before the follow begins is heard rather than taken by its default.
    #[test]
    fn test_a_distill_hears_its_stops_before_it_asks_the_daemon() {
        let run = "projects/calm-otter/runs/r1";
        let asks = Asks::answering(
            vec![Box::new(asking(run)), Box::new(()), Box::new(written(run))],
            None,
        );
        let ran = go_served(
            &["bundle", "fragment", "distill", "demo#fragments/golang"],
            JSON,
            BARE,
            &Project,
            Some(&asks),
        );
        assert_eq!(ran.code(), 16, "{}", ran.err);
        let order: Vec<&str> = asks
            .asked
            .borrow()
            .iter()
            .map(|(_, asked)| {
                if asked.is::<crate::tests::HearStops>() {
                    "hear"
                } else if asked.is::<v1::DistillFragmentRequest>() {
                    "distill"
                } else if asked.is::<v1::WatchRunRequest>() {
                    "follow"
                } else {
                    "other"
                }
            })
            .collect();
        assert_eq!(order, ["hear", "distill", "follow", "distill"]);
    }

    /// A distill whose run fails fails the command with that failure as the document's error, keeping what was said before it as notes, and applies nothing.
    #[test]
    fn test_a_distill_whose_run_fails_fails_saying_what_was_said() {
        let asks = Asks::answering(vec![Box::new(asking("projects/calm-otter/runs/r2"))], None);
        let ran = go_served(
            &["bundle", "fragment", "distill", "demo#fragments/golang"],
            JSON,
            BARE,
            &Project,
            Some(&asks),
        );
        assert_eq!(ran.exit, Err("daemon-api-unreached:32".to_string()));
        // The failure is the document's `error`, and what was said before it
        // is its notes, in the order it was said.
        let document = ran.document();
        assert!(document["value"].is_null(), "{document}");
        assert!(document["notes"].to_string().contains("stale-distilled"));
        assert_eq!(document["error"]["code"], "daemon-api-unreached");
    }

    /// A distill that asks nothing (its form is fresh) follows no run and applies nothing.
    #[test]
    fn test_a_distill_that_asks_nothing_follows_no_run() {
        let asks = Asks::answering(vec![Box::new(asking(""))], None);
        let ran = go_served(
            &["bundle", "fragment", "distill", "demo#fragments/golang"],
            JSON,
            BARE,
            &Project,
            Some(&asks),
        );
        assert_eq!(ran.code(), 16, "{}", ran.err);
        assert!(asks.requests::<v1::WatchRunRequest>().is_empty());
        assert_eq!(ran.json()["applied"], false);
    }

    /// A form matching its source is kept without asking, and a forced distill with no built-in `ctxloom` bundle is refused as `bundle distill` is.
    #[test]
    fn test_distill_keeps_a_fresh_form_and_fails_without_a_distiller() {
        let kept = json_of(&["bundle", "fragment", "distill", "demo#fragments/dist"]);
        assert_eq!(
            kept["fragment"]["name"],
            "projects/calm-otter/bundles/demo/fragments/dist"
        );
        assert_eq!(kept["applied"], false);
        assert_eq!(kept["detail"], serde_json::json!(["fresh"]));
        assert_eq!(kept["fragment"]["distilled"], "DISTILLED_STATE_FRESH");
        assert!(
            text_of(&["bundle", "fragment", "distill", "demo#fragments/dist"])
                .contains("its distilled form matches its source")
        );
        assert_eq!(
            go(
                &[
                    "bundle",
                    "fragment",
                    "distill",
                    "demo#fragments/dist",
                    "--again"
                ],
                JSON,
                BARE
            )
            .refused(),
            "library-catalog-bundle-not-found:48"
        );
        assert_eq!(
            go(
                &["bundle", "command", "distill", "demo#commands/review"],
                JSON,
                BARE
            )
            .refused(),
            "library-catalog-bundle-not-found:48"
        );
        assert_eq!(
            go(&["bundle", "distill", "demo", "--again"], JSON, BARE).refused(),
            "library-catalog-bundle-not-found:48"
        );
    }
}

mod write {
    use crate::tests::write_verbs::*;
    use crate::tests::TEXT;

    /// `fragment create <ref>` writes what the editor wrote and says when it had to make the bundle too.
    #[test]
    fn test_fragment_create_by_reference_says_it_made_the_bundle() {
        let (library, mem) = world();
        mem.set_editor(|_, content| Ok(format!("{content}\nNOTES")));
        assert_eq!(
            text(&library, &["bundle", "fragment", "create", "runbook#fragments/deploy"]),
            "Created bundle \"runbook\"\nCreated fragment \"deploy\" in bundle \"runbook\"\nEdit with: ctxloom bundle fragment edit runbook#fragments/deploy\n"
        );
        assert!(mem
            .text("runbook", "fragments/deploy.md")
            .unwrap()
            .ends_with("NOTES"));
        // OD-40: `CreateCommandResponse` and `CreateFragmentResponse`.
        let doc = json(
            &library,
            &["bundle", "command", "create", "demo#commands/third"],
        );
        assert_eq!(
            doc["command"]["name"],
            "projects/calm-otter/bundles/demo/commands/third"
        );
        assert_eq!(doc["applied"], true);
        assert!(doc.get("bundle_created").is_none(), "{doc}");
        let doc = json(
            &library,
            &["bundle", "fragment", "create", "fresh#fragments/one"],
        );
        assert_eq!(doc["bundle_created"], true, "{doc}");
        assert_eq!(
            doc["fragment"]["name"],
            "projects/calm-otter/bundles/fresh/fragments/one"
        );
    }

    /// Fragment and command create and remove work as documented: a removal previews and names its apply command until `--yes` applies it.
    #[test]
    fn test_fragment_and_command_create_remove_and_edit() {
        let (library, _) = world();
        assert_eq!(
            text(&library, &["bundle", "fragment", "create", "demo", "testing"]),
            "Created fragment \"testing\" in bundle \"demo\"\nEdit with: ctxloom bundle fragment edit demo#fragments/testing\n"
        );
        assert_eq!(
            text(&library, &["bundle", "command", "create", "demo", "second"]),
            "Created command \"second\" in bundle \"demo\"\nEdit with: ctxloom bundle command edit demo#commands/second\n"
        );
        assert_eq!(
            json(&library, &["bundle", "fragment", "create", "demo", "third"])["fragment"]["name"],
            "projects/calm-otter/bundles/demo/fragments/third"
        );
        // `DeleteFragmentResponse`: the preview names the fragment.
        let preview = json(
            &library,
            &["bundle", "fragment", "remove", "demo#fragments/testing"],
        );
        assert_eq!(preview["applied"], false);
        assert_eq!(
            preview["fragment"]["name"],
            "projects/calm-otter/bundles/demo/fragments/testing"
        );
        assert_eq!(
            preview["apply_command"],
            "ctxloom bundle fragment remove demo#fragments/testing --yes"
        );
        assert_eq!(
            text(&library, &["bundle", "fragment", "remove", "demo#fragments/testing"]),
            "Would remove fragment \"testing\" from bundle \"demo\".\n\nNothing was removed. Re-run with --yes to apply:\n  ctxloom bundle fragment remove demo#fragments/testing --yes\n"
        );
        assert_eq!(
            text(
                &library,
                &[
                    "bundle",
                    "fragment",
                    "rm",
                    "demo#fragments/testing",
                    "--yes"
                ]
            ),
            "Removed fragment \"testing\" from bundle \"demo\"\n"
        );
        assert_eq!(
            text(
                &library,
                &["bundle", "command", "remove", "demo#commands/second", "-y"]
            ),
            "Removed command \"second\" from bundle \"demo\"\n"
        );
        let removed = json(
            &library,
            &["bundle", "fragment", "remove", "demo#fragments/third", "-y"],
        );
        assert_eq!(removed["applied"], true);
        assert_eq!(
            removed["fragment"]["name"],
            "projects/calm-otter/bundles/demo/fragments/third"
        );
    }

    /// An edit writes what the editor wrote and says how to publish, `--no-distill` says the distilled form was not refreshed, and an edit that changed nothing applies nothing.
    #[test]
    fn test_fragment_and_command_edit() {
        let (library, mem) = world();
        mem.set_editor(|_, content| Ok(format!("{content}\nMORE")));
        assert_eq!(
            text(&library, &["bundle", "fragment", "edit", "demo#fragments/example", "--no-distill"]),
            "Updated fragment \"example\" in bundle \"demo\"\n\nBundle modified. To publish changes:\n  ctxloom bundle push demo [remote]\n"
        );
        assert!(mem
            .text("demo", "fragments/example.md")
            .unwrap()
            .contains("MORE"));
        let ran = run_on(
            &library,
            &[
                "bundle",
                "command",
                "edit",
                "demo#commands/review",
                "--no-distill",
            ],
            TEXT,
        );
        assert_eq!(ran.code(), 16);
        assert!(
            ran.err
                .contains("distilled form not refreshed (--no-distill)"),
            "{}",
            ran.err
        );
        mem.set_editor(|_, content| Ok(content.to_string()));
        assert_eq!(
            text(
                &library,
                &["bundle", "fragment", "edit", "demo#fragments/example"]
            ),
            "No changes made.\n"
        );
        // `UpdateFragmentResponse`: an edit that changed nothing applied
        // nothing.
        let unchanged = json(
            &library,
            &["bundle", "fragment", "edit", "demo#fragments/example"],
        );
        assert_eq!(unchanged["applied"], false);
        assert_eq!(
            unchanged["fragment"]["name"],
            "projects/calm-otter/bundles/demo/fragments/example"
        );
    }
}

// Each view's mapping to its message, field by field (OD-40): what the
// binary's tests alone reached.
mod mapping {
    use super::super::*;

    fn done(status: &str, kind: &str) -> ItemDistilled {
        ItemDistilled {
            status: status.to_string(),
            kind: kind.to_string(),
            bundle: "demo".to_string(),
            name: "review".to_string(),
            path: "x/review.distilled.md".to_string(),
        }
    }

    /// A `no_distill` item reports that nothing was distilled.
    #[test]
    fn test_a_no_distill_item_says_nothing_was_distilled() {
        let mut out = Vec::new();
        distilled_text(&done("no_distill", "command"), &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "command \"review\" in bundle \"demo\" is marked as no_distill: nothing distilled\n"
        );
    }
}

// Step 10a U2: each read's request carries `--distilled` and the
// command's global flags.
mod asks {
    use crate::tests::{asked, asked_once, degraded};
    use daemon_proto::v1;
    #[allow(unused_imports)]
    use daemon_proto::Carries as _;

    /// A two-word create asks the daemon once, with no preview or editor, for the placeholder content.
    #[test]
    fn test_a_two_word_create_asks_the_daemon_once_for_gos_placeholder() {
        let (under, fragment) = asked_once::<v1::CreateFragmentRequest>(&[
            "bundle", "fragment", "create", "demo", "testing",
        ]);
        assert_eq!(under, library_api::names::bundle_target("demo").unwrap());
        assert_eq!(fragment.fragment_id, "testing");
        assert!(fragment.placeholder);
        assert!(!fragment.validate_only);
        assert_eq!(fragment.caller_globals().cloned(), degraded());
        let (_, command) = asked_once::<v1::CreateCommandRequest>(&[
            "bundle", "command", "create", "demo", "second",
        ]);
        assert_eq!(command.command_id, "second");
        assert!(command.placeholder);
        assert!(!command.validate_only);
    }

    /// A preview whose Edit need carries no launch (off a terminal).
    fn unlaunched() -> Vec<v1::Need> {
        vec![v1::Need {
            optional: false,
            id: "edit".to_string(),
            kind: Some(v1::need::Kind::Edit(v1::Edit {
                file_name: "f.md".to_string(),
                text: "Add content here.\n".to_string(),
                launch: None,
            })),
        }]
    }

    /// An edit or create that needs an editor off a terminal runs none and says so with its fix, and a create says it stored its template.
    #[test]
    fn test_an_item_verb_with_no_editor_says_so() {
        use crate::tests::*;
        let run = |line: &[&str], preview: Box<dyn std::any::Any>| {
            let asks = Asks::answering(vec![preview], None).off_terminal();
            go_served(line, TEXT, BARE, &Project, Some(&asks))
        };
        let edit = run(
            &["bundle", "fragment", "edit", "demo#fragments/example"],
            Box::new(v1::UpdateFragmentResponse {
                needs: unlaunched(),
                ..v1::UpdateFragmentResponse::default()
            }),
        );
        assert!(
            edit.err.contains("no editor could be opened")
                && edit.err.contains("`ctxloom bundle fragment edit`")
                && edit.err.contains("nothing was edited")
                && edit
                    .err
                    .contains("note: run it in a terminal, or give the content with --body"),
            "{}",
            edit.err
        );
        let create = run(
            &["bundle", "fragment", "create", "demo#fragments/new"],
            Box::new(v1::CreateFragmentResponse {
                needs: unlaunched(),
                ..v1::CreateFragmentResponse::default()
            }),
        );
        assert!(
            create.err.contains("`ctxloom bundle fragment create`")
                && create.err.contains("the template was stored as it is"),
            "{}",
            create.err
        );
    }

    /// Item reads carry the `--distilled` preference and the command's global flags in their requests.
    #[test]
    fn test_item_reads_carry_distilled_and_the_globals() {
        let (_, command) = asked_once::<v1::GetCommandRequest>(&[
            "bundle",
            "command",
            "show",
            "--distilled",
            "demo#commands/review",
        ]);
        assert!(command.prefer_distilled);
        assert_eq!(command.caller_globals().cloned(), degraded());
        let (_, fragment) = asked_once::<v1::GetFragmentRequest>(&[
            "bundle",
            "fragment",
            "show",
            "--distilled",
            "demo#fragments/golang",
        ]);
        assert!(fragment.prefer_distilled);
        assert_eq!(fragment.caller_globals().cloned(), degraded());
        let (under, index) =
            asked_once::<v1::GetPremiseIndexRequest>(&["bundle", "fragment", "premises"]);
        assert_eq!(under, "/premiseIndex");
        assert_eq!(index.caller_globals().cloned(), degraded());
        let commands = asked::<v1::ListCommandsRequest>(&["bundle", "command", "list"]);
        assert!(!commands.is_empty());
        assert!(commands
            .iter()
            .all(|(_, r)| r.caller_globals().cloned() == degraded()));
        let fragments = asked::<v1::ListFragmentsRequest>(&["bundle", "fragment", "list"]);
        assert!(!fragments.is_empty());
        assert!(fragments
            .iter()
            .all(|(_, r)| r.caller_globals().cloned() == degraded()));
    }
}
