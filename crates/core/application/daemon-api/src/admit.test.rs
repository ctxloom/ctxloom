use super::*;

use daemon_api_contract::{accepts, speaks};

fn caller(stamp: &str, speaking: Vec<String>) -> v1::Caller {
    v1::Caller {
        client: Some(v1::Client {
            kind: v1::client::Kind::Hook as i32,
            program: "ctxloom".to_string(),
            program_dir: "/opt/ctxloom/bin".to_string(),
            version: stamp.to_string(),
            speaks: speaking,
        }),
        ..v1::Caller::default()
    }
}

fn refusal<T: prost::Message + Default + prost::Name>(refused: Result<Admission, ApiError>) -> T {
    match refused {
        Err(ApiError::Refused(refused)) => refused
            .refusal
            .to_msg::<T>()
            .unwrap_or_else(|_| panic!("not a {}", T::NAME)),
        other => panic!("not refused: {other:?}"),
    }
}

// Two builds of one tree differ only in their stamp: the daemon admits both,
// whatever the kind of client.
#[test]
fn test_two_builds_of_one_tree_with_different_stamps_are_admitted() {
    for kind in [
        v1::client::Kind::Cli,
        v1::client::Kind::Mcp,
        v1::client::Kind::Hook,
    ] {
        for stamp in ["v1.2.3-aaaaaaa", "v1.2.3-bbbbbbb", "not a stamp", ""] {
            let mut built = caller(stamp, speaks());
            built.client.as_mut().unwrap().kind = kind as i32;
            assert_eq!(admit(&accepts(), Some(&built)).unwrap(), Admission::Own);
        }
    }
}

#[test]
fn test_a_client_speaking_a_newer_package_than_the_daemons_is_refused_newer() {
    let mut speaking = speaks();
    speaking.retain(|package| package != "ctxloom.sessions.v1");
    speaking.push("ctxloom.sessions.v2".to_string());
    let refused: v1::ClientRevisionNewer =
        refusal(admit(&accepts(), Some(&caller("v1", speaking))));
    assert_eq!(refused.package, "ctxloom.sessions.v2");
    assert_eq!(refused.current, 1);
}

#[test]
fn test_a_client_below_the_floor_is_refused_unliftable() {
    let daemon = vec![v1::PackageRange {
        family: "ctxloom".to_string(),
        floor: 2,
        current: 2,
    }];
    let refused: v1::ClientRevisionUnliftable =
        refusal(admit(&daemon, Some(&caller("v1", speaks()))));
    assert_eq!((refused.package.as_str(), refused.floor), ("ctxloom.v1", 2));
}

// A package below the daemon's current and at or above its floor is lifted:
// admitted, and said in the daemon's log.
#[test]
fn test_a_client_speaking_an_older_package_than_current_is_admitted_lifted_and_said() {
    let daemon = vec![v1::PackageRange {
        family: "ctxloom".to_string(),
        floor: 1,
        current: 2,
    }];
    let admitted = admit(&daemon, Some(&caller("v1", vec!["ctxloom.v1".to_string()]))).unwrap();
    assert_eq!(
        admitted,
        Admission::Lifted {
            packages: vec!["ctxloom.v1".to_string()]
        }
    );
    let said = admitted.said().expect("a lift is said");
    assert!(said.contains("ctxloom.v1"), "{said}");
    assert_eq!(Admission::Own.said(), None);
}

#[test]
fn test_a_request_naming_no_client_speaks_no_api_and_is_refused_unliftable() {
    let refused: v1::ClientRevisionUnliftable = refusal(admit(&accepts(), None));
    assert_eq!(refused.package, "ctxloom.v1");
    let refused: v1::ClientRevisionUnliftable =
        refusal(admit(&accepts(), Some(&v1::Caller::default())));
    assert_eq!(refused.floor, 1);
}

// An editor speaks `ctxloom.v1` alone; its stamp and program decide nothing.
#[test]
fn test_an_editor_speaking_the_daemon_api_is_admitted_whatever_its_stamp() {
    for stamp in ["0.0.1", ""] {
        assert!(admit(&accepts(), Some(&editor(stamp))).is_ok());
    }
}

#[test]
fn test_a_launch_runs_the_clients_program_from_its_directory() {
    let caller = caller("v1", speaks());
    assert_eq!(
        program_of(caller.client.as_ref()),
        Some(daemon_application::Program {
            name: "ctxloom".to_string(),
            dir: "/opt/ctxloom/bin".to_string(),
        })
    );
}

#[test]
fn test_a_client_naming_no_program_leaves_the_daemons_own() {
    assert_eq!(program_of(None), None);
    let nameless = v1::Client {
        program_dir: "/somewhere".to_string(),
        ..v1::Client::default()
    };
    assert_eq!(program_of(Some(&nameless)), None);
}

fn editor(stamp: &str) -> v1::Caller {
    v1::Caller {
        client: Some(v1::Client {
            kind: v1::client::Kind::Editor as i32,
            program: "code".to_string(),
            program_dir: "/usr/share/code".to_string(),
            version: stamp.to_string(),
            speaks: vec!["ctxloom.v1".to_string()],
        }),
        ..v1::Caller::default()
    }
}

#[test]
fn test_an_editors_program_is_never_taken_for_a_launch() {
    let editor = editor("v1");
    assert_eq!(program_of(editor.client.as_ref()), None);
}

// The API itself admits by the daemon's own ranges, and says each lift.
#[test]
fn test_the_api_admits_by_the_revision_not_the_stamp_it_was_given() {
    use crate::Calls;
    let f = crate::server::tests::fixture(vec![]);
    assert_ne!(f.api.parts.about.version, "v0.0.0-other");
    assert!(Calls::admit(&f.api, Some(&caller("v0.0.0-other", speaks()))).is_ok());
    let mut newer = speaks();
    newer.push("ctxloom.sessions.v2".to_string());
    assert!(Calls::admit(&f.api, Some(&caller(&f.api.parts.about.version, newer))).is_err());
}
