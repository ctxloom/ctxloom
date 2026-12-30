//! A role whose profile has a pulled parent profile and a pulled bundle, in a project as today's ctxloom leaves it (`lock.yaml`, and
//! `cache/bundles/...` with `.identity`): `role show`, a one-off request with the stand-in agent and a worker at the terminal are each
//! given the text of the pulled bundles. A pinned bundle that is not on the machine refuses the start and names `ctxloom deps pull`.
//! Nothing is fetched: the test has no network, and the program asks for none.
#![cfg(feature = "test-support")]

use next_acceptance::library_fixture::Fixture;
use next_acceptance::world::World;

const AGENT: &str = "one-off";
const WORKER: &str = "brisk-copper-moth";

/// A world whose role `scribe` has a profile with a pulled parent profile (which names a pulled bundle) and a pulled bundle of its own.
fn world() -> World {
    world_with(&[])
}

/// As [`world`]; the bundles `gone` are pinned in the lock and are not on the machine.
fn world_with(gone: &[&str]) -> World {
    let mut world = World::new();
    world.d.library.not_on_the_machine = gone.iter().map(|g| (*g).to_owned()).collect();
    let base = Fixture::pulled_ref("base");
    let extra = Fixture::pulled_ref("extra");
    world.d.library.fragment("house", "naming", "NAMING-OWN");
    world.d.library.pulled_file(
        "base",
        "profiles/base.yaml",
        &format!("bundles: [{base}]\n"),
    );
    world
        .d
        .library
        .pulled_file("base", "fragments/manners.md", "MANNERS-PULLED\n");
    world
        .d
        .library
        .pulled_file("extra", "fragments/extra.md", "EXTRA-PULLED\n");
    world.d.library.profiles.push((
        "writing".to_owned(),
        format!("bundles: [house, {extra}]\nparents: [{base}@branch:main#profiles/base]\n"),
    ));
    world
        .d
        .library
        .role_profiles
        .push(("scribe".to_owned(), vec!["writing".to_owned()]));
    world.d.library.role("scribe", &[]);
    world.d.ensure_project();
    world.role("scribe");
    world.d.library_roles.push("scribe".to_owned());
    world.d.library.write(&world.d.project);
    world
}

fn has_the_text(text: &str) {
    for body in ["NAMING-OWN", "MANNERS-PULLED", "EXTRA-PULLED"] {
        assert!(text.contains(body), "{body} in {text}");
    }
}

#[test]
fn role_show_lists_the_fragments_of_the_pulled_bundles() {
    let mut world = world();
    world
        .cmd("ctxloom role show scribe --format json")
        .expect("ran");
    let ran = world.last().expect("ran").clone();
    assert!(ran.succeeded(), "{}", ran.said());
    for name in ["naming", "manners", "extra"] {
        assert!(ran.stdout.contains(name), "{name} in {}", ran.stdout);
    }
}

#[test]
fn a_one_off_request_gives_the_agent_the_text_of_the_pulled_bundles() {
    let mut world = world();
    world
        .start_cmd(r#"ctxloom run scribe --one-shot "check the tests""#)
        .expect("started");
    let ran = world.started[0].wait();
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    let given = world
        .runs_of(AGENT)
        .last()
        .map(|run| run.guidance.join("\n"))
        .unwrap_or_default();
    has_the_text(&given);
}

#[test]
fn a_worker_at_the_terminal_is_given_the_text_of_the_pulled_bundles() {
    let mut world = world();
    world.start_own(WORKER, "scribe").expect("a worker");
    let given = world
        .runs_of(WORKER)
        .last()
        .map(|run| run.guidance.join("\n"))
        .unwrap_or_default();
    has_the_text(&given);
}

#[test]
fn a_pinned_bundle_that_is_not_on_the_machine_refuses_the_start_and_names_deps_pull() {
    let mut world = world_with(&["extra"]);
    world
        .start_cmd(r#"ctxloom run scribe --one-shot "check the tests""#)
        .expect("started");
    let ran = world.started[0].wait();
    assert_ne!(ran.code, Some(0), "{}", ran.said());
    assert!(ran.said().contains("ctxloom deps pull"), "{}", ran.said());
}
