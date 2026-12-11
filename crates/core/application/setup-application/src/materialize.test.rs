//! `materialize` over in-memory ports. Each test names the Go scenario it
//! holds the use case to (cli/materialize.feature, cli/manage.feature).

use client_args::Flags;
use exit_code::{Exit, ExitClass};
use surface_ports::{Inspected, Kind};

use super::*;
use crate::fakes::{world, CONFIG};

fn request(engines: &[&str]) -> MaterializeRequest {
    MaterializeRequest {
        target: Some("out".to_string()),
        engines: engines.iter().map(ToString::to_string).collect(),
        ..MaterializeRequest::default()
    }
}

fn outcome(result: &MaterializeResult, engine: &str) -> EngineOutcome {
    result
        .engines
        .iter()
        .find(|e| e.engine == engine)
        .cloned()
        .unwrap_or_else(|| panic!("no {engine} in {result:?}"))
}

/// Delivering or releasing a named subset of kinds touches only those kinds, leaving the other
/// kinds' claims standing.
#[test]
fn test_a_subset_delivery_touches_only_the_kinds_it_names() {
    let w = world(CONFIG);
    let all = w
        .setup
        .materialize(&request(&["claude-code"]))
        .unwrap()
        .value;
    assert_eq!(all.status, "applied");
    let wrote = outcome(&all, "claude-code").wrote;
    assert_eq!(
        wrote,
        vec!["context", "mcp", "settings", "hooks", "commands", "skills"]
    );
    let mut again = request(&["claude-code"]);
    again.surfaces = vec![SurfaceSpec::parse("context").unwrap()];
    w.setup.materialize(&again).unwrap();
    let held = w
        .store
        .state()
        .claims
        .keys()
        .filter(|(e, _)| e == "claude-code")
        .count();
    assert!(held >= 4, "the other kinds stand: {held}");
    let mut release = request(&["claude-code"]);
    release.release = true;
    release.surfaces = vec![SurfaceSpec::parse("commands").unwrap()];
    let released = w.setup.materialize(&release).unwrap().value;
    assert_eq!(released.status, "released");
    assert!(!w
        .store
        .state()
        .claims
        .contains_key(&("claude-code".to_string(), Kind::Commands)));
    assert!(w
        .store
        .state()
        .claims
        .contains_key(&("claude-code".to_string(), Kind::Context)));
}

/// Releasing one engine removes only its claims and leaves the other engines' claims in place.
#[test]
fn test_releasing_one_engine_leaves_the_others_claims() {
    let w = world(CONFIG);
    w.setup
        .materialize(&request(&["claude-code", "mock"]))
        .unwrap();
    let mut release = request(&["mock"]);
    release.release = true;
    w.setup.materialize(&release).unwrap();
    let state = w.store.state();
    assert!(state.claims.keys().any(|(e, _)| e == "claude-code"));
    assert!(!state.claims.keys().any(|(e, _)| e == "mock"));
}

/// ctxloom's own MCP server is never registered at rest; only the tool bundle's server is.
#[test]
fn test_ctxloom_own_server_is_never_registered_at_rest() {
    let w = world(CONFIG);
    w.setup.materialize(&request(&["claude-code"])).unwrap();
    let state = w.store.state();
    let Some(claims) = state.claims.get(&("claude-code".to_string(), Kind::Mcp)) else {
        panic!("the tool server is registered")
    };
    assert_eq!(claims.len(), 1);
}

/// With no destination and no confirmation, materialize answers a planned preview naming the
/// confirmation flag and writes nothing; with confirmation it writes the project directory.
#[test]
fn test_the_project_directory_is_previewed_without_yes_and_written_with_it() {
    let w = world(CONFIG);
    let mut bare = MaterializeRequest {
        engines: vec!["claude-code".to_string()],
        ..MaterializeRequest::default()
    };
    let answered = w.setup.materialize(&bare);
    assert!(
        answered.is_ok(),
        "no --to and no --yes previews rather than refuses: {answered:?}"
    );
    let preview = answered.unwrap().value;
    assert_eq!(preview.status, "planned");
    assert_eq!(preview.target, "/p");
    assert!(
        preview.warnings.iter().any(|m| m.contains("--yes")),
        "the preview says how to apply it: {:?}",
        preview.warnings
    );
    let log = w.store.state().log.clone();
    assert!(
        log.iter().all(|line| line.ends_with("dry=true")),
        "a preview only plans, it writes nothing: {log:?}"
    );
    bare.yes = true;
    let done = w.setup.materialize(&bare).unwrap().value;
    assert_eq!(done.target, "/p");
    assert_eq!(done.status, "applied");
    assert!(
        w.store
            .state()
            .log
            .iter()
            .any(|line| line.ends_with("dry=false")),
        "--yes writes: {:?}",
        w.store.state().log
    );
}

