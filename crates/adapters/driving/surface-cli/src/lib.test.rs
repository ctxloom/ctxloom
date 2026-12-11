//! The setup commands' shape and their words. The commands' behaviour is the
//! application's (`setup-application`) and the binary's acceptance tests'.

use clap::Command;

use presentation::Format;

use super::*;

/// The program's line as this crate gives it: its nouns, and the verbs it
/// adds to `project`.
fn root() -> Command {
    nouns()
        .into_iter()
        .chain(std::iter::once(
            Command::new("project").subcommands(project_verbs()),
        ))
        .fold(Command::new("ctxloom"), Command::subcommand)
}

fn parse(args: &[&str]) -> ArgMatches {
    let mut line = vec!["ctxloom"];
    line.extend(args);
    root().try_get_matches_from(line).expect("parses")
}

/// The matches of the verb under `project`.
fn verb_of(matches: &ArgMatches) -> &ArgMatches {
    matches
        .subcommand_matches("project")
        .and_then(|project| project.subcommand().map(|(_, args)| args))
        .expect("a project verb")
}

/// The path `run` is given for the command of `matches`: `project <verb>`, or
/// the noun.
fn path_of(matches: &ArgMatches) -> Vec<String> {
    let (noun, sub) = matches.subcommand().expect("a noun");
    match (noun, sub.subcommand_name()) {
        ("project", Some(verb)) => vec![noun.to_string(), verb.to_string()],
        _ => vec![noun.to_string()],
    }
}

/// This crate adds one hidden noun, util, and exactly four project verbs.
#[test]
fn test_the_noun_is_a_hidden_util_and_the_project_verbs_are_four() {
    let nouns = nouns();
    let names: Vec<&str> = nouns.iter().map(Command::get_name).collect();
    assert_eq!(names, vec!["util"]);
    assert!(nouns[0].is_hide_set());
    let verbs = project_verbs();
    let names: Vec<&str> = verbs.iter().map(Command::get_name).collect();
    assert_eq!(
        names,
        vec!["materialize", "uninstall", "hooks", "statusline"]
    );
}

/// project materialize takes profiles, repeatable --engine and --surface, --to, and the
/// --release, --yes and --dry-run switches, with --force and --diff off by default.
#[test]
fn test_materialize_takes_profiles_and_repeatable_engines_and_surfaces() {
    let m = parse(&[
        "project",
        "materialize",
        "dev",
        "ops",
        "--engine",
        "mock",
        "--engine",
        "claude-code",
        "--surface",
        "context",
        "--surface",
        "hooks",
        "--to",
        "out",
        "--release",
        "-y",
        "-n",
    ]);
    let args = verb_of(&m);
    assert_eq!(many(args, "profiles"), vec!["dev", "ops"]);
    assert_eq!(many(args, "engine"), vec!["mock", "claude-code"]);
    assert_eq!(many(args, "surface"), vec!["context", "hooks"]);
    assert_eq!(one(args, "to").as_deref(), Some("out"));
    assert!(flag(args, "release") && flag(args, "yes") && flag(args, "dry-run"));
    assert!(!flag(args, "force") && one(args, "diff").is_none());
}

/// --diff takes the file to compare against; a bare --diff is a usage error.
#[test]
fn test_diff_takes_a_file_not_a_switch() {
    let m = parse(&[
        "project",
        "materialize",
        "dev",
        "--diff",
        "../bob/CLAUDE.md",
    ]);
    let args = verb_of(&m);
    assert_eq!(one(args, "diff").as_deref(), Some("../bob/CLAUDE.md"));
    assert_eq!(many(args, "profiles"), vec!["dev"]);
    // A bare --diff is a usage error: there is no file to compare against.
    let bare = root().try_get_matches_from(["ctxloom", "project", "materialize", "--diff"]);
    assert!(bare.is_err());
}

/// project hooks takes --event and repeatable --profile, and the removing verbs and util
/// config-write parse with their flags.
#[test]
fn test_project_hooks_takes_an_event_and_profiles_and_the_removing_verbs_take_yes() {
    let m = parse(&[
        "project",
        "hooks",
        "--event",
        "pre_tool",
        "--profile",
        "a",
        "--profile",
        "b",
    ]);
    let hooks = verb_of(&m);
    assert_eq!(one(hooks, "event").as_deref(), Some("pre_tool"));
    assert_eq!(many(hooks, "profile"), vec!["a", "b"]);
    for line in [
        &["project", "uninstall", "--yes"][..],
        &["project", "statusline"],
        &["project", "statusline", "--undo", "--yes"],
        &["util", "config-write", "--file", "/x.json"],
    ] {
        parse(line);
    }
}

/// util config-write refuses to parse without --file.
#[test]
fn test_config_write_requires_its_file() {
    let result = nouns()
        .into_iter()
        .fold(Command::new("ctxloom"), Command::subcommand)
        .try_get_matches_from(["ctxloom", "util", "config-write"]);
    assert!(result.is_err());
}

