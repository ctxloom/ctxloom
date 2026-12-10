//! The registered companions' loadouts joined to every assembly (virtuous-word,
//! companions slice 1): Go's `companionAsks` and `Prober.ProbeCompanionLoadouts`
//! over the `CompanionProbe` port's fake.

use ctxloom_ports::CompanionLoadout::{self, Absent, Loaded, NoLoadout, ProbeFailed};

use crate::fakes::{plain, Mem, Setup, ENVELOPE};
use crate::{AppError, AssembleRequest, Assembled, Library, Notice, Outcome};
use client_args::Flags;

const BUNDLE: &[(&str, &str)] = &[ENVELOPE, ("fragments/own.md", "OWN-BODY\n")];

const CONFIG_WITH: &str = "schema_version: 9\ncompanions:\n  reprise: {}\n";

/// The premise index of the loadout's `later`, which on demand ends the
/// context (config.premised, owner ruling of 2026-11-12).
fn later_index() -> String {
    format!(
        "{}{}",
        library::compose::SECTION_SEPARATOR,
        library::premise::render(&[library::premise::Entry {
            name: "ctxloom+companion:reprise#fragments/later".to_string(),
            premise: "about to do the later thing".to_string(),
        }])
    )
}

const LOADOUT: &str = "run:\n  version: 1.0.0\n  fragments:\n    guide:\n      content: COMPANION-MARKER\n    later:\n      premise: about to do the later thing\n      content: LATER-BODY\n";

fn setup<'a>(
    layers: &'a [&'a str],
    companions: &'a [(&'a str, CompanionLoadout)],
    environ: &'a [(&'a str, &'a str)],
) -> (Library, std::sync::Arc<Mem>) {
    Setup {
        bundles: &[("own", BUNDLE)],
        layers,
        companions,
        environ,
        ..Setup::default()
    }
    .fixture()
}

fn assemble(library: &Library, flags: &Flags) -> Outcome<Assembled> {
    library.assemble(
        flags,
        &AssembleRequest {
            fragments: vec!["own".to_string()],
            ..AssembleRequest::default()
        },
    )
}

fn context(library: &Library, flags: &Flags) -> (String, Vec<Notice>) {
    let outcome = assemble(library, flags);
    (outcome.result.expect("assembled").context, outcome.notices)
}