/// With no engine named, materialize defaults to the engines the configuration names.
#[test]
fn test_engines_default_to_the_configured_ones() {
    let w = world(CONFIG);
    let done = w.setup.materialize(&request(&[])).unwrap().value;
    assert_eq!(done.engines.len(), 1);
    assert_eq!(
        done.engines[0].engine, "mock",
        "the label of type mock is not registered here"
    );
}

/// An engine that is not registered is refused by name, listing the known engines.
#[test]
fn test_an_unregistered_engine_is_refused_by_name_with_the_known_ones() {
    let w = world(CONFIG);
    let err = w.setup.materialize(&request(&["nosuch"])).unwrap_err();
    let SetupError::UnknownEngine { engine, known } = err else {
        panic!()
    };
    assert_eq!(
        (engine.as_str(), known.as_str()),
        ("nosuch", "claude-code, mock")
    );
}

/// A surface an engine does not carry is named with a reason rather than silently dropped, and only
/// what it carries is written.
#[test]
fn test_what_an_engine_does_not_carry_is_named_not_dropped() {
    let w = world(CONFIG);
    let done = w.setup.materialize(&request(&["mock"])).unwrap().value;
    let mock_engine = outcome(&done, "mock");
    let named: Vec<&str> = mock_engine
        .not_carried
        .iter()
        .map(|n| n.surface.as_str())
        .collect();
    assert!(named.contains(&"mcp") && named.contains(&"hooks") && named.contains(&"commands"));
    assert!(mock_engine
        .not_carried
        .iter()
        .all(|n| n.reason.contains("mock declares no approach")));
    assert_eq!(mock_engine.wrote, vec!["context"]);
}

/// A kind the store refuses fails alone, along with later kinds in the same file, while the other
/// kinds are still written and the result is failed.
#[test]
fn test_a_refused_kind_fails_the_kinds_that_share_its_file() {
    let w = world(CONFIG);
    w.store.state().refuse_path = Some("claude-code/settings".to_string());
    let done = w
        .setup
        .materialize(&request(&["claude-code"]))
        .unwrap()
        .value;
    assert_eq!(done.failures.len(), 1);
    assert_eq!(done.status, "failed");
    let alpha = outcome(&done, "claude-code");
    assert!(alpha.wrote.contains(&"context".to_string()));
    assert!(!alpha.wrote.contains(&"settings".to_string()));
}

/// A dry run plans and reports the kinds that would change but writes and claims nothing.
#[test]
fn test_a_dry_run_writes_nothing_and_reports_the_kinds_that_would_change() {
    let w = world(CONFIG);
    let mut dry = request(&["claude-code"]);
    dry.dry_run = true;
    let done = w.setup.materialize(&dry).unwrap().value;
    assert_eq!(done.status, "planned");
    assert!(!done.created);
    assert!(w.store.state().claims.is_empty());
    assert!(outcome(&done, "claude-code")
        .wrote
        .contains(&"context".to_string()));
}

/// A missing target is created by a delivery and holds nothing to release, which is reported as
/// nothing with a warning.
#[test]
fn test_a_missing_target_is_created_and_has_nothing_to_release() {
    let w = world(CONFIG);
    w.store
        .state()
        .targets
        .insert("/p/out".to_string(), Inspected::Missing);
    let mut release = request(&["claude-code"]);
    release.release = true;
    let done = w.setup.materialize(&release).unwrap().value;
    assert_eq!(done.status, "nothing");
    assert!(done.warnings[0].contains("nothing to release"));
    let applied = w
        .setup
        .materialize(&request(&["claude-code"]))
        .unwrap()
        .value;
    assert!(applied.created);
}

/// A target that is a file rather than a directory is refused.
#[test]
fn test_a_target_that_is_a_file_is_refused() {
    let w = world(CONFIG);
    w.store
        .state()
        .targets
        .insert("/p/out".to_string(), Inspected::Other);
    assert!(matches!(
        w.setup.materialize(&request(&["claude-code"])),
        Err(SetupError::TargetNotDirectory { .. })
    ));
}

