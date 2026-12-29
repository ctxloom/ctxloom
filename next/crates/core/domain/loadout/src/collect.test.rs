use super::*;
use crate::input::{Ask, Bundle, DistilledForm, Piece};
use crate::item::{Kind, Reason, State};
use crate::order::by_tag_single_bundle;

fn piece(name: &str) -> Piece {
    Piece {
        name: name.to_owned(),
        id: format!("id-of-{name}"),
        ..Piece::default()
    }
}

fn tagged(name: &str, tag: &str) -> Piece {
    Piece {
        tags: vec![tag.to_owned()],
        ..piece(name)
    }
}

fn bundle(reference: &str, fragments: &[Piece]) -> Bundle {
    Bundle {
        reference: reference.to_owned(),
        source: format!("source-of-{reference}"),
        fragments: fragments.to_vec(),
        ..Bundle::default()
    }
}

fn profile(name: &str, bundles: &[&str]) -> Profile {
    Profile {
        name: name.to_owned(),
        bundles: bundles.iter().map(|b| (*b).to_owned()).collect(),
        ..Profile::default()
    }
}

fn catalog(bundles: Vec<Bundle>) -> Catalog {
    Catalog {
        bundles,
        prefer_distilled: true,
        ..Catalog::default()
    }
}

fn run(catalog: &Catalog, profiles: &[Profile]) -> Loadout {
    collect(catalog, profiles, by_tag_single_bundle)
}

fn names(loadout: &Loadout, kind: Kind, state: State) -> Vec<String> {
    loadout
        .items
        .iter()
        .filter(|i| i.kind == kind && i.state == state)
        .map(|i| i.name.clone())
        .collect()
}

fn given(loadout: &Loadout, kind: Kind) -> Vec<String> {
    names(loadout, kind, State::Given)
}

/// A library with `house` (fragments naming, errors, testing; the server search) and `extra` (speed, which has the tag rust, and unused).
fn library() -> Catalog {
    let mut house = bundle(
        "house",
        &[piece("naming"), piece("errors"), piece("testing")],
    );
    house.servers = vec![piece("search")];
    catalog(vec![
        house,
        bundle("extra", &[tagged("speed", "rust"), piece("unused")]),
    ])
}

#[test]
fn bundles_single_items_tags_and_parents_all_count_and_nothing_comes_twice() {
    // `dev` has the parent `base` folded in: it names house, leaves out errors, names testing singly and the tag rust.
    let dev = Profile {
        fragments: vec![Ask::of("house", "testing")],
        tags: vec!["rust".to_owned()],
        leave_out_fragments: vec![Ask::of("house", "errors")],
        ..profile("dev", &["house"])
    };
    let got = run(&library(), &[dev]);
    assert_eq!(
        given(&got, Kind::Fragment),
        // `testing` is named singly and is also in the bundle the profile names: it stays among the bundle's, by name.
        ["speed", "naming", "testing"],
        "{got:?}"
    );
    assert_eq!(given(&got, Kind::Server), ["search"]);
    assert_eq!(names(&got, Kind::Fragment, State::LeftOut), ["errors"]);
    assert!(!got.items.iter().any(|i| i.name == "unused"));
}

#[test]
fn a_profile_leaves_out_only_what_it_brings_and_a_second_profile_may_give_it() {
    let lean = Profile {
        leave_out_fragments: vec![Ask::bare("errors")],
        leave_out_servers: vec![Ask::bare("search")],
        ..profile("lean", &["house"])
    };
    let full = profile("full", &["house"]);
    let alone = run(&library(), std::slice::from_ref(&lean));
    assert_eq!(names(&alone, Kind::Fragment, State::LeftOut), ["errors"]);
    assert_eq!(names(&alone, Kind::Server, State::LeftOut), ["search"]);
    let both = run(&library(), &[lean, full]);
    assert!(given(&both, Kind::Fragment).contains(&"errors".to_owned()));
    assert_eq!(given(&both, Kind::Server), ["search"]);
    assert!(
        names(&both, Kind::Fragment, State::LeftOut).is_empty(),
        "an item that another profile gives is not left out: {both:?}"
    );
}

