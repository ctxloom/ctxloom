use super::*;

const NO_VERSION: &str = "sessions";

fn newer(refused: Result<Agreed, ApiRefusal>) -> v1::ClientRevisionNewer {
    refused
        .expect_err("refused")
        .refusal
        .to_msg::<v1::ClientRevisionNewer>()
        .expect("a ClientRevisionNewer")
}

fn unliftable(refused: Result<Agreed, ApiRefusal>) -> v1::ClientRevisionUnliftable {
    refused
        .expect_err("refused")
        .refusal
        .to_msg::<v1::ClientRevisionUnliftable>()
        .expect("a ClientRevisionUnliftable")
}

fn unoffered(refused: Result<Agreed, ApiRefusal>) -> v1::ClientRevisionUnoffered {
    refused
        .expect_err("refused")
        .refusal
        .to_msg::<v1::ClientRevisionUnoffered>()
        .expect("a ClientRevisionUnoffered")
}

fn offering(packages: &[&str]) -> String {
    packages.join(",")
}

#[test]
fn a_client_offering_what_this_build_offers_is_agreed_every_package() {
    let text = offer().text();
    let agreed = negotiate(&accepts(), Some(&text)).unwrap();
    assert_eq!(agreed.packages, offer());
    assert!(agreed.lifted.is_empty());
}

#[test]
fn what_a_build_offers_names_every_family_it_accepts_but_the_runners() {
    let mut named: Vec<String> = accepts()
        .into_iter()
        .map(|range| range.family)
        .filter(|family| family != RUNNER_FAMILY)
        .collect();
    named.sort();
    let mut offered: Vec<String> = offer()
        .iter()
        .map(|package| package.rsplit_once('.').unwrap().0.to_string())
        .collect();
    offered.sort();
    assert_eq!(named, offered);
    assert_eq!(named.len(), FAMILIES.len() - 1);
}

#[test]
fn an_offer_naming_a_newer_package_than_the_daemons_current_is_refused_naming_it() {
    let text = offering(&["ctxloom.v1", "ctxloom.sessions.v2"]);
    let refused = newer(negotiate(&accepts(), Some(&text)));
    assert_eq!(refused.package, "ctxloom.sessions.v2");
    assert_eq!(refused.current, 1);
    assert_eq!(
        refused.accepts,
        accepts(),
        "the refusal says what is accepted"
    );
}

#[test]
fn an_offer_below_the_floor_is_refused_naming_the_floor_and_what_is_accepted() {
    let accepting = vec![v1::PackageRange {
        family: "ctxloom".to_string(),
        floor: 2,
        current: 3,
    }];
    let refused = unliftable(negotiate(&accepting, Some("ctxloom.v1")));
    assert_eq!(refused.package, "ctxloom.v1");
    assert_eq!(refused.floor, 2);
    assert_eq!(refused.accepts, accepting);
}

#[test]
fn an_offer_with_no_daemon_api_is_refused_as_below_the_floor() {
    let refused = unliftable(negotiate(&accepts(), Some("ctxloom.sessions.v1")));
    assert_eq!(refused.package, "ctxloom.v1");
    assert_eq!(refused.floor, 1);
}

#[test]
fn a_family_the_daemon_does_not_know_is_a_newer_package_of_current_zero() {
    let text = offering(&["ctxloom.v1", "ctxloom.future.v1"]);
    let refused = newer(negotiate(&accepts(), Some(&text)));
    assert_eq!(refused.package, "ctxloom.future.v1");
    assert_eq!(refused.current, 0);
}

#[test]
fn no_offer_is_refused_naming_what_is_accepted() {
    for absent in [None, Some(""), Some("  ")] {
        let refused = unoffered(negotiate(&accepts(), absent));
        assert_eq!(refused.offered, absent.unwrap_or_default());
        assert_eq!(refused.accepts, accepts());
    }
}

#[test]
fn an_offer_that_does_not_read_is_refused_as_unoffered_with_its_text() {
    for text in [NO_VERSION, "ctxloom.v1,ctxloom.v2"] {
        let refused = unoffered(negotiate(&accepts(), Some(text)));
        assert_eq!(refused.offered, text);
    }
}

#[test]
fn an_editor_offering_the_daemon_api_alone_is_agreed_it() {
    let agreed = negotiate(&accepts(), Some("ctxloom.v1")).unwrap();
    assert_eq!(agreed.packages, Packages::of(["ctxloom.v1"]));
}

#[test]
fn the_agreement_lists_the_packages_in_the_family_table_order() {
    let text = offering(&["ctxloom.trust.v1", "ctxloom.v1", "ctxloom.approvals.v1"]);
    let agreed = negotiate(&accepts(), Some(&text)).unwrap();
    assert_eq!(
        agreed.packages.text(),
        "ctxloom.v1,ctxloom.approvals.v1,ctxloom.trust.v1"
    );
}

#[test]
fn a_package_below_current_and_at_the_floor_is_agreed_and_named_as_lifted() {
    let accepting = vec![
        v1::PackageRange {
            family: "ctxloom".to_string(),
            floor: 1,
            current: 1,
        },
        v1::PackageRange {
            family: "ctxloom.sessions".to_string(),
            floor: 1,
            current: 2,
        },
    ];
    let agreed = negotiate(&accepting, Some("ctxloom.v1,ctxloom.sessions.v1")).unwrap();
    assert_eq!(agreed.lifted, ["ctxloom.sessions.v1"]);
    let said = agreed.said().expect("a lift is said");
    assert!(said.contains("ctxloom.sessions.v1"), "{said}");
    let own = negotiate(&accepts(), Some(&offer().text())).unwrap();
    assert_eq!(
        own.said(),
        None,
        "a client of the current revision says nothing"
    );
}