/// A request that is incoherent (a release with profiles, a destination on a non-context kind or a
/// release, one kind named twice) is refused before anything is written.
#[test]
fn test_an_incoherent_request_is_refused_before_anything_is_written() {
    let w = world(CONFIG);
    let bad = |surfaces: &[&str], release: bool, profiles: &[&str]| {
        let mut r = request(&["claude-code"]);
        r.release = release;
        r.profiles = profiles.iter().map(ToString::to_string).collect();
        r.surfaces = surfaces
            .iter()
            .map(|s| SurfaceSpec::parse(s).unwrap())
            .collect();
        let err = w.setup.materialize(&r).unwrap_err();
        assert!(matches!(err, SetupError::Request { .. }), "{err:?}");
    };
    bad(&[], true, &["dev"]);
    bad(&["commands:x.md"], false, &[]);
    bad(&["context:x.md"], true, &[]);
    bad(&["context", "context:x.md"], false, &[]);
    assert!(w.store.state().log.is_empty());
}

/// A surface spec is a kind with an optional destination, and the retired KIND=MECHANISM spelling
/// is no kind.
#[test]
fn test_a_surface_spec_is_kind_and_destination() {
    let spec = SurfaceSpec::parse("context:docs/AGENTS.md").unwrap();
    assert_eq!(
        (spec.kind, spec.dest.as_str()),
        (Kind::Context, "docs/AGENTS.md")
    );
    // The retired `KIND=MECHANISM` spelling is no kind.
    for text in ["nothing", "context=file", "context=file:docs/AGENTS.md"] {
        assert!(
            matches!(SurfaceSpec::parse(text), Err(SetupError::Request { .. })),
            "{text}"
        );
    }
}

/// The context is written to the destination the request asked for, resolved under the target.
#[test]
fn test_the_context_goes_to_the_destination_asked_for() {
    let w = world(CONFIG);
    let mut r = request(&["claude-code"]);
    r.surfaces = vec![SurfaceSpec::parse("context:docs/AGENTS.md").unwrap()];
    let done = w.setup.materialize(&r).unwrap().value;
    assert_eq!(
        outcome(&done, "claude-code").context_file,
        "/p/out/docs/AGENTS.md"
    );
}

/// ctxloom's own isolation fragment is always in the context, so a project with nothing else still
/// writes a context.
#[test]
fn test_ctxloom_own_fragment_keeps_an_empty_project_from_assembling_to_nothing() {
    let w = world("schema_version: 8\n");
    let mut r = request(&["claude-code"]);
    r.surfaces = vec![SurfaceSpec::parse("context").unwrap()];
    let done = w.setup.materialize(&r).unwrap().value;
    assert_eq!(outcome(&done, "claude-code").wrote, vec!["context"]);
    let state = w.store.state();
    let Some(claims) = state
        .claims
        .get(&("claude-code".to_string(), Kind::Context))
    else {
        panic!()
    };
    let surface_ports::Claim::Section { text, .. } = &claims[0] else {
        panic!()
    };
    assert!(text.contains("Isolation: specify both axes"));
}

/// A fatal finding refuses the delivery with the fatal-findings exit before anything is written,
/// and the degraded flag waives it.
#[test]
fn test_a_fatal_finding_refuses_the_delivery_unless_degraded() {
    let w = world(CONFIG);
    let mut r = request(&["claude-code"]);
    r.profiles = vec!["broken".to_string()];
    let err = w.setup.materialize(&r).unwrap_err();
    assert!(matches!(err, SetupError::Refused { .. }), "{err:?}");
    assert_eq!(err.exit(), Exit::FATAL_FINDINGS);
    assert!(w.store.state().log.is_empty(), "nothing was written");
    r.flags = Flags {
        degraded: true,
        ..Flags::default()
    };
    assert_eq!(w.setup.materialize(&r).unwrap().value.status, "applied");
}

mod pinned {
    use surface_ports::EngineSurfaces;

    use super::*;
    use crate::fakes::{world, world_of, Engine, Wire, World, CONFIG as CONFIG_DEV};

    fn mock_only() -> Vec<Box<dyn EngineSurfaces>> {
        vec![Box::new(Engine {
            name: "mock",
            kinds: vec![Kind::Context],
            wire: Wire,
            rides_launch: false,
            launch_kinds: Vec::new(),
            hook_losses: Vec::new(),
        })]
    }

    fn named(done: &MaterializeResult) -> Vec<String> {
        outcome(done, "mock")
            .not_carried
            .iter()
            .map(|n| n.surface.clone())
            .collect()
    }