#[test]
fn the_leaving_out_names_the_profile() {
    let lean = Profile {
        leave_out_fragments: vec![Ask::bare("errors")],
        ..profile("lean", &["house"])
    };
    let got = run(&library(), &[lean]);
    let errors = got
        .items
        .iter()
        .find(|i| i.name == "errors")
        .expect("errors");
    assert_eq!(
        errors.reason,
        Reason::LeftOutBy {
            profile: "lean".into()
        }
    );
}

fn with_commands() -> Catalog {
    let mut house = bundle("house", &[]);
    house.commands = vec![piece("build"), piece("deploy")];
    house.skills = vec![piece("review")];
    house.hooks = vec![piece("pre_shell/check")];
    let mut extra = bundle("extra", &[]);
    extra.commands = vec![piece("lint"), piece("format")];
    catalog(vec![house, extra])
}

#[test]
fn every_kind_of_item_is_collected_from_a_whole_bundle() {
    let got = run(&with_commands(), &[profile("p", &["house"])]);
    assert_eq!(given(&got, Kind::Command), ["build", "deploy"]);
    assert_eq!(given(&got, Kind::Skill), ["review"]);
    assert_eq!(given(&got, Kind::Hook), ["pre_shell/check"]);
}

#[test]
fn naming_single_commands_in_one_profile_limits_that_profile_only() {
    let picky = Profile {
        commands: vec![Ask::of("house", "build")],
        ..profile("picky", &["house"])
    };
    let plain = profile("plain", &["extra"]);
    let got = run(&with_commands(), &[picky, plain]);
    assert_eq!(given(&got, Kind::Command), ["build", "format", "lint"]);
    assert!(!given(&got, Kind::Command).contains(&"deploy".to_owned()));
}

#[test]
fn a_missing_fragment_bundle_or_parent_refuses_and_a_command_a_skill_or_a_tag_only_says() {
    let broken = Profile {
        missing_parents: vec!["gone-parent".to_owned()],
        fragments: vec![Ask::of("house", "gone-fragment")],
        commands: vec![Ask::of("house", "gone-command")],
        skills: vec![Ask::of("house", "gone-skill")],
        tags: vec!["nothing".to_owned()],
        ..profile("p", &["gone-bundle", "house"])
    };
    let got = run(&library(), &[broken]);
    let refusing: Vec<(Kind, &str)> = got
        .items
        .iter()
        .filter(|i| i.refuses())
        .map(|i| (i.kind, i.name.as_str()))
        .collect();
    assert_eq!(
        refusing,
        [
            (Kind::Profile, "gone-parent"),
            (Kind::Bundle, "gone-bundle"),
            (Kind::Fragment, "gone-fragment"),
        ],
        "{got:?}"
    );
    for (kind, name) in [
        (Kind::Command, "gone-command"),
        (Kind::Skill, "gone-skill"),
        (Kind::Tag, "nothing"),
    ] {
        let item = got
            .items
            .iter()
            .find(|i| i.kind == kind && i.name == name)
            .unwrap_or_else(|| panic!("{name} not said: {got:?}"));
        assert_eq!(item.state, State::Missing);
        assert!(!item.refuses() && item.is_said());
    }
}

#[test]
fn two_bundles_that_bring_a_server_of_one_name_refuse_and_the_first_holds_it() {
    let mut a = bundle("a", &[]);
    a.servers = vec![piece("search")];
    let mut b = bundle("b", &[]);
    b.servers = vec![piece("search")];
    let got = run(&catalog(vec![a, b]), &[profile("p", &["a", "b"])]);
    assert_eq!(given(&got, Kind::Server), ["search"]);
    let held = got
        .items
        .iter()
        .find(|i| i.state == State::Given && i.kind == Kind::Server)
        .expect("held");
    assert_eq!(held.bundle, "a");
    let refusing: Vec<&Item> = got.items.iter().filter(|i| i.refuses()).collect();
    assert_eq!(refusing.len(), 1, "{got:?}");
    assert_eq!(refusing[0].bundle, "b");
    assert_eq!(
        refusing[0].reason,
        Reason::Claimed {
            held_by: "a".into()
        }
    );
}

