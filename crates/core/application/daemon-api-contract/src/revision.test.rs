use super::*;

fn newer(refused: Result<Vec<String>, ApiRefusal>) -> v1::ClientRevisionNewer {
    refused
        .expect_err("refused")
        .refusal
        .to_msg::<v1::ClientRevisionNewer>()
        .expect("a ClientRevisionNewer")
}

fn unliftable(refused: Result<Vec<String>, ApiRefusal>) -> v1::ClientRevisionUnliftable {
    refused
        .expect_err("refused")
        .refusal
        .to_msg::<v1::ClientRevisionUnliftable>()
        .expect("a ClientRevisionUnliftable")
}

#[test]
fn a_client_speaking_what_this_build_speaks_is_admitted() {
    assert!(admit(&accepts(), &speaks()).is_ok());
}

#[test]
fn what_a_build_speaks_names_every_family_it_accepts() {
    let mut named: Vec<String> = accepts().into_iter().map(|range| range.family).collect();
    named.sort();
    let mut spoken: Vec<String> = speaks()
        .iter()
        .map(|package| package.rsplit_once('.').unwrap().0.to_string())
        .collect();
    spoken.sort();
    assert_eq!(named, spoken);
    assert_eq!(named.len(), FAMILIES.len());
}

#[test]
fn a_client_speaking_a_newer_package_than_the_daemons_current_is_refused_naming_it() {
    let mut speaking = speaks();
    speaking.retain(|package| package != "ctxloom.sessions.v1");
    speaking.push("ctxloom.sessions.v2".to_string());
    let refused = newer(admit(&accepts(), &speaking));
    assert_eq!(refused.package, "ctxloom.sessions.v2");
    assert_eq!(refused.current, 1);
}

#[test]
fn a_client_speaking_a_package_below_the_floor_is_refused_naming_the_floor() {
    let accepting = vec![v1::PackageRange {
        family: "ctxloom".to_string(),
        floor: 2,
        current: 3,
    }];
    let refused = unliftable(admit(&accepting, &["ctxloom.v1".to_string()]));
    assert_eq!(refused.package, "ctxloom.v1");
    assert_eq!(refused.floor, 2);
}

#[test]
fn a_client_that_speaks_no_daemon_api_is_refused_as_below_the_floor() {
    let refused = unliftable(admit(&accepts(), &[]));
    assert_eq!(refused.package, "ctxloom.v1");
    assert_eq!(refused.floor, 1);
}

#[test]
fn a_family_the_daemon_does_not_know_is_a_newer_package_of_current_zero() {
    let mut speaking = speaks();
    speaking.push("ctxloom.future.v1".to_string());
    let refused = newer(admit(&accepts(), &speaking));
    assert_eq!(refused.package, "ctxloom.future.v1");
    assert_eq!(refused.current, 0);
}

#[test]
fn a_package_that_names_no_version_is_refused_as_unknown() {
    let refused = newer(admit(
        &accepts(),
        &["ctxloom.v1".to_string(), "sessions".to_string()],
    ));
    assert_eq!(refused.package, "sessions");
}

#[test]
fn an_editor_speaking_the_daemon_api_alone_is_admitted() {
    assert!(admit(&accepts(), &["ctxloom.v1".to_string()]).is_ok());
}

#[test]
fn a_package_below_current_and_at_the_floor_is_admitted_and_named_as_lifted() {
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
    let speaking = ["ctxloom.v1", "ctxloom.sessions.v1"].map(str::to_string);
    assert_eq!(
        admit(&accepting, &speaking).unwrap(),
        vec!["ctxloom.sessions.v1".to_string()]
    );
    assert!(admit(&accepts(), &speaks()).unwrap().is_empty());
}