    /// A project whose only bundle is bare, under `config`.
    fn bare(config: &'static str, profile: &'static str) -> World {
        world_of(
            config,
            vec![(
                "project",
                vec![
                    ("bundle.yaml", "schema_version: 4\nversion: 1.0.0\n"),
                    ("fragments/f.md", "BODY"),
                    ("profiles/dev.yaml", profile),
                ],
            )],
            mock_only(),
        )
    }

    const CFG: &str = "schema_version: 8\nagents:\n  default:\n    engine: mock\n    profiles: [dev]\ndefault_agent: default\n";
    const CFG_NO_HUD: &str = "schema_version: 8\nconfig:\n  statusline: none\nagents:\n  default:\n    engine: mock\n    profiles: [dev]\ndefault_agent: default\n";

    /// For an engine carrying only context, a bare project names only settings and hooks as not
    /// carried, since ctxloom's own hooks and the HUD always ride.
    #[test]
    fn a_bare_project_names_only_what_it_carries_items_for() {
        // ctxloom's own hooks always ride; the HUD is on by default.
        let done = bare(CFG, "bundles: []\n")
            .setup
            .materialize(&request(&["mock"]))
            .unwrap()
            .value;
        assert_eq!(named(&done), ["settings", "hooks"]);
    }

    /// Settings are named as not carried when either the HUD is on or tools are denied, and not
    /// when neither applies.
    #[test]
    fn settings_are_named_for_either_the_hud_or_denied_tools_alone() {
        let neither = bare(CFG_NO_HUD, "bundles: []\n")
            .setup
            .materialize(&request(&["mock"]))
            .unwrap()
            .value;
        assert_eq!(named(&neither), ["hooks"]);
        let denied = bare(CFG_NO_HUD, "bundles: []\ndeny_tools: [Bash]\n")
            .setup
            .materialize(&request(&["mock"]))
            .unwrap()
            .value;
        assert_eq!(named(&denied), ["settings", "hooks"]);
    }

    /// MCP, commands and skills are named as not carried when the project has items for them.
    #[test]
    fn mcp_commands_and_skills_are_named_when_the_project_has_them() {
        let done = world(CONFIG_DEV)
            .setup
            .materialize(&request(&["mock"]))
            .unwrap()
            .value;
        let names = named(&done);
        for kind in ["mcp", "settings", "hooks", "commands", "skills"] {
            assert!(names.contains(&kind.to_string()), "{kind}: {names:?}");
        }
    }

    fn riding() -> Vec<Box<dyn EngineSurfaces>> {
        vec![
            Box::new(Engine {
                name: "rides",
                kinds: Kind::ALL.to_vec(),
                wire: Wire,
                rides_launch: true,
                launch_kinds: Vec::new(),
                hook_losses: Vec::new(),
            }),
            Box::new(Engine::all("stays")),
        ]
    }

    fn wrote(done: &MaterializeResult, engine: &str) -> Vec<String> {
        outcome(done, engine).wrote
    }

    /// Leaving the launch context drops the context only for engines whose launch carries it, while
    /// their other kinds and other engines are unaffected.
    #[test]
    fn leaving_the_launch_context_drops_context_only_for_engines_that_ride_it() {
        let w = world_of(CONFIG_DEV, crate::fakes::bundles(), riding());
        let mut r = request(&["rides", "stays"]);
        r.leave_launch_context = true;
        let done = w.setup.materialize(&r).unwrap().value;
        assert!(!wrote(&done, "rides").contains(&"context".to_string()));
        assert!(wrote(&done, "rides").contains(&"hooks".to_string()));
        assert!(wrote(&done, "stays").contains(&"context".to_string()));
    }

    fn released(done: &MaterializeResult, engine: &str) -> Vec<String> {
        outcome(done, engine).released
    }

    /// A refresh gives back at rest every kind the engine's launch carries itself, delivers the
    /// kinds it does not, and leaves the context.
    #[test]
    fn a_refresh_gives_back_every_kind_the_launch_carries() {
        let engines: Vec<Box<dyn EngineSurfaces>> = vec![Box::new(Engine {
            name: "carries",
            kinds: Kind::ALL.to_vec(),
            wire: Wire,
            rides_launch: true,
            launch_kinds: vec![Kind::Hooks, Kind::Settings, Kind::Commands],
            hook_losses: Vec::new(),
        })];
        let w = world_of(CONFIG_DEV, crate::fakes::bundles(), engines);
        let mut r = request(&["carries"]);
        r.leave_launch_context = true;
        let done = w.setup.materialize(&r).unwrap().value;
        let gave_back = released(&done, "carries");
        for kind in ["hooks", "settings", "commands"] {
            assert!(
                gave_back.contains(&kind.to_string()),
                "{kind}: {gave_back:?}"
            );
            assert!(
                !wrote(&done, "carries").contains(&kind.to_string()),
                "{kind}"
            );
        }
        assert!(wrote(&done, "carries").contains(&"skills".to_string()));
        assert!(!wrote(&done, "carries").contains(&"context".to_string()));
        assert!(
            !gave_back.contains(&"context".to_string()),
            "the context is left"
        );
    }

