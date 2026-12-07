//! Noun routing follows what each crate declares.

use super::*;

fn noun(name: &'static str) -> Command {
    Command::new(name)
}

#[test]
fn test_declared_nouns_route_to_their_crates() {
    let owners = Owners::declared();
    for (name, route) in [
        ("container", Route::Container),
        ("session", Route::Sessions),
        ("hook", Route::Sessions),
        ("doctor", Route::Setup),
        ("init", Route::Setup),
        ("util", Route::Surface),
        ("remote", Route::Deps),
        ("deps", Route::Deps),
        ("bundle", Route::Library),
        ("profile", Route::Library),
        ("run", Route::Library),
    ] {
        assert_eq!(owners.route(name, false), route, "{name}");
    }
}

#[test]
fn test_a_bundle_verb_of_the_dependency_crate_routes_to_it() {
    assert_eq!(Owners::declared().route("bundle", true), Route::Deps);
}

#[test]
fn test_a_noun_a_crate_adds_is_routed_to_that_crate() {
    let owners = Owners::from_nouns(
        vec![noun("container")],
        vec![noun("session")],
        vec![noun("init")],
        vec![noun("util"), noun("fresh")],
        vec![noun("remote")],
    );
    assert_eq!(owners.route("fresh", false), Route::Surface);
}

#[test]
fn test_only_a_noun_a_crate_declares_is_routed_to_it() {
    // `clean` is a verb of `project`; setup-cli declares no `clean` noun.
    assert_eq!(Owners::declared().route("clean", false), Route::Library);
}