fn only_reprise(loadout: CompanionLoadout) -> [(&'static str, CompanionLoadout); 1] {
    [("reprise", loadout)]
}

/// A registered companion's fragments are appended after the library's own selected fragments, and only the registered companion is asked.
#[test]
fn a_registered_companions_fragment_joins_the_context_after_the_selected_ones() {
    let companions = only_reprise(Loaded(LOADOUT.to_string()));
    let (library, mem) = setup(&[CONFIG_WITH], &companions, &[]);
    let (context, notices) = context(&library, &plain());
    assert_eq!(
        context,
        format!("OWN-BODY\n\n---\n\nCOMPANION-MARKER{}", later_index())
    );
    assert!(notices.is_empty(), "{notices:?}");
    assert_eq!(mem.asked_companions(), ["reprise"]);
}

/// A companion's fragment is listed as loaded under the `ctxloom+companion:<name>` reference, after the local ones.
#[test]
fn the_companion_fragment_is_reported_loaded_under_its_companion_reference() {
    let companions = only_reprise(Loaded(LOADOUT.to_string()));
    let (library, _) = setup(&[CONFIG_WITH], &companions, &[]);
    let assembled = assemble(&library, &plain()).result.unwrap();
    assert_eq!(
        assembled.fragments_loaded,
        [
            "ctxloom+local:own#fragments/own",
            "ctxloom+companion:reprise#fragments/guide"
        ]
    );
}

/// A companion fragment that carries a premise stays out of the context and appears in the premise index under its companion reference.
#[test]
fn a_companion_fragment_with_a_premise_is_held_back_and_indexed() {
    let companions = only_reprise(Loaded(LOADOUT.to_string()));
    let (library, _) = setup(&[CONFIG_WITH], &companions, &[]);
    let (context, _) = context(&library, &plain());
    assert!(!context.contains("LATER-BODY"), "{context}");
    let premises = library.premises(&plain()).result.unwrap();
    let rows: Vec<(String, String)> = premises
        .fragments
        .into_iter()
        .map(|r| (r.name, r.premise))
        .collect();
    assert_eq!(
        rows,
        [(
            "ctxloom+companion:reprise#fragments/later".to_string(),
            "about to do the later thing".to_string()
        )]
    );
}

/// Owner ruling of 2026-11-12: the premise index tells the agent to run
/// `ctxloom bundle fragment show <name>` for each name it chose, so a companion's
/// name, as the index gives it, is shown too.
#[test]
fn a_companion_fragment_is_shown_by_the_name_the_index_gives_it() {
    let companions = only_reprise(Loaded(LOADOUT.to_string()));
    let (library, _) = setup(&[CONFIG_WITH], &companions, &[]);
    let shown = library
        .item_show(
            &plain(),
            crate::ItemKind::Fragment,
            "ctxloom+companion:reprise#fragments/later",
            false,
        )
        .result
        .expect("shown");
    assert_eq!(shown.content.trim(), "LATER-BODY");
}

/// Naming a premised companion fragment explicitly delivers its body even though it is held back by default.
#[test]
fn asking_for_a_premised_companion_fragment_by_name_delivers_it() {
    let companions = only_reprise(Loaded(LOADOUT.to_string()));
    let (library, _) = setup(&[CONFIG_WITH], &companions, &[]);
    let outcome = library.assemble(
        &plain(),
        &AssembleRequest {
            fragments: vec!["ctxloom+companion:reprise#fragments/later".to_string()],
            ..AssembleRequest::default()
        },
    );
    let assembled = outcome.result.unwrap();
    assert!(
        assembled.context.contains("LATER-BODY"),
        "{}",
        assembled.context
    );
    assert!(assembled.missing_fragments.is_empty());
}

/// A session's own `context_assemble` (ungraded-appetite): its launch carried
/// the companions' fragments and the index of their premises, so an assembly
/// for a caller that holds a launch adds neither again, only what it asked.
#[test]
fn an_assembly_for_a_launched_session_adds_no_companion_fragment_again() {
    let companions = only_reprise(Loaded(LOADOUT.to_string()));
    let (library, _) = setup(&[CONFIG_WITH], &companions, &[]);
    let assembled = library
        .assemble(
            &plain(),
            &AssembleRequest {
                fragments: vec!["own".to_string()],
                held_launch: true,
                ..AssembleRequest::default()
            },
        )
        .result
        .unwrap();
    assert_eq!(
        assembled.fragments_loaded,
        ["ctxloom+local:own#fragments/own"]
    );
    assert!(assembled.premised.is_empty(), "{:?}", assembled.premised);
    assert!(
        !assembled.context.contains("COMPANION-MARKER"),
        "{}",
        assembled.context
    );
}

/// A fragment a launched session asks a companion for by name is delivered to it.
#[test]
fn a_launched_session_is_given_the_companion_fragment_it_names() {
    let companions = only_reprise(Loaded(LOADOUT.to_string()));
    let (library, _) = setup(&[CONFIG_WITH], &companions, &[]);
    let assembled = library
        .assemble(
            &plain(),
            &AssembleRequest {
                fragments: vec!["ctxloom+companion:reprise#fragments/later".to_string()],
                held_launch: true,
                ..AssembleRequest::default()
            },
        )
        .result
        .unwrap();
    assert_eq!(
        assembled.fragments_loaded,
        ["ctxloom+companion:reprise#fragments/later"]
    );
    assert!(assembled.context.contains("LATER-BODY"));
}

/// A companion that is installed but not registered in the config is never asked for a loadout.
#[test]
fn only_a_registered_companion_is_asked() {
    let companions = [("ltk", Loaded(LOADOUT.to_string()))];
    let (library, mem) = setup(&[CONFIG_WITH], &companions, &[]);
    let (context, _) = context(&library, &plain());
    assert_eq!(context, "OWN-BODY");
    assert_eq!(mem.asked_companions(), ["reprise"]);
}

/// With no companions registered, none is probed and no notice is raised.
#[test]
fn nothing_registered_asks_nothing() {
    let companions = only_reprise(Loaded(LOADOUT.to_string()));
    let (library, mem) = setup(&["schema_version: 9\n"], &companions, &[]);
    let (context, notices) = context(&library, &plain());
    assert_eq!(context, "OWN-BODY");
    assert!(notices.is_empty());
    assert!(mem.asked_companions().is_empty());
}

/// A library built without a companion source assembles its own content and asks no companion.
#[test]
fn a_library_composed_without_companions_asks_none() {
    let mut library = Setup {
        bundles: &[("own", BUNDLE)],
        layers: &[CONFIG_WITH],
        ..Setup::default()
    }
    .library();
    library.companions = None;
    let (context, notices) = context(&library, &plain());
    assert_eq!(context, "OWN-BODY");
    assert!(notices.is_empty());
}

/// `--no-companions` skips every registered companion without asking or warning.
#[test]
fn the_flag_skips_every_companion() {
    let companions = only_reprise(Loaded(LOADOUT.to_string()));
    let (library, mem) = setup(&[CONFIG_WITH], &companions, &[]);
    let flags = Flags {
        no_companions: true,
        ..plain()
    };
    let (context, notices) = context(&library, &flags);
    assert_eq!(context, "OWN-BODY");
    assert!(notices.is_empty());
    assert!(mem.asked_companions().is_empty());
}

/// `CTXLOOM_NO_COMPANIONS` set to any truthy spelling skips every companion.
#[test]
fn the_environment_switch_skips_every_companion() {
    for on in ["1", "true", "TRUE", " yes ", "on", "y", "t"] {
        let companions = only_reprise(Loaded(LOADOUT.to_string()));
        let (library, mem) = setup(
            &[CONFIG_WITH],
            &companions,
            &[("CTXLOOM_NO_COMPANIONS", on)],
        );
        let (context, _) = context(&library, &plain());
        assert_eq!(context, "OWN-BODY", "{on:?}");
        assert!(mem.asked_companions().is_empty(), "{on:?}");
    }
}

/// A `CTXLOOM_NO_COMPANIONS` that is falsy, empty or not a boolean does not disable companions.
#[test]
fn a_switch_that_is_off_or_not_a_switch_leaves_companions_on() {
    for off in ["0", "", "false", "no", "off", "maybe"] {
        let companions = only_reprise(Loaded(LOADOUT.to_string()));
        let (library, mem) = setup(
            &[CONFIG_WITH],
            &companions,
            &[("CTXLOOM_NO_COMPANIONS", off)],
        );
        let (context, _) = context(&library, &plain());
        assert!(context.contains("COMPANION-MARKER"), "{off:?}");
        assert_eq!(mem.asked_companions(), ["reprise"], "{off:?}");
    }
}

/// A registered companion missing from the path raises one not-on-path notice and the rest of the context is still delivered.
#[test]
fn a_companion_not_on_the_path_is_a_warning_and_nothing_more() {
    let (library, _) = setup(&[CONFIG_WITH], &only_reprise(Absent), &[]);
    let (context, notices) = context(&library, &plain());
    assert_eq!(context, "OWN-BODY");
    assert!(
        matches!(notices.as_slice(), [Notice::CompanionNotOnPath { name, program }] if name == "reprise" && program == "reprise"),
        "{notices:?}"
    );
}

/// A companion that answers with no loadout contributes nothing and says nothing.
#[test]
fn a_companion_with_no_loadout_is_quiet() {
    let (library, _) = setup(
        &[CONFIG_WITH],
        &only_reprise(NoLoadout("exit status: 1".to_string())),
        &[],
    );
    let (context, notices) = context(&library, &plain());
    assert_eq!(context, "OWN-BODY");
    assert!(notices.is_empty(), "{notices:?}");
}

/// A companion whose probe fails raises a probe-failed notice carrying the detail, and the context is still delivered.
#[test]
fn a_companion_whose_probe_failed_is_a_warning_and_nothing_more() {
    let (library, _) = setup(
        &[CONFIG_WITH],
        &only_reprise(ProbeFailed("exit status: 3".to_string())),
        &[],
    );
    let (context, notices) = context(&library, &plain());
    assert_eq!(context, "OWN-BODY");
    assert!(
        matches!(
            notices.as_slice(),
            [Notice::LoadoutProbeFailed { name, detail }]
                if name == "reprise" && detail == "exit status: 3"
        ),
        "{notices:?}"
    );
}

/// A loadout that is not valid or has unknown keys raises an unparseable notice and contributes nothing.
#[test]
fn a_loadout_that_will_not_parse_is_a_warning_and_nothing_more() {
    for text in ["not: a loadout\n", "run: [\n", "", "init:\n  toling: x\n"] {
        let (library, _) = setup(&[CONFIG_WITH], &only_reprise(Loaded(text.to_string())), &[]);
        let (context, notices) = context(&library, &plain());
        assert_eq!(context, "OWN-BODY", "{text:?}");
        assert!(
            matches!(notices.as_slice(), [Notice::LoadoutUnparseable { name, .. }] if name == "reprise"),
            "{text:?}: {notices:?}"
        );
    }
}

/// A companion failure is a notice, never a refusal, even when the run is not degraded.
#[test]
fn a_failing_companion_is_a_warning_under_strict_too() {
    // `plain()` is not degraded: a finding would refuse, a notice does not.
    for loadout in [
        Absent,
        ProbeFailed("x".to_string()),
        Loaded("bad: 1".to_string()),
    ] {
        let (library, _) = setup(&[CONFIG_WITH], &only_reprise(loadout), &[]);
        let outcome = assemble(&library, &plain());
        assert!(!plain().degraded);
        assert!(outcome.result.is_ok());
        assert_eq!(outcome.notices.len(), 1);
    }
}

/// One companion failing leaves the other companions' fragments in the context, in a stable reference order.
#[test]
fn one_companion_failing_does_not_cost_another_its_fragments() {
    let layers = ["schema_version: 9\ncompanions:\n  acme: {}\n  reprise: {}\n  ltk: {}\n"];
    let companions = [
        ("acme", Absent),
        ("reprise", Loaded(LOADOUT.to_string())),
        (
            "ltk",
            Loaded(
                "run:\n  version: 1\n  fragments:\n    f:\n      content: LTK-BODY\n".to_string(),
            ),
        ),
    ];
    let (library, mem) = setup(&layers, &companions, &[]);
    let (context, notices) = context(&library, &plain());
    // Companion references in order: ltk before reprise whatever the registry's.
    assert_eq!(
        context,
        format!(
            "OWN-BODY\n\n---\n\nLTK-BODY\n\n---\n\nCOMPANION-MARKER{}",
            later_index()
        )
    );
    assert_eq!(notices.len(), 1);
    assert_eq!(
        mem.asked_companions(),
        ["ctxloom-companion-acme", "ltk", "reprise"]
    );
}

/// A loadout that only carries an `init` section adds nothing to the context and is not a problem.
#[test]
fn an_init_only_loadout_delivers_no_context_and_no_warning() {
    let companions = only_reprise(Loaded("init:\n  tooling: jq\n".to_string()));
    let (library, _) = setup(&[CONFIG_WITH], &companions, &[]);
    let (context, notices) = context(&library, &plain());
    assert_eq!(context, "OWN-BODY");
    assert!(notices.is_empty());
}

/// Within one command, a companion is probed and its failure reported once however many assemblies the command makes.
#[test]
fn a_command_that_assembles_twice_asks_each_companion_once_and_warns_once() {
    let (library, mem) = setup(&[CONFIG_WITH], &only_reprise(Absent), &[]);
    let outcome = library.run(&plain(), |p| {
        let mut findings = Vec::new();
        p.assemble_set(
            &[],
            &["own".to_string()],
            &[],
            Default::default(),
            &mut findings,
        );
        p.assemble_set(
            &[],
            &["own".to_string()],
            &[],
            Default::default(),
            &mut findings,
        );
        Ok::<(), AppError>(())
    });
    assert!(outcome.result.is_ok());
    assert_eq!(mem.asked_companions(), ["reprise"]);
    assert_eq!(outcome.notices.len(), 1);
}

/// A registered companion name that is not a plain program name is reported and never run as a command.
#[test]
fn a_registered_name_that_is_no_plain_name_is_said_and_never_asked() {
    let layers = ["schema_version: 9\ncompanions:\n  -x: {}\n  a/b: {}\n"];
    let (library, mem) = setup(&layers, &[], &[]);
    let (context, notices) = context(&library, &plain());
    assert_eq!(context, "OWN-BODY");
    assert_eq!(notices.len(), 2, "{notices:?}");
    assert!(notices.iter().all(|n| matches!(
        n,
        Notice::LoadoutProbeFailed { detail, .. } if detail == "not a plain companion name"
    )));
    assert!(mem.asked_companions().is_empty());
}

/// Companion fragments are assembled even when the request selects nothing of its own; with no companions the result is empty.
#[test]
fn companions_are_assembled_even_when_nothing_else_is_selected() {
    let companions = only_reprise(Loaded(LOADOUT.to_string()));
    let (library, _) = setup(&[CONFIG_WITH], &companions, &[]);
    let outcome = library.assemble(&plain(), &AssembleRequest::default());
    let assembled = outcome.result.unwrap();
    assert_eq!(
        assembled.context,
        format!("COMPANION-MARKER{}", later_index())
    );
    assert_eq!(
        assembled.fragments_loaded,
        ["ctxloom+companion:reprise#fragments/guide"]
    );
    // Without a companion, nothing selected is nothing assembled.
    let (bare, _) = setup(&[CONFIG_WITH], &[], &[]);
    let nothing = bare.assemble(&plain(), &AssembleRequest::default());
    assert_eq!(nothing.result.unwrap().context, "");
}

/// s3-Q5 (owner-approved 2026-11-14): the premise index's last clause follows
/// the surface its context rides. A run's plan rides the launch, where
/// ctxloom's server is offered, so it names the `context_assemble` tool; a
/// `context assemble` is at rest unless its caller says it asks for a launch
/// (the daemon, for the tool itself); `--no-context` carries no index at all.
#[test]
fn the_premise_index_is_worded_for_the_surface_its_context_rides() {
    use client_args::RunRequest;
    use library::premise::Surface;
    const AGENT: &str = "schema_version: 9\ncompanions:\n  reprise: {}\nagents:\n  dev:\n    engine: claude-code\ndefault_agent: dev\n";
    let companions = only_reprise(Loaded(LOADOUT.to_string()));
    let (library, _) = setup(&[AGENT], &companions, &[]);
    let tool = "the ctxloom `context_assemble` tool";
    let cli = "`ctxloom bundle fragment show <name>`";
    let plan = library
        .dry_run(&plain(), &RunRequest::default())
        .result
        .expect("planned")
        .plan;
    assert!(plan.context.contains(tool), "{}", plan.context);
    assert!(!plan.context.contains(cli), "{}", plan.context);
    let (rest, _) = context(&library, &plain());
    assert!(rest.contains(cli), "{rest}");
    assert!(!rest.contains(tool), "{rest}");
    let asked = library
        .assemble(
            &plain(),
            &AssembleRequest {
                fragments: vec!["own".to_string()],
                surface: Some(Surface::Launch),
                ..AssembleRequest::default()
            },
        )
        .result
        .expect("assembled")
        .context;
    assert!(asked.contains(tool), "{asked}");
    let bare = library
        .dry_run(
            &plain(),
            &RunRequest {
                no_context: true,
                prompt: "hello".to_string(),
                ..RunRequest::default()
            },
        )
        .result
        .expect("planned")
        .plan;
    assert_eq!(bare.context, "", "no context, no index");
}

/// init asks each enabled registered companion for its init section: what the
/// program answers from the moment it is set.
#[test]
fn the_companion_inits_are_each_registered_companions_init_section() {
    let (library, mem) = setup(&[CONFIG_WITH], &[], &[]);
    mem.set_companion_loadout("reprise", "init:\n  setup_guidance: ask first\n");
    let inits = library.companion_inits(&plain()).result.unwrap();
    assert_eq!(inits.len(), 1, "{inits:?}");
    assert_eq!(inits[0].name, "reprise");
    assert_eq!(inits[0].init.setup_guidance, "ask first");
}