    /// An explicit materialize, as opposed to a refresh, still delivers what the launch carries,
    /// because it was asked for.
    #[test]
    fn an_explicit_materialize_still_delivers_what_the_launch_carries() {
        let engines: Vec<Box<dyn EngineSurfaces>> = vec![Box::new(Engine {
            name: "carries",
            kinds: Kind::ALL.to_vec(),
            wire: Wire,
            rides_launch: true,
            launch_kinds: Kind::ALL.to_vec(),
            hook_losses: Vec::new(),
        })];
        let w = world_of(CONFIG_DEV, crate::fakes::bundles(), engines);
        let done = w.setup.materialize(&request(&["carries"])).unwrap().value;
        assert!(wrote(&done, "carries").contains(&"hooks".to_string()));
    }

    /// An engine that rides the launch still gets the context unless the request asks to leave it.
    #[test]
    fn an_engine_that_rides_the_launch_still_gets_context_unless_asked_not_to() {
        let w = world_of(CONFIG_DEV, crate::fakes::bundles(), riding());
        let done = w.setup.materialize(&request(&["rides"])).unwrap().value;
        assert!(wrote(&done, "rides").contains(&"context".to_string()));
    }

    /// The result names the profiles delivered, defaulting to the configured ones, and a release
    /// names none.
    #[test]
    fn the_result_names_the_profiles_delivered_and_the_release_none() {
        let w = world(CONFIG_DEV);
        let done = w.setup.materialize(&request(&["mock"])).unwrap().value;
        assert_eq!(done.profiles, ["dev"]);
        let mut named = request(&["mock"]);
        named.profiles = vec!["dev".to_string()];
        assert_eq!(w.setup.materialize(&named).unwrap().value.profiles, ["dev"]);
        let mut release = request(&["mock"]);
        release.release = true;
        let released = w.setup.materialize(&release).unwrap().value;
        assert!(released.profiles.is_empty());
        assert_eq!(released.engines[0].engine, "mock");
    }

    /// Only a real delivery to a missing target creates it; a dry run does not and an existing
    /// target is never reported created.
    #[test]
    fn only_a_delivery_to_a_missing_target_creates_it() {
        let w = world(CONFIG_DEV);
        w.store
            .state()
            .targets
            .insert("/p/out".into(), Inspected::Missing);
        let mut dry = request(&["mock"]);
        dry.dry_run = true;
        assert!(!w.setup.materialize(&dry).unwrap().value.created);
        assert!(
            w.setup
                .materialize(&request(&["mock"]))
                .unwrap()
                .value
                .created
        );
        let existing = world(CONFIG_DEV);
        assert!(
            !existing
                .setup
                .materialize(&request(&["mock"]))
                .unwrap()
                .value
                .created
        );
    }

    /// A delivered kind is reported written even when unchanged, while a dry run reports it only
    /// when it would change.
    #[test]
    fn a_kind_is_written_when_delivered_and_in_a_dry_run_only_when_it_would_change() {
        let w = world(CONFIG_DEV);
        w.setup.materialize(&request(&["mock"])).unwrap();
        // Delivered again unchanged: still written.
        let again = w.setup.materialize(&request(&["mock"])).unwrap().value;
        assert_eq!(wrote(&again, "mock"), ["context"]);
        // A dry run of the same: nothing would change.
        let mut dry = request(&["mock"]);
        dry.dry_run = true;
        let planned = w.setup.materialize(&dry).unwrap().value;
        assert!(wrote(&planned, "mock").is_empty(), "{planned:?}");
    }

    /// A refusal over a fatal finding names the finding in the refusal.
    #[test]
    fn a_refusal_over_a_finding_names_the_finding() {
        let w = world(CONFIG_DEV);
        let mut r = request(&["claude-code"]);
        r.profiles = vec!["broken".to_string()];
        let SetupError::Refused { findings } = w.setup.materialize(&r).unwrap_err() else {
            panic!("refused")
        };
        assert!(
            findings.contains("failed to load bundle \"absent\""),
            "{findings}"
        );
    }