/// A setup error maps to the exit code its kind carries: a bad request is refused and refused
/// findings are fatal findings.
#[test]
fn test_a_failure_carries_the_exit_code_of_the_error() {
    let refused = failed(SetupError::Request {
        detail: "d".to_string(),
    });
    assert_eq!(refused.exit, Exit::REFUSED);
    let fatal = failed(SetupError::Refused {
        findings: String::new(),
    });
    assert_eq!(fatal.exit, Exit::FATAL_FINDINGS);
}

fn words(f: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> String {
    let mut out = Vec::new();
    f(&mut out).expect("written");
    String::from_utf8(out).expect("text")
}

/// The hook list shows each hook with its origin and prints (none) for an event with no hooks.
#[test]
fn test_the_hook_list_names_each_hooks_origin_and_empty_events() {
    let list = setup_application::HooksList {
        events: vec![
            setup_application::HooksEvent {
                event: "pre_tool".into(),
                hooks: vec![setup_application::HookRow {
                    position: 1,
                    declared: 1,
                    command: "ctxloom".into(),
                    args: vec!["hook".into(), "x".into()],
                    prompt: String::new(),
                    kind: "command".into(),
                    source_kind: "bundle".into(),
                    source: "ctxloom+local:hooked".into(),
                }],
            },
            setup_application::HooksEvent {
                event: "turn_end".into(),
                hooks: vec![],
            },
        ],
    };
    let text = words(|w| text::hooks(w, &list));
    assert!(text.contains("pre_tool\n  1. ctxloom hook x"));
    assert!(text.contains("[bundle ctxloom+local:hooked]"));
    assert!(text.contains("turn_end\n  (none)\n"));
}

// ------------------------------------------------------------ the commands run

mod commands_run {
    use std::sync::Arc;

    use ctxloom_presentation::Speaker;
    use presentation::Catalog;
    use surface_ports::ForeignFiles;

    use super::*;
    use crate::world::{bundles, world, world_over, World, CONFIG};

    struct Ran {
        exit: Result<Exit, Failure>,
        out: String,
        err: String,
        world: World,
    }

    fn catalog() -> Catalog {
        Catalog::en_us(&[
            library_application::EN_US,
            setup_application::EN_US,
            surface_ports::EN_US,
            ctxloom_presentation::EN_US,
        ])
        .expect("a catalog")
    }

    /// A speaker for `call`, over a catalog that lives as long as the test
    /// process (a test run is short).
    fn speaker_for(call: &Call<'_>) -> Speaker<'static> {
        speaker_in(call.format())
    }

    fn speaker_in(format: Format) -> Speaker<'static> {
        Speaker::new(format, Box::leak(Box::new(catalog())))
    }

    fn go_to(line: &[&str], format: Format, out: &mut dyn Write) -> (Ran, ArgMatches) {
        go_to_in(world(CONFIG), line, format, out)
    }

    fn go_to_in(
        world: World,
        line: &[&str],
        format: Format,
        out: &mut dyn Write,
    ) -> (Ran, ArgMatches) {
        let matches = parse(line);
        let path = path_of(&matches);
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        let call = Call {
            matches: &matches,
            explicit_format: Some(format),
            default_format: Format::Json,
            stdout_is_terminal: false,
            globals: client_args::Flags {
                degraded: false,
                no_companions: false,
                config_set: Vec::new(),
                trusted: false,
            },
        };
        let mut err = Vec::new();
        let foreign = crate::in_process::InProcess {
            setup: &world.setup,
            notice_of: &said,
        };
        let exit = run(
            &world.setup,
            &foreign,
            &path,
            &call,
            &speaker_for(&call),
            out,
            &mut err,
        );
        let ran = Ran {
            exit,
            out: String::new(),
            err: String::from_utf8(err).unwrap(),
            world,
        };
        (ran, matches)
    }

    fn go(line: &[&str], format: Format) -> Ran {
        let mut out = Vec::new();
        let (mut ran, _) = go_to(line, format, &mut out);
        ran.out = String::from_utf8(out).unwrap();
        ran
    }

    /// A command path that names no known verb is refused with exit refused and says which
    /// command it lacks.
    #[test]
    fn a_noun_the_line_does_not_carry_is_refused_with_exit_two() {
        let world = world(CONFIG);
        let matches = parse(&["project", "uninstall", "--yes"]);
        let call = Call {
            matches: &matches,
            explicit_format: None,
            default_format: Format::Text,
            stdout_is_terminal: false,
            globals: client_args::Flags {
                degraded: false,
                no_companions: false,
                config_set: Vec::new(),
                trusted: false,
            },
        };
        let failure = run(
            &world.setup,
            &crate::in_process::InProcess {
                setup: &world.setup,
                notice_of: &said,
            },
            &["project", "materialize"],
            &call,
            &speaker_for(&call),
            &mut Vec::new(),
            &mut Vec::new(),
        )
        .expect_err("refused");
        assert_eq!(failure.exit, Exit::REFUSED);
        assert!(
            failure
                .cause
                .args()
                .iter()
                .any(|(_, a)| format!("{a:?}").contains("no project materialize command")),
            "{:?}",
            failure.cause.args()
        );
    }

    /// With no format asked for, the answer is text at a terminal and json off one.
    #[test]
    fn the_format_is_the_terminals_text_unless_one_was_asked_for() {
        let world = world(CONFIG);
        let matches = parse(&["project", "uninstall", "--yes"]);
        let mut call = Call {
            matches: &matches,
            explicit_format: None,
            default_format: Format::Text,
            stdout_is_terminal: true,
            globals: client_args::Flags {
                degraded: false,
                no_companions: false,
                config_set: Vec::new(),
                trusted: false,
            },
        };
        let mut out = Vec::new();
        run(
            &world.setup,
            &crate::in_process::InProcess {
                setup: &world.setup,
                notice_of: &said,
            },
            &["project", "uninstall"],
            &call,
            &speaker_for(&call),
            &mut out,
            &mut Vec::new(),
        )
        .unwrap();
        assert!(String::from_utf8(out)
            .unwrap()
            .starts_with("Removed ctxloom harness from: "));
        call.stdout_is_terminal = false;
        call.default_format = Format::Json;
        let mut out = Vec::new();
        run(
            &world.setup,
            &crate::in_process::InProcess {
                setup: &world.setup,
                notice_of: &said,
            },
            &["project", "uninstall"],
            &call,
            &speaker_for(&call),
            &mut out,
            &mut Vec::new(),
        )
        .unwrap();
        assert!(String::from_utf8(out).unwrap().starts_with('{'));
    }

    /// project hooks lists the events and prints no project header.
    #[test]
    fn manage_hooks_list_lists_the_events() {
        let ran = go(&["project", "hooks"], Format::Text);
        assert_eq!(ran.exit.unwrap(), Exit::OK);
        assert!(ran.out.contains("(none)"), "{}", ran.out);
        assert!(!ran.out.contains("Project:"), "{}", ran.out);
    }

    /// `bundles()` with `n` fragments in `demo` whose distilled form records
    /// no digest, so each is stale and `Library::package` says so once each.
    fn bundles_with_stale_fragments(
        n: usize,
    ) -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
        const NAMES: [(&str, &str, &str); 3] = [
            ("fragments/a.md", "fragments/a.distilled.md", "A"),
            ("fragments/b.md", "fragments/b.distilled.md", "B"),
            ("fragments/c.md", "fragments/c.distilled.md", "C"),
        ];
        let mut all = bundles();
        let demo = &mut all.iter_mut().find(|(name, _)| *name == "demo").unwrap().1;
        for (source, distilled, body) in NAMES.iter().take(n) {
            demo.push((source, body));
            demo.push((distilled, "short\n"));
        }
        all
    }

    /// Many stale distilled forms are one count warning, never one warning per form.
    #[test]
    fn project_hooks_over_three_stale_forms_says_one_count_line() {
        let mut out = Vec::new();
        let (ran, _) = go_to_in(
            world_over(CONFIG, bundles_with_stale_fragments(3)),
            &["project", "hooks"],
            Format::Text,
            &mut out,
        );
        assert_eq!(ran.exit.unwrap(), Exit::OK);
        let warnings = ran.err.lines().filter(|l| l.contains("warning:")).count();
        assert_eq!(warnings, 1, "{}", ran.err);
        assert!(
            ran.err.contains("3 distilled form(s) are stale"),
            "{}",
            ran.err
        );
    }

    /// project uninstall --yes says it removed the harness and from which backends.
    #[test]
    fn manage_uninstall_names_what_it_removed() {
        let ran = go(&["project", "uninstall", "--yes"], Format::Text);
        assert_eq!(ran.exit.unwrap(), Exit::OK);
        assert!(
            ran.out.starts_with("Removed ctxloom harness from: "),
            "{}",
            ran.out
        );
    }

    /// project statusline says enabled with how to apply it, and --undo --yes says disabled.
    #[test]
    fn manage_statusline_install_and_uninstall_say_the_new_state() {
        let on = go(&["project", "statusline"], Format::Text);
        assert_eq!(on.exit.unwrap(), Exit::OK);
        assert_eq!(
            on.out,
            "ctxloom HUD statusline: enabled\nRun 'ctxloom run' or 'ctxloom project materialize' to apply the change.\n"
        );
        let off = go(&["project", "statusline", "--undo", "--yes"], Format::Text);
        assert!(
            off.out.starts_with("ctxloom HUD statusline: disabled\n"),
            "{}",
            off.out
        );
    }

    /// A daemon that takes a config write and records it; it writes no
    /// other tool's files.
    #[derive(Default)]
    struct Configuring(std::sync::Mutex<Vec<v1::UpdateConfigRequest>>);

    impl Foreign for Configuring {
        fn materialize(
            &self,
            _: v1::MaterializeRequest,
        ) -> Result<v1::MaterializeResponse, Failure> {
            unreachable!("no materialize here")
        }

        fn uninstall(
            &self,
            _: v1::UninstallManageRequest,
        ) -> Result<v1::UninstallManageResponse, Failure> {
            unreachable!("no uninstall here")
        }

        fn update_config(
            &self,
            request: v1::UpdateConfigRequest,
        ) -> Result<v1::UpdateConfigResponse, Failure> {
            self.0.lock().unwrap().push(request);
            Ok(v1::UpdateConfigResponse {
                applied: Some(true),
                ..v1::UpdateConfigResponse::default()
            })
        }
    }

    fn statusline_through(line: &[&str], foreign: &Configuring) -> String {
        let world = world(CONFIG);
        let matches = parse(line);
        let path = path_of(&matches);
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        let call = Call {
            matches: &matches,
            explicit_format: Some(Format::Text),
            default_format: Format::Json,
            stdout_is_terminal: false,
            globals: client_args::Flags::default(),
        };
        let mut out = Vec::new();
        run(
            &world.setup,
            foreign,
            &path,
            &call,
            &speaker_for(&call),
            &mut out,
            &mut Vec::new(),
        )
        .expect("runs");
        String::from_utf8(out).unwrap()
    }

    /// The statusline verb is one UpdateConfig request to the daemon on config.statusline
    /// (ctxloom to manage, none to stop); this process writes no config.
    #[test]
    fn the_statusline_is_a_config_write_the_daemon_makes() {
        let foreign = Configuring::default();
        let on = statusline_through(&["project", "statusline"], &foreign);
        assert!(on.starts_with("ctxloom HUD statusline: enabled\n"), "{on}");
        let off = statusline_through(&["project", "statusline", "--undo", "--yes"], &foreign);
        assert!(
            off.starts_with("ctxloom HUD statusline: disabled\n"),
            "{off}"
        );
        let written: Vec<(String, String, bool)> = foreign
            .0
            .lock()
            .unwrap()
            .iter()
            .map(|r| (r.path.clone(), r.value.clone(), r.validate_only))
            .collect();
        assert_eq!(
            written,
            [
                (
                    "config.statusline".to_string(),
                    "ctxloom".to_string(),
                    false
                ),
                ("config.statusline".to_string(), "none".to_string(), false),
            ]
        );
    }

    /// A verb that removes confirms: without --yes the statusline is left as it is, the text
    /// says nothing was changed, and json carries the previewed note and apply command.
    #[test]
    fn taking_the_statusline_back_without_yes_changes_nothing_and_says_so() {
        let said_first = go(&["project", "statusline"], Format::Text);
        said_first.exit.unwrap();
        let before = said_first
            .world
            .setup
            .set_statusline(true, &Default::default())
            .unwrap();
        assert!(before.value);
        let preview = go(&["project", "statusline", "--undo"], Format::Text);
        assert_eq!(preview.exit.unwrap(), Exit::OK);
        assert!(
            preview
                .out
                .contains("nothing was changed. Pass --yes to do it."),
            "{}",
            preview.out
        );
        assert!(!preview.out.contains("disabled"), "{}", preview.out);
        let json = go(&["project", "statusline", "--undo"], Format::Json);
        // The value is what `--yes` would leave; the note says it is a
        // preview, and no marker of its own does.
        assert!(
            json.out.contains("\"status\": \"disabled\""),
            "{}",
            json.out
        );
        assert!(
            json.out.contains("\"code\": \"ctxloom-previewed\""),
            "{}",
            json.out
        );
        assert!(
            json.out
                .contains("\"apply_command\": \"ctxloom project statusline --undo --yes\""),
            "{}",
            json.out
        );
        assert!(!json.out.contains("would-disable"), "{}", json.out);
    }

    /// Uninstall without --yes asks the daemon for the preview alone and says nothing was
    /// removed.
    #[test]
    fn uninstall_without_yes_asks_for_the_preview_and_says_nothing_was_removed() {
        let ran = go(&["project", "uninstall"], Format::Text);
        assert_eq!(ran.exit.unwrap(), Exit::OK);
        assert!(
            ran.out.starts_with("Would remove ctxloom harness from: "),
            "{}",
            ran.out
        );
        assert_eq!(
            ran.err, "",
            "the preview says its words on the answer, not beside it"
        );
        assert!(
            ran.out
                .contains("Nothing was removed. Pass --yes to remove it."),
            "{}",
            ran.out
        );
    }

    /// [`crate::in_process::InProcess`], recording each message it served as
    /// `ctxloom.v2`'s proto3 JSON: what the document's value must equal.
    struct Recording<'a> {
        inner: crate::in_process::InProcess<'a>,
        served: std::cell::RefCell<Vec<(&'static str, serde_json::Value)>>,
    }

    impl Recording<'_> {
        fn record<V: daemon_proto::Lifts + Serialize>(&self, name: &'static str, first: &V::V1)
        where
            V::V1: Clone,
        {
            let lifted = V::from_v1(first.clone()).expect("lifts to ctxloom.v2");
            self.served
                .borrow_mut()
                .push((name, serde_json::to_value(&lifted).expect("serializes")));
        }
    }

    impl Foreign for Recording<'_> {
        fn materialize(
            &self,
            request: v1::MaterializeRequest,
        ) -> Result<v1::MaterializeResponse, Failure> {
            let answered = self.inner.materialize(request)?;
            self.record::<daemon_proto::v2::MaterializeResponse>("MaterializeResponse", &answered);
            Ok(answered)
        }

        fn uninstall(
            &self,
            request: v1::UninstallManageRequest,
        ) -> Result<v1::UninstallManageResponse, Failure> {
            let answered = self.inner.uninstall(request)?;
            self.record::<daemon_proto::v2::UninstallManageResponse>(
                "UninstallManageResponse",
                &answered,
            );
            Ok(answered)
        }

        fn update_config(
            &self,
            request: v1::UpdateConfigRequest,
        ) -> Result<v1::UpdateConfigResponse, Failure> {
            let answered = self.inner.update_config(request)?;
            self.record::<daemon_proto::v2::UpdateConfigResponse>(
                "UpdateConfigResponse",
                &answered,
            );
            Ok(answered)
        }
    }

    /// The one document `line` printed in json, and what the daemon served
    /// for it, by the name of its message.
    fn json_of(
        world: &World,
        line: &[&str],
    ) -> (
        serde_json::Value,
        Vec<(&'static str, serde_json::Value)>,
        Result<Exit, Failure>,
    ) {
        let matches = parse(line);
        let path = path_of(&matches);
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        let call = Call {
            matches: &matches,
            explicit_format: Some(Format::Json),
            default_format: Format::Json,
            stdout_is_terminal: false,
            globals: client_args::Flags::default(),
        };
        let foreign = Recording {
            inner: crate::in_process::InProcess {
                setup: &world.setup,
                notice_of: &said,
            },
            served: Default::default(),
        };
        let mut out = Vec::new();
        let exit = run(
            &world.setup,
            &foreign,
            &path,
            &call,
            &speaker_for(&call),
            &mut out,
            &mut Vec::new(),
        );
        let document = serde_json::from_slice(&out)
            .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out)));
        (document, foreign.served.into_inner(), exit)
    }

    /// The document is the last message served, as `ctxloom.v2` prints it:
    /// `type` names the message and `value` is its proto3 JSON, whole.
    fn assert_prints_the_served(
        (document, served): (&serde_json::Value, &[(&'static str, serde_json::Value)]),
        message: &str,
    ) {
        let (name, expected) = served.last().expect("the daemon served something");
        assert_eq!(*name, message, "the last message served");
        assert_eq!(
            document["type"],
            format!("ctxloom.v2.{message}"),
            "{document}"
        );
        assert_eq!(document["value"], *expected, "{document}");
    }

    /// Under json materialize prints the daemon's MaterializeResponse whole, as ctxloom.v2
    /// JSON.
    #[test]
    fn materialize_prints_the_message_the_daemon_served() {
        let world = world(CONFIG);
        let (document, served, exit) = json_of(
            &world,
            &[
                "project",
                "materialize",
                "--to",
                "/out",
                "--engine",
                "mock",
                "dev",
            ],
        );
        exit.unwrap();
        assert_prints_the_served((&document, &served), "MaterializeResponse");
        assert_eq!(document["value"]["target"], "/out", "{document}");
        assert!(
            document["value"]["engines"][0]["wrote"].is_array(),
            "{document}"
        );
    }

    /// A refused materialize still prints the served response, with the refusal as the
    /// document's error.
    #[test]
    fn a_refused_materialize_prints_the_served_message_with_the_refusal() {
        let world = world(CONFIG);
        world.store.state().refuse_path = Some("mock.md".to_string());
        let (document, served, exit) = json_of(
            &world,
            &[
                "project",
                "materialize",
                "--to",
                "/out",
                "--engine",
                "mock",
                "dev",
            ],
        );
        exit.expect_err("refused");
        assert_prints_the_served((&document, &served), "MaterializeResponse");
        assert!(document["error"]["code"].is_string(), "{document}");
    }

    /// Under json uninstall, previewed or applied, prints the daemon's UninstallManageResponse
    /// whole.
    #[test]
    fn uninstall_prints_the_message_the_daemon_served() {
        let world = world(CONFIG);
        for line in [
            &["project", "uninstall"][..],
            &["project", "uninstall", "--yes"],
        ] {
            let (document, served, exit) = json_of(&world, line);
            exit.unwrap();
            assert_prints_the_served((&document, &served), "UninstallManageResponse");
        }
    }

    /// Under json the statusline verb prints the daemon's UpdateConfigResponse whole.
    #[test]
    fn the_applied_statusline_prints_the_message_the_daemon_served() {
        let world = world(CONFIG);
        for line in [
            &["project", "statusline"][..],
            &["project", "statusline", "--undo", "--yes"],
        ] {
            let (document, served, exit) = json_of(&world, line);
            exit.unwrap();
            assert_prints_the_served((&document, &served), "UpdateConfigResponse");
            assert_eq!(document["value"]["applied"], true, "{document}");
        }
    }

    /// Materialize delivers and says what each engine wrote; --dry-run delivers nothing.
    #[test]
    fn materialize_delivers_and_dry_run_only_plans() {
        let delivered = go(
            &[
                "project",
                "materialize",
                "--to",
                "/out",
                "--engine",
                "mock",
                "dev",
            ],
            Format::Text,
        );
        assert_eq!(delivered.exit.unwrap(), Exit::OK);
        assert!(
            delivered.out.starts_with("Target: /out\n"),
            "{}",
            delivered.out
        );
        assert!(delivered.out.contains("mock: wrote "), "{}", delivered.out);
        assert!(!delivered.world.store.state().claims.is_empty());
        let planned = go(
            &[
                "project",
                "materialize",
                "--to",
                "/out",
                "--engine",
                "mock",
                "dev",
                "--dry-run",
            ],
            Format::Text,
        );
        assert_eq!(planned.exit.unwrap(), Exit::OK);
        assert!(
            planned.world.store.state().claims.is_empty(),
            "--dry-run must not deliver"
        );
    }

    /// `materialize --diff FILE` over a world holding `files`.
    fn diff_go(line: &[&str], format: Format, files: &[(&str, &str)]) -> Ran {
        let world = world(CONFIG);
        for (path, text) in files {
            world
                .store
                .state()
                .files
                .insert(path.to_string(), text.as_bytes().to_vec());
        }
        let matches = parse(line);
        let call = Call {
            matches: &matches,
            explicit_format: Some(format),
            default_format: Format::Json,
            stdout_is_terminal: false,
            globals: client_args::Flags::default(),
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let exit = run(
            &world.setup,
            &crate::in_process::InProcess {
                setup: &world.setup,
                notice_of: &said,
            },
            &["project", "materialize"],
            &call,
            &speaker_for(&call),
            &mut out,
            &mut err,
        );
        Ran {
            exit,
            out: String::from_utf8(out).unwrap(),
            err: String::from_utf8(err).unwrap(),
            world,
        }
    }

    /// materialize --diff prints a unified diff of the context against the file and delivers
    /// and logs nothing.
    #[test]
    fn diff_prints_the_unified_diff_and_writes_nothing() {
        let ran = diff_go(
            &[
                "project",
                "materialize",
                "--diff",
                "bob.md",
                "--engine",
                "mock",
            ],
            Format::Text,
            &[("/p/bob.md", "BOB-ONLY-LINE\n")],
        );
        assert_eq!(ran.exit.unwrap(), Exit::OK);
        assert!(
            ran.out.starts_with(
                "Comparing the default agent's materialized context with bob.md \u{2014} content present on one side and absent on the other:\n--- bob.md\n+++ the default agent (materialized here)\n@@ -1 +1,"
            ),
            "{}",
            ran.out
        );
        assert!(ran.out.contains("\n-BOB-ONLY-LINE\n"), "{}", ran.out);
        assert!(ran.out.contains("\n+FRAGMENT-BODY-testing"), "{}", ran.out);
        let state = ran.world.store.state();
        assert!(state.claims.is_empty());
        assert!(state.log.is_empty(), "{:?}", state.log);
    }

    /// When the file holds exactly the materialized context, --diff says there is no
    /// difference.
    #[test]
    fn diff_over_the_same_context_says_there_is_no_difference() {
        let first = diff_go(
            &[
                "project",
                "materialize",
                "--diff",
                "bob.md",
                "--engine",
                "mock",
            ],
            Format::Json,
            &[("/p/bob.md", "x")],
        );
        let first: serde_json::Value = serde_json::from_str(&first.out).unwrap();
        let first = first["value"].clone();
        assert_eq!(first["identical"], false);
        // Feed the context back: the diff's "+" lines are the context.
        let context: String = first["diff"]
            .as_str()
            .unwrap()
            .lines()
            .filter_map(|l| l.strip_prefix('+').filter(|_| !l.starts_with("+++")))
            .map(|l| format!("{l}\n"))
            .collect();
        let same = diff_go(
            &[
                "project",
                "materialize",
                "dev",
                "--diff",
                "bob.md",
                "--engine",
                "mock",
            ],
            Format::Text,
            &[("/p/bob.md", &context)],
        );
        assert_eq!(same.exit.unwrap(), Exit::OK);
        assert_eq!(
            same.out,
            "dev's materialized context matches bob.md: no difference.\n"
        );
    }

    /// Under json --diff is one flat object with the profiles, the compared file, the identical
    /// flag and the diff.
    #[test]
    fn diff_json_is_the_flat_object() {
        let ran = diff_go(
            &[
                "project",
                "materialize",
                "dev",
                "--diff",
                "bob.md",
                "--engine",
                "mock",
            ],
            Format::Json,
            &[("/p/bob.md", "x")],
        );
        assert_eq!(ran.exit.unwrap(), Exit::OK);
        let json: serde_json::Value = serde_json::from_str(&ran.out).unwrap();
        let json = json["value"].clone();
        assert_eq!(json["profiles"], serde_json::json!(["dev"]));
        assert_eq!(json["compared_to"], "bob.md");
        assert_eq!(json["identical"], false);
        assert!(json["diff"]
            .as_str()
            .unwrap()
            .starts_with("--- bob.md\n+++ dev (materialized here)\n"));
    }

    /// --diff over a file that does not exist is refused with a coded error and prints nothing.
    #[test]
    fn diff_over_a_missing_file_fails_naming_it() {
        let ran = diff_go(
            &[
                "project",
                "materialize",
                "--diff",
                "nowhere.md",
                "--engine",
                "mock",
            ],
            Format::Text,
            &[],
        );
        let failure = ran.exit.expect_err("a missing file");
        assert_eq!(failure.exit, Exit::REFUSED);
        assert_eq!(failure.cause.code(), "setup-application-diff-file-missing");
        assert_eq!(ran.out, "");
    }

    /// A refused delivery still writes the report, then fails the command with exit refused.
    #[test]
    fn a_refused_delivery_fails_the_command_after_the_report() {
        let world = world(CONFIG);
        world.store.state().refuse_path = Some("mock.md".to_string());
        let matches = parse(&[
            "project",
            "materialize",
            "--to",
            "/out",
            "--engine",
            "mock",
            "dev",
        ]);
        let call = Call {
            matches: &matches,
            explicit_format: Some(Format::Text),
            default_format: Format::Text,
            stdout_is_terminal: false,
            globals: client_args::Flags {
                degraded: false,
                no_companions: false,
                config_set: Vec::new(),
                trusted: false,
            },
        };
        let mut out = Vec::new();
        let failure = run(
            &world.setup,
            &crate::in_process::InProcess {
                setup: &world.setup,
                notice_of: &said,
            },
            &["project", "materialize"],
            &call,
            &speaker_for(&call),
            &mut out,
            &mut Vec::new(),
        )
        .expect_err("fails");
        assert_eq!(failure.exit, Exit::REFUSED);
        let out = String::from_utf8(out).unwrap();
        assert!(
            out.contains("error: "),
            "the report is still written: {out}"
        );
    }

    /// Under json a refused delivery is one document holding both the report and the refusal.
    #[test]
    fn a_refused_delivery_in_json_is_one_document_with_the_report_and_the_refusal() {
        let world = world(CONFIG);
        world.store.state().refuse_path = Some("mock.md".to_string());
        let matches = parse(&[
            "project",
            "materialize",
            "--to",
            "/out",
            "--engine",
            "mock",
            "dev",
        ]);
        let call = Call {
            matches: &matches,
            explicit_format: Some(Format::Json),
            default_format: Format::Json,
            stdout_is_terminal: false,
            globals: client_args::Flags {
                degraded: false,
                no_companions: false,
                config_set: Vec::new(),
                trusted: false,
            },
        };
        let mut out = Vec::new();
        let failure = run(
            &world.setup,
            &crate::in_process::InProcess {
                setup: &world.setup,
                notice_of: &said,
            },
            &["project", "materialize"],
            &call,
            &speaker_for(&call),
            &mut out,
            &mut Vec::new(),
        )
        .expect_err("fails");
        assert_eq!(failure.exit, Exit::REFUSED);
        let document: serde_json::Value = serde_json::from_slice(&out).expect("ONE document");
        assert!(document["value"]["engines"].is_array(), "{document}");
        assert_eq!(document["error"]["ext"]["exit"], 48, "{document}");
        assert!(document["error"]["code"].is_string(), "{document}");
    }

    /// When the output stream cannot be written, the command fails with exit refused in text
    /// and json alike.
    #[test]
    fn an_unwritable_answer_is_a_refused_request() {
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("closed"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (ran, _) = go_to(
            &["project", "uninstall", "--yes"],
            Format::Text,
            &mut Broken,
        );
        let failure = ran.exit.expect_err("fails");
        assert_eq!(failure.exit, Exit::REFUSED);
        let (ran, _) = go_to(
            &["project", "uninstall", "--yes"],
            Format::Json,
            &mut Broken,
        );
        assert!(ran.exit.is_err());
    }

    mod util_run {
        use super::*;

        #[derive(Default)]
        struct Files {
            files: std::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>>,
        }

        impl ForeignFiles for Files {
            fn read(&self, path: &str) -> Result<Option<Vec<u8>>, surface_ports::SurfaceError> {
                Ok(self.files.lock().unwrap().get(path).cloned())
            }
            fn write(&self, path: &str, bytes: &[u8]) -> Result<(), surface_ports::SurfaceError> {
                self.files
                    .lock()
                    .unwrap()
                    .insert(path.into(), bytes.to_vec());
                Ok(())
            }
            fn record(&self, _: &str) -> Result<Option<String>, surface_ports::SurfaceError> {
                Ok(None)
            }
            fn write_record(
                &self,
                path: &str,
                _: &str,
            ) -> Result<String, surface_ports::SurfaceError> {
                Ok(format!("records/{path}"))
            }
        }

        fn util_with(
            line: &[&str],
            patch: &str,
            format: Format,
        ) -> (Result<Exit, Failure>, String, Arc<Files>) {
            let files = Arc::new(Files::default());
            let setup = world(CONFIG).setup.with_foreign(files.clone());
            let matches = parse(line);
            let (_, sub) = matches.subcommand().expect("util");
            let foreign = crate::in_process::InProcess {
                setup: &setup,
                notice_of: &said,
            };
            let cx = Context {
                setup: &setup,
                foreign: &foreign,
                flags: Flags::default(),
                speaker: &speaker_in(format),
            };
            let mut out = Vec::new();
            let exit = util(&cx, sub, &mut patch.as_bytes(), &mut out);
            (exit, String::from_utf8(out).unwrap(), files)
        }

        const WRITE: &[&str] = &["util", "config-write", "--file", "/x.json"];

        /// util config-write merges the patch read from input into the file and says whether it
        /// created it, in text and json.
        #[test]
        fn config_write_merges_the_patch_from_the_input() {
            let (exit, out, files) = util_with(WRITE, r#"{"a": {"b": 1}}"#, Format::Text);
            assert_eq!(exit.unwrap(), Exit::OK);
            assert_eq!(out, "Merged a into /x.json (created)\n");
            assert!(files.files.lock().unwrap().contains_key("/x.json"));
            let (_, json, _) = util_with(WRITE, r#"{"a": 1}"#, Format::Json);
            assert!(json.contains("\"file\": \"/x.json\""), "{json}");
        }

        /// util config-write refuses an empty patch and an input that cannot be read, with
        /// nothing printed.
        #[test]
        fn config_write_refuses_an_empty_patch_and_an_unreadable_input() {
            let (exit, out, _) = util_with(WRITE, "", Format::Text);
            assert!(exit.is_err());
            assert_eq!(out, "");
            struct Unreadable;
            impl Read for Unreadable {
                fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                    Err(io::Error::other("closed"))
                }
            }
            let setup = world(CONFIG).setup;
            let matches = parse(WRITE);
            let (_, sub) = matches.subcommand().unwrap();
            let foreign = crate::in_process::InProcess {
                setup: &setup,
                notice_of: &said,
            };
            let cx = Context {
                setup: &setup,
                foreign: &foreign,
                flags: Flags::default(),
                speaker: &speaker_in(Format::Text),
            };
            let failure = util(&cx, sub, &mut Unreadable, &mut Vec::new()).expect_err("fails");
            assert_eq!(failure.cause.code(), "setup-application-config-write");
        }

        /// util with no verb reads no input and succeeds.
        #[test]
        fn a_util_without_its_verb_reads_nothing_and_succeeds() {
            let matches = parse(&["util"]);
            let (_, sub) = matches.subcommand().unwrap();
            let setup = world(CONFIG).setup;
            let foreign = crate::in_process::InProcess {
                setup: &setup,
                notice_of: &said,
            };
            let cx = Context {
                setup: &setup,
                foreign: &foreign,
                flags: Flags::default(),
                speaker: &speaker_in(Format::Text),
            };
            struct Never;
            impl Read for Never {
                fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                    panic!("nothing to read")
                }
            }
            assert_eq!(
                util(&cx, sub, &mut Never, &mut Vec::new()).unwrap(),
                Exit::OK
            );
        }
    }
}

/// A diagnostic as the API says a notice: its code and en-US text.
fn said(cause: &dyn coded_diagnostic::Diagnostic) -> daemon_proto::v1::Notice {
    daemon_proto::v1::Notice {
        code: cause.code().to_string(),
        text: cause.to_string(),
        ..daemon_proto::v1::Notice::default()
    }
}