#[test]
fn the_order_is_tags_then_single_then_bundles_each_by_name_and_no_priority_counts() {
    let house = bundle("house", &[piece("omega"), piece("alpha"), piece("delta")]);
    let extra = bundle("extra", &[tagged("speed", "rust"), piece("zeta")]);
    let p = Profile {
        fragments: vec![Ask::of("extra", "zeta")],
        tags: vec!["rust".to_owned()],
        ..profile("p", &["house"])
    };
    let got = run(&catalog(vec![house, extra]), &[p]);
    assert_eq!(
        given(&got, Kind::Fragment),
        ["speed", "zeta", "alpha", "delta", "omega"]
    );
}

#[test]
fn an_item_reached_in_two_ways_is_given_once_and_naming_singly_what_a_bundle_brings_names_nothing_new(
) {
    let p = Profile {
        fragments: vec![Ask::of("house", "naming")],
        ..profile("p", &["house"])
    };
    let got = run(&library(), &[p]);
    let count = got.items.iter().filter(|i| i.name == "naming").count();
    assert_eq!(count, 1);
    // It stays among those of the bundle: by name with them, not ahead of them as a single one would be.
    let p = Profile {
        fragments: vec![Ask::of("house", "testing")],
        ..profile("p", &["house"])
    };
    let got = run(&library(), &[p]);
    assert_eq!(given(&got, Kind::Fragment), ["errors", "naming", "testing"]);
}

#[test]
fn the_sorting_function_handed_in_is_the_one_that_orders() {
    fn reversed(mut items: Vec<crate::order::Reached>) -> Vec<crate::order::Reached> {
        items.reverse();
        items
    }
    let got = collect(&library(), &[profile("p", &["house"])], reversed);
    // `collect` hands the function the given items in the order of their keys; the function alone decides the order they come out in.
    assert_eq!(given(&got, Kind::Fragment), ["testing", "naming", "errors"]);
}

fn distilled_library(fresh: bool) -> Catalog {
    let mut rules = piece("rules");
    rules.distilled = Some(DistilledForm { fresh });
    catalog(vec![bundle("house", &[rules])])
}

#[test]
fn a_distilled_form_is_given_only_while_it_was_made_from_the_text_as_it_is() {
    let p = profile("p", &["house"]);
    let fresh = run(&distilled_library(true), std::slice::from_ref(&p));
    assert!(fresh.distilled.contains("house#fragments/rules"));
    assert!(fresh.items.iter().all(|i| i.reason == Reason::None));
    let stale = run(&distilled_library(false), &[p]);
    assert!(stale.distilled.is_empty());
    let rules = stale
        .items
        .iter()
        .find(|i| i.name == "rules")
        .expect("rules");
    assert_eq!(
        (rules.state, &rules.reason),
        (State::Given, &Reason::DistilledOutOfDate)
    );
    assert!(rules.is_said() && !rules.refuses());
}

#[test]
fn the_words_that_are_stored_come_back_as_the_same_kind_state_and_reason() {
    for kind in [
        Kind::Fragment,
        Kind::Command,
        Kind::Skill,
        Kind::Server,
        Kind::Hook,
        Kind::Bundle,
        Kind::Profile,
        Kind::Tag,
        Kind::Companion,
    ] {
        assert_eq!(Kind::from_word(kind.word()), Some(kind));
    }
    for state in [
        State::Given,
        State::LeftOut,
        State::HeldBack,
        State::NotCarried,
        State::Missing,
    ] {
        assert_eq!(State::from_word(state.word()), Some(state));
    }
    for reason in [
        Reason::None,
        Reason::NotThere,
        Reason::NoCarrier,
        Reason::LeftOutBy {
            profile: "lean".into(),
        },
        Reason::Claimed {
            held_by: "a".into(),
        },
        Reason::DistilledOutOfDate,
        Reason::NoSuchMoment {
            moment: "tea_time".into(),
        },
        Reason::NoSuchTool { tool: "web".into() },
        Reason::ServerWithoutCommandOrUrl,
        Reason::ReplacedByOwn {
            name: "ctxloom".into(),
        },
        Reason::SecretMissing {
            name: "env.TOKEN".into(),
        },
        Reason::LeftOutByPerson,
        Reason::NameKept,
        Reason::CompanionNotInstalled,
        Reason::CompanionFailed,
        Reason::CompanionDidNotEnd,
        Reason::CompanionSilent,
        Reason::CompanionUnreadable,
        Reason::ProjectCannotSay,
    ] {
        assert_eq!(Reason::from_parts(reason.word(), reason.arg()), reason);
    }
}