    /// One engine failing of two leaves the other applied and the overall status partial.
    #[test]
    fn one_engine_failing_of_two_is_partial() {
        let w = world(CONFIG_DEV);
        w.store.state().refuse_path = Some("claude-code/settings".to_string());
        let done = w
            .setup
            .materialize(&request(&["claude-code", "mock"]))
            .unwrap()
            .value;
        assert_eq!(done.failures.len(), 1);
        assert_eq!(done.status, "partial");
    }
}

// materialize_loss_report_test.go: an engine that carries hooks but has no
// native form for an event the profile configures names that event and why;
// an event the profile does not configure costs nothing and is not named.
mod hook_losses {
    use surface_ports::EngineSurfaces;

    use super::*;
    use crate::fakes::{bundles, world_of, Engine, Wire};

    fn lossy(events: &[&str]) -> Box<dyn EngineSurfaces> {
        Box::new(Engine {
            name: "lossy",
            kinds: Kind::ALL.to_vec(),
            wire: Wire,
            rides_launch: false,
            launch_kinds: Vec::new(),
            hook_losses: events
                .iter()
                .map(|e| (e.to_string(), format!("lossy has no native {e} event")))
                .collect(),
        })
    }

    fn with_team_hook() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
        let mut all = bundles();
        let demo = &mut all[0].1;
        demo.push((
            "hooks/session_start/guard.yaml",
            "type: command\ncommand: echo guard\n",
        ));
        all
    }

    fn lost(done: &MaterializeResult) -> Vec<(String, String)> {
        outcome(done, "lossy")
            .not_carried
            .into_iter()
            .map(|n| (n.surface, n.reason))
            .collect()
    }

    /// A hook event the profile configures but the engine has no native form for is named with its
    /// reason, while an unconfigured lost event costs nothing and the hooks are still written.
    #[test]
    fn a_configured_event_the_engine_cannot_fire_is_named_with_its_reason() {
        let w = world_of(
            CONFIG,
            with_team_hook(),
            vec![lossy(&["session_start", "session_end"])],
        );
        let done = w.setup.materialize(&request(&["lossy"])).unwrap().value;
        assert_eq!(
            lost(&done),
            [(
                "hooks".to_string(),
                "lossy has no native session_start event".to_string()
            )],
            "session_end is not configured, so it is not a loss"
        );
        assert!(outcome(&done, "lossy").wrote.contains(&"hooks".to_string()));
    }

    /// ctxloom's own callbacks that an engine cannot fire are not reported as the team's loss.
    #[test]
    fn ctxloom_own_callbacks_are_not_the_teams_loss() {
        let w = world_of(CONFIG, bundles(), vec![lossy(&["session_start"])]);
        let done = w.setup.materialize(&request(&["lossy"])).unwrap().value;
        assert_eq!(lost(&done), []);
    }

    /// No hook loss is named when hooks are not among the surfaces asked for or are being released.
    #[test]
    fn nothing_is_named_when_hooks_are_not_asked_for_or_are_released() {
        let w = world_of(CONFIG, with_team_hook(), vec![lossy(&["session_start"])]);
        let mut only_context = request(&["lossy"]);
        only_context.surfaces = vec![SurfaceSpec::parse("context").unwrap()];
        assert_eq!(lost(&w.setup.materialize(&only_context).unwrap().value), []);
        let mut release = request(&["lossy"]);
        release.release = true;
        assert_eq!(lost(&w.setup.materialize(&release).unwrap().value), []);
    }

    /// An engine that carries no hooks at all is reported only the ordinary not-carried way, never
    /// as a hook-event loss.
    #[test]
    fn an_engine_with_no_hooks_at_all_is_reported_the_ordinary_way_only() {
        let w = world_of(
            CONFIG,
            with_team_hook(),
            vec![Box::new(Engine {
                name: "lossy",
                kinds: vec![Kind::Context],
                wire: Wire,
                rides_launch: false,
                launch_kinds: Vec::new(),
                hook_losses: vec![("session_start".into(), "x".into())],
            })],
        );
        let done = w.setup.materialize(&request(&["lossy"])).unwrap().value;
        let reasons: Vec<String> = outcome(&done, "lossy")
            .not_carried
            .into_iter()
            .filter(|n| n.surface == "hooks")
            .map(|n| n.reason)
            .collect();
        assert_eq!(reasons, ["lossy declares no approach for it"]);
    }
}