/// A call on the runner protocol's control stream.
const RUNNER_ATTACH: &str = "/ctxloom.runner.v1.RunnerService/Attach";

/// What a daemon built before the runner family existed accepts: this
/// build's families, the runner's left out.
fn before_runners() -> Vec<v1::PackageRange> {
    accepts()
        .into_iter()
        .filter(|range| range.family != RUNNER_FAMILY)
        .collect()
}

fn call_unoffered(refused: Result<Agreed, ApiRefusal>) -> v1::CallPackageUnoffered {
    refused
        .expect_err("refused")
        .refusal
        .to_msg::<v1::CallPackageUnoffered>()
        .expect("a CallPackageUnoffered")
}

#[test]
fn the_shared_offer_never_names_the_runner_family() {
    assert!(
        offer().of_family(RUNNER_FAMILY).is_empty(),
        "an old daemon would refuse every client offering it: {}",
        offer().text()
    );
    let agreed = negotiate(&before_runners(), Some(&offer().text())).unwrap();
    assert_eq!(
        agreed.packages,
        offer(),
        "an old daemon agrees to a new client"
    );
}

#[test]
fn a_runner_offers_its_families_alone_the_runner_protocol_first_among_them() {
    assert_eq!(
        runner_offer().text(),
        "ctxloom.v2,ctxloom.runner.v1,ctxloom.runs.v1,ctxloom.sessions.v1"
    );
}

#[test]
fn a_runner_offering_only_its_families_is_agreed_on_its_control_stream() {
    let agreed = negotiate_call(&accepts(), Some(&runner_offer().text()), RUNNER_ATTACH).unwrap();
    assert_eq!(agreed.packages, runner_offer());
    assert!(agreed.lifted.is_empty());
}

#[test]
fn a_runner_offering_only_its_families_is_agreed_on_the_daemon_api() {
    let path = "/ctxloom.v2.CtxloomService/GetSession";
    let agreed = negotiate_call(&accepts(), Some(&runner_offer().text()), path).unwrap();
    assert_eq!(agreed.packages, runner_offer());
}

#[test]
fn a_call_on_the_runner_protocol_without_offering_it_is_refused_call_package_unoffered() {
    let refused = call_unoffered(negotiate_call(
        &accepts(),
        Some(&offer().text()),
        RUNNER_ATTACH,
    ));
    assert_eq!(refused.package, "ctxloom.runner.v1");
    assert!(refused.agreed.is_empty(), "{:?}", refused.agreed);
    assert_eq!(refused.accepts, accepts());
}

#[test]
fn a_runner_call_on_another_version_of_its_protocol_is_refused_naming_what_was_agreed() {
    let path = "/ctxloom.runner.v2.RunnerService/Attach";
    let accepting = vec![
        v1::PackageRange {
            family: "ctxloom".to_string(),
            floor: 1,
            current: 2,
        },
        v1::PackageRange {
            family: RUNNER_FAMILY.to_string(),
            floor: 1,
            current: 2,
        },
    ];
    let offered = "ctxloom.v2,ctxloom.runner.v1";
    let refused = call_unoffered(negotiate_call(&accepting, Some(offered), path));
    assert_eq!(refused.package, "ctxloom.runner.v2");
    assert_eq!(refused.agreed, ["ctxloom.runner.v1"]);
}

#[test]
fn an_old_daemon_answers_a_runners_offer_as_a_newer_package_it_does_not_know() {
    let refused = newer(negotiate_call(
        &before_runners(),
        Some(&runner_offer().text()),
        RUNNER_ATTACH,
    ));
    assert_eq!(refused.package, "ctxloom.runner.v1");
    assert_eq!(refused.current, 0);
}

#[test]
fn a_runner_reads_an_old_daemons_refusal_as_not_yet() {
    let refused = negotiate_call(
        &before_runners(),
        Some(&runner_offer().text()),
        RUNNER_ATTACH,
    )
    .expect_err("an old daemon refuses");
    let read = crate::rejection_of(&refused.refusal).expect("a typed refusal");
    assert_eq!(runner_reads(&read), Some(RunnerOfferRead::NotYet));
}

#[test]
fn a_runner_reads_a_daemon_past_its_floor_as_unliftable() {
    let accepting: Vec<v1::PackageRange> = accepts()
        .into_iter()
        .map(|range| match range.family == RUNNER_FAMILY {
            true => v1::PackageRange {
                floor: 2,
                current: 2,
                ..range
            },
            false => range,
        })
        .collect();
    let refused = negotiate_call(&accepting, Some(&runner_offer().text()), RUNNER_ATTACH)
        .expect_err("a daemon past the runner's floor refuses");
    let read = crate::rejection_of(&refused.refusal).expect("a typed refusal");
    assert_eq!(runner_reads(&read), Some(RunnerOfferRead::Unliftable));
}

#[test]
fn a_runner_reads_a_refusal_that_is_not_about_its_offer_as_none() {
    let refused =
        negotiate_call(&accepts(), Some(&offer().text()), RUNNER_ATTACH).expect_err("refused");
    let read = crate::rejection_of(&refused.refusal).expect("a typed refusal");
    assert_eq!(runner_reads(&read), None);
}