#[test]
fn an_item_that_the_program_cannot_carry_says_why() {
    let item = |reason| Item {
        kind: Kind::Hook,
        name: "end/tidy".to_owned(),
        bundle: "house".to_owned(),
        source: "project".to_owned(),
        id: "x".to_owned(),
        state: State::NotCarried,
        reason,
    };
    let said = item(Reason::NoSuchMoment {
        moment: "tea_time".into(),
    })
    .say();
    assert!(
        said.contains("tea_time") && said.contains("cannot be carried"),
        "{said}"
    );
    assert!(item(Reason::NoSuchTool { tool: "web".into() })
        .say()
        .contains("web"));
    assert!(item(Reason::ServerWithoutCommandOrUrl)
        .say()
        .contains("neither a command to start nor a URL"));
    assert!(item(Reason::ReplacedByOwn {
        name: "ctxloom".into()
    })
    .say()
    .contains("ctxloom"));
    let missing = Item {
        state: State::Missing,
        ..item(Reason::SecretMissing {
            name: "env.TOKEN".into(),
        })
    };
    assert!(
        missing.say().contains("env.TOKEN") && missing.say().contains("secrets"),
        "{}",
        missing.say()
    );
    // A held back item says how it is let in.
    let held = Item {
        state: State::HeldBack,
        reason: Reason::None,
        ..item(Reason::None)
    };
    assert!(held.say().contains("project trust"), "{}", held.say());
}

/// `house` and a registered companion's bundle `bin-companion-acme`, which brings the fragments `tasks` and `notes` and a command.
fn with_companion() -> Catalog {
    let mut acme = bundle("bin-companion-acme", &[piece("tasks"), piece("notes")]);
    acme.commands = vec![piece("plan")];
    acme.hooks = vec![piece("pre_shell/guard")];
    catalog(vec![bundle("house", &[piece("errors")]), acme])
}

fn besides() -> Besides {
    Besides {
        registered: vec!["bin-companion-acme".to_owned()],
        ..Besides::default()
    }
}

fn run_with(catalog: &Catalog, profiles: &[Profile], besides: &Besides) -> Loadout {
    collect_with(catalog, profiles, besides, by_tag_single_bundle)
}

#[test]
fn a_registered_bundle_is_given_to_a_role_whose_profiles_do_not_name_it_and_is_placed_among_the_bundles_by_name(
) {
    let got = run_with(&with_companion(), &[profile("dev", &["house"])], &besides());
    // `errors` of house and `notes`, `tasks` of the companion: all bundle items, by name, whoever brought them.
    assert_eq!(
        given(&got, Kind::Fragment),
        ["errors", "notes", "tasks"],
        "{got:?}"
    );
    assert_eq!(given(&got, Kind::Hook), ["pre_shell/guard"]);
    let tasks = got.items.iter().find(|i| i.name == "tasks").expect("tasks");
    assert_eq!(tasks.bundle, "bin-companion-acme");
}

#[test]
fn a_role_with_no_profile_is_given_a_registered_bundle_too() {
    let got = run_with(&with_companion(), &[], &besides());
    assert_eq!(given(&got, Kind::Fragment), ["notes", "tasks"], "{got:?}");
}

#[test]
fn a_profile_that_picks_single_commands_does_not_limit_a_registered_bundle() {
    let picking = Profile {
        commands: vec![Ask::of("house", "build")],
        ..profile("dev", &["house"])
    };
    let mut library = with_companion();
    library.bundles[0].commands = vec![piece("build"), piece("deploy")];
    let got = run_with(&library, &[picking], &besides());
    assert_eq!(given(&got, Kind::Command), ["build", "plan"], "{got:?}");
}

