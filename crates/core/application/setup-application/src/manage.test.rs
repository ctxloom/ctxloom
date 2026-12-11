//! `manage` over in-memory ports (cli/manage.feature, j000100).

use client_args::Flags;
use surface_ports::Kind;

use super::*;
use crate::fakes::{world, CONFIG};

fn bare() -> crate::fakes::World {
    world(CONFIG)
}

/// Uninstall releases every claim of every engine and reports it released, while leaving the
/// project's own .ctxloom content.
#[test]
fn test_uninstall_releases_every_kind_of_every_engine_and_leaves_ctxloom() {
    let w = bare();
    w.setup
        .materialize(&crate::MaterializeRequest {
            target: Some("/p".into()),
            engines: vec!["claude-code".into(), "mock".into()],
            ..crate::MaterializeRequest::default()
        })
        .unwrap();
    assert!(!w.store.state().claims.is_empty());
    let report = w.setup.uninstall().unwrap();
    assert_eq!(report.backends, vec!["claude-code", "mock"]);
    assert_eq!(report.status, "released");
    assert!(report.note.contains(".ctxloom directory"));
    assert!(w.store.state().claims.is_empty());
}

/// Check reports every engine and the surfaces ctxloom has materialized in the working directory.
#[test]
fn test_check_reports_every_engine_and_what_ctxloom_has_materialized() {
    let w = bare();
    w.setup
        .materialize(&crate::MaterializeRequest {
            target: Some("/p".into()),
            engines: vec!["claude-code".into()],
            surfaces: vec![crate::SurfaceSpec::parse("context").unwrap()],
            ..crate::MaterializeRequest::default()
        })
        .unwrap();
    let report = w.setup.check(&Flags::default()).unwrap().value;
    assert_eq!(report.work_dir, "/p");
    assert!(report.manage_statusline);
    assert_eq!(report.backends.len(), 2);
    assert_eq!(report.backends[0].backend, "claude-code");
    assert_eq!(report.surfaces.len(), 1);
    assert_eq!(report.surfaces[0].route, Kind::Context.name());
}

/// Check names an export stale when the team's context has moved on from what was written and
/// current otherwise, and it writes nothing itself.
#[test]
fn test_check_names_an_export_the_context_moved_on_from_as_stale() {
    let w = bare();
    w.setup
        .materialize(&crate::MaterializeRequest {
            yes: true,
            engines: vec!["claude-code".into()],
            surfaces: vec![
                crate::SurfaceSpec::parse("context").unwrap(),
                crate::SurfaceSpec::parse("mcp").unwrap(),
            ],
            ..crate::MaterializeRequest::default()
        })
        .unwrap();
    let status = |w: &crate::fakes::World| -> Vec<(String, String)> {
        w.setup
            .check(&Flags::default())
            .unwrap()
            .value
            .surfaces
            .into_iter()
            .map(|s| (s.route, s.status))
            .collect()
    };
    assert_eq!(
        status(&w),
        [
            ("context".to_string(), "materialized".to_string()),
            ("mcp".to_string(), "materialized".to_string())
        ]
    );
    // The team's context moves on: what was exported is no longer what
    // materialize would write.
    {
        let mut state = w.store.state();
        let claims = state
            .claims
            .get_mut(&("claude-code".to_string(), Kind::Context))
            .expect("the context was exported");
        claims[0] = surface_ports::Claim::Section {
            path: claims[0].path().to_string(),
            text: "THE CONTEXT AS IT WAS LAST MONTH".to_string(),
        };
    }
    let log = w.store.state().log.len();
    assert_eq!(
        status(&w),
        [
            ("context".to_string(), "stale".to_string()),
            ("mcp".to_string(), "materialized".to_string())
        ]
    );
    assert!(
        w.store.state().log[log..]
            .iter()
            .all(|l| l.ends_with("dry=true")),
        "a check writes nothing: {:?}",
        w.store.state().log
    );
}

/// A hook listing for an unknown event is refused, while a known event with no hooks lists as
/// empty.
#[test]
fn test_an_unknown_event_is_refused_and_a_known_one_may_be_empty() {
    let w = bare();
    let err = w
        .setup
        .hooks_list(Some("pre_toll"), &[], &Flags::default())
        .unwrap_err();
    assert!(matches!(err, SetupError::UnknownEvent { ref event, .. } if event == "pre_toll"));
    let one = w
        .setup
        .hooks_list(Some("turn_end"), &[], &Flags::default())
        .unwrap()
        .value;
    assert_eq!(one.events.len(), 1);
    assert!(one.events[0].hooks.is_empty());
}

/// The hook list names every lifecycle event, with ctxloom's own callbacks among them.
#[test]
fn test_every_lifecycle_event_is_listed_with_ctxloom_own_callbacks() {
    let w = bare();
    let list = w
        .setup
        .hooks_list(None, &[], &Flags::default())
        .unwrap()
        .value;
    let names: Vec<&str> = list.events.iter().map(|e| e.event.as_str()).collect();
    assert!(names.contains(&"post_file_edit") && names.contains(&"session_start"));
    let start = list
        .events
        .iter()
        .find(|e| e.event == "session_start")
        .unwrap();
    assert_eq!(start.hooks[0].source_kind, "context");
    assert_eq!(start.hooks[0].args, vec!["hook", "session-start"]);
}

/// Disabling the statusline writes the choice to the project's config.
#[test]
fn test_the_statusline_choice_is_written_to_the_projects_config() {
    let w = bare();
    assert!(
        !w.setup
            .set_statusline(false, &Flags::default())
            .unwrap()
            .value
    );
    let config = w.mem.config(ctxloom_ports::Scope::Project).unwrap();
    assert!(config.contains("statusline: none"), "{config}");
}

/// Check says which engines carry their hooks at launch, so a project refresh that gave them back
/// at rest reads as wired at launch.
#[test]
fn test_check_says_which_engines_carry_their_hooks_at_launch() {
    let engines: Vec<Box<dyn surface_ports::EngineSurfaces>> = vec![
        Box::new(crate::fakes::Engine {
            launch_kinds: vec![Kind::Hooks],
            ..crate::fakes::Engine::all("claude-code")
        }),
        Box::new(crate::fakes::Engine::all("mock")),
    ];
    let w = crate::fakes::world_of("schema_version: 9\n", crate::fakes::bundles(), engines);
    let report = w.setup.check(&Flags::default()).unwrap().value;
    let at_launch: Vec<(String, bool)> = report
        .backends
        .iter()
        .map(|b| (b.backend.clone(), b.hooks_at_launch))
        .collect();
    assert_eq!(
        at_launch,
        [
            ("claude-code".to_string(), true),
            ("mock".to_string(), false)
        ]
    );
}

/// Check's dry run asks the store only about the kinds the export claimed, never a kind it did not
/// make.
#[test]
fn test_check_plans_only_the_kinds_the_export_claimed() {
    let w = bare();
    w.setup
        .materialize(&crate::MaterializeRequest {
            yes: true,
            engines: vec!["claude-code".into()],
            surfaces: vec![crate::SurfaceSpec::parse("mcp").unwrap()],
            ..crate::MaterializeRequest::default()
        })
        .unwrap();
    let log = w.store.state().log.len();
    w.setup.check(&Flags::default()).unwrap();
    assert_eq!(
        w.store.state().log[log..],
        ["deliver claude-code mcp dry=true".to_string()]
    );
}

/// Check plans with the command's own flags, so a config override that changes what materialize
/// would write makes the export stale.
#[test]
fn test_check_plans_with_the_commands_flags() {
    let w = bare();
    w.setup
        .materialize(&crate::MaterializeRequest {
            yes: true,
            engines: vec!["claude-code".into()],
            surfaces: vec![crate::SurfaceSpec::parse("context").unwrap()],
            ..crate::MaterializeRequest::default()
        })
        .unwrap();
    let status = |flags: &Flags| -> Vec<(String, String)> {
        w.setup
            .check(flags)
            .unwrap()
            .value
            .surfaces
            .into_iter()
            .map(|s| (s.route, s.status))
            .collect()
    };
    let word = |s: &str| vec![("context".to_string(), s.to_string())];
    assert_eq!(status(&Flags::default()), word("materialized"));
    let original = Flags {
        config_set: vec!["config.content_form=original".to_string()],
        ..Flags::default()
    };
    assert_eq!(status(&original), word("stale"));
}