#[test]
fn a_profile_leaves_out_a_single_item_of_a_registered_bundle_as_of_any_bundle() {
    let lean = Profile {
        leave_out_fragments: vec![Ask::of("bin-companion-acme", "tasks")],
        // An entry that finds nothing is no error.
        leave_out_servers: vec![Ask::of("house", "gone")],
        ..profile("dev", &["house"])
    };
    let got = run_with(&with_companion(), &[lean], &besides());
    assert_eq!(given(&got, Kind::Fragment), ["errors", "notes"], "{got:?}");
    assert_eq!(names(&got, Kind::Fragment, State::LeftOut), ["tasks"]);
    assert!(
        !got.items.iter().any(|i| i.state == State::Missing),
        "{got:?}"
    );
}

#[test]
fn the_persons_settings_leave_out_of_every_profile_and_say_so() {
    let two = [profile("a", &["house"]), profile("b", &["house"])];
    let mut mine = besides();
    mine.leave_out_fragments = vec![
        Ask::of("bin-companion-acme", "tasks"),
        // Names nothing: no error, no item.
        Ask::of("house", "gone"),
    ];
    let got = run_with(&with_companion(), &two, &mine);
    assert_eq!(given(&got, Kind::Fragment), ["errors", "notes"], "{got:?}");
    let tasks = got.items.iter().find(|i| i.name == "tasks").expect("tasks");
    assert_eq!(tasks.state, State::LeftOut);
    assert_eq!(tasks.reason, Reason::LeftOutByPerson);
    assert!(!got.items.iter().any(|i| i.name == "gone"), "{got:?}");
}

#[test]
fn a_bundle_whose_name_is_kept_is_given_to_nobody_and_a_profile_that_names_it_is_told_so() {
    let mut library = with_companion();
    library.bundles.remove(1);
    library.reserved = vec!["bin-companion-acme".to_owned()];
    let got = run(
        &library,
        &[profile("dev", &["house", "bin-companion-acme"])],
    );
    assert_eq!(given(&got, Kind::Fragment), ["errors"]);
    let kept = got
        .items
        .iter()
        .find(|i| i.kind == Kind::Bundle)
        .expect("the bundle is said");
    assert_eq!(
        (kept.state, &kept.reason),
        (State::Missing, &Reason::NameKept)
    );
    assert!(kept.say().contains("kept for companions"), "{}", kept.say());
    // Refused, like a bundle that is not there: `--degraded` goes on without it.
    assert!(kept.refuses());
}

#[test]
fn a_bundle_of_a_kept_name_that_is_not_there_at_all_is_told_as_a_kept_name_not_as_a_missing_bundle()
{
    // Refused when it is made by command, so it is not there; a profile still names it, and the name is what is to be said.
    let mut library = with_companion();
    library.bundles.remove(1);
    let got = run(
        &library,
        &[profile("dev", &["house", "bin-companion-acme"])],
    );
    let kept = got
        .items
        .iter()
        .find(|i| i.kind == Kind::Bundle)
        .expect("the bundle is said");
    assert_eq!(
        (kept.state, &kept.reason),
        (State::Missing, &Reason::NameKept)
    );
    assert!(kept.refuses());
}

#[test]
fn a_companion_that_could_not_be_had_is_said_and_refuses_nothing() {
    let item = |reason| Item {
        kind: Kind::Companion,
        name: "acme".to_owned(),
        bundle: String::new(),
        source: String::new(),
        id: String::new(),
        state: State::Missing,
        reason,
    };
    for (reason, why) in [
        (Reason::CompanionNotInstalled, "not installed"),
        (Reason::CompanionFailed, "ended with an error"),
        (Reason::CompanionDidNotEnd, "did not end in time"),
        (Reason::CompanionSilent, "printed nothing"),
        (Reason::CompanionUnreadable, "no loadout"),
    ] {
        let said = item(reason).say();
        assert!(said.contains("acme") && said.contains(why), "{said}");
        assert!(!item(Reason::CompanionSilent).refuses());
    }
}
