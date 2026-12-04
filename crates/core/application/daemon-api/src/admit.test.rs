use super::*;

fn caller(version: &str) -> v1::Caller {
    v1::Caller {
        client: Some(v1::Client {
            kind: v1::client::Kind::Hook as i32,
            program: "ctxloom".to_string(),
            program_dir: "/opt/ctxloom/bin".to_string(),
            version: version.to_string(),
            api_revision: 0,
        }),
        ..v1::Caller::default()
    }
}

fn mismatch(refused: Result<Admission, ApiError>) -> v1::ClientVersionMismatch {
    match refused {
        Err(ApiError::Refused(refused)) => refused
            .refusal
            .to_msg::<v1::ClientVersionMismatch>()
            .expect("a ClientVersionMismatch"),
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn test_a_client_of_the_daemons_own_stamp_is_admitted() {
    assert_eq!(
        admit("v1.2.3-abc", Some(&caller("v1.2.3-abc"))).unwrap(),
        Admission::Own
    );
}

#[test]
fn test_a_client_of_another_stamp_is_refused_naming_both_and_its_kind() {
    let refused = mismatch(admit("v1.2.3-abc", Some(&caller("v1.2.4-def"))));
    assert_eq!(refused.client_version, "v1.2.4-def");
    assert_eq!(refused.daemon_version, "v1.2.3-abc");
    assert_eq!(refused.kind, v1::client::Kind::Hook as i32);
}

fn session_caller(version: &str) -> v1::Caller {
    let mut caller = caller(version);
    caller.client.as_mut().unwrap().kind = v1::client::Kind::Mcp as i32;
    caller
}

#[test]
fn test_an_older_sessions_mcp_server_is_admitted_by_a_newer_daemon_and_said_so() {
    let admitted = admit("v0.2.0-abc", Some(&session_caller("v0.1.0-def"))).unwrap();
    assert_eq!(
        admitted,
        Admission::Older {
            client_version: "v0.1.0-def".to_string()
        }
    );
    let said = admitted.said("v0.2.0-abc").expect("a permit is said");
    assert!(
        said.contains("v0.1.0-def") && said.contains("v0.2.0-abc"),
        "{said}"
    );
}

#[test]
fn test_a_client_of_the_daemons_own_stamp_is_admitted_unsaid() {
    let admitted = admit("v0.2.0-abc", Some(&session_caller("v0.2.0-abc"))).unwrap();
    assert_eq!(admitted, Admission::Own);
    assert_eq!(admitted.said("v0.2.0-abc"), None);
}

#[test]
fn test_a_newer_sessions_mcp_server_is_still_refused() {
    let refused = mismatch(admit("v0.1.0-def", Some(&session_caller("v0.2.0-abc"))));
    assert_eq!(refused.client_version, "v0.2.0-abc");
    assert_eq!(refused.daemon_version, "v0.1.0-def");
}

#[test]
fn test_only_an_mcp_server_is_admitted_older_a_cli_and_a_hook_are_refused() {
    for kind in [v1::client::Kind::Cli, v1::client::Kind::Hook] {
        let mut older = caller("v0.1.0-def");
        older.client.as_mut().unwrap().kind = kind as i32;
        let refused = mismatch(admit("v0.2.0-abc", Some(&older)));
        assert_eq!(refused.kind, kind as i32);
    }
}

#[test]
fn test_an_mcp_server_of_the_same_version_built_otherwise_or_of_no_stamp_is_refused() {
    for stamp in ["v0.2.0-bbbbbbb", "not a stamp", ""] {
        mismatch(admit("v0.2.0-aaaaaaa", Some(&session_caller(stamp))));
    }
}

#[test]
fn test_a_request_naming_no_client_is_refused_as_another_version() {
    let refused = mismatch(admit("v1.2.3-abc", None));
    assert_eq!(refused.client_version, "");
    assert_eq!(refused.kind, 0);
    let refused = mismatch(admit("v1.2.3-abc", Some(&v1::Caller::default())));
    assert_eq!(refused.client_version, "");
}

#[test]
fn test_a_launch_runs_the_clients_program_from_its_directory() {
    let caller = caller("v1");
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

fn editor(revision: u32, stamp: &str) -> v1::Caller {
    v1::Caller {
        client: Some(v1::Client {
            kind: v1::client::Kind::Editor as i32,
            program: "code".to_string(),
            program_dir: "/usr/share/code".to_string(),
            version: stamp.to_string(),
            api_revision: revision,
        }),
        ..v1::Caller::default()
    }
}

fn revision_mismatch(refused: Result<Admission, ApiError>) -> v1::ClientApiRevisionMismatch {
    match refused {
        Err(ApiError::Refused(refused)) => refused
            .refusal
            .to_msg::<v1::ClientApiRevisionMismatch>()
            .expect("a ClientApiRevisionMismatch"),
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn test_an_editor_of_the_daemons_api_revision_is_admitted_whatever_its_stamp() {
    assert!(admit("v1.2.3-abc", Some(&editor(API_REVISION, "0.0.1"))).is_ok());
    assert!(admit("v1.2.3-abc", Some(&editor(API_REVISION, ""))).is_ok());
}

#[test]
fn test_an_editor_of_another_api_revision_is_refused_naming_both() {
    let refused = revision_mismatch(admit("v1", Some(&editor(API_REVISION + 1, "v1"))));
    assert_eq!(refused.client_revision, API_REVISION + 1);
    assert_eq!(refused.daemon_revision, API_REVISION);
    let refused = revision_mismatch(admit("v1", Some(&editor(0, "v1"))));
    assert_eq!(refused.client_revision, 0);
}

#[test]
fn test_a_cli_with_the_daemons_revision_but_another_stamp_is_still_refused() {
    let mut cli = caller("v1.2.4-def");
    cli.client.as_mut().unwrap().kind = v1::client::Kind::Cli as i32;
    cli.client.as_mut().unwrap().api_revision = API_REVISION;
    let refused = mismatch(admit("v1.2.3-abc", Some(&cli)));
    assert_eq!(refused.kind, v1::client::Kind::Cli as i32);
}

#[test]
fn test_an_editors_program_is_never_taken_for_a_launch() {
    let editor = editor(API_REVISION, "v1");
    assert_eq!(program_of(editor.client.as_ref()), None);
}

// The API itself admits through the daemon's own stamp.
#[test]
fn test_the_api_admits_by_the_stamp_it_was_given() {
    use crate::Calls;
    let f = crate::server::tests::fixture(vec![]);
    let own = caller(&f.api.parts.about.version);
    assert!(Calls::admit(&f.api, Some(&own)).is_ok());
    let other = caller("v0.0.0-other");
    assert_eq!(
        mismatch(Calls::admit(&f.api, Some(&other)).map(|()| Admission::Own)).client_version,
        "v0.0.0-other"
    );
}

// The daemon's log says every older client it admitted, with both stamps; a
// client of its own stamp, and one refused, say nothing there.
#[test]
fn test_the_api_logs_each_older_mcp_server_it_admits_with_both_stamps() {
    use crate::Calls;
    use std::sync::{Arc, Mutex};
    let mut f = crate::server::tests::fixture(vec![]);
    f.api.parts.about.version = "v0.2.0-abc".to_string();
    #[derive(Default)]
    struct Recorded(Mutex<Vec<String>>);
    impl crate::DaemonLog for Recorded {
        fn say(&self, line: &str) {
            self.0.lock().unwrap().push(line.to_string());
        }
    }
    let recorded = Arc::new(Recorded::default());
    let api = f
        .api
        .logging(Arc::clone(&recorded) as Arc<dyn crate::DaemonLog>);
    let log = &recorded.0;
    assert!(Calls::admit(&api, Some(&session_caller("v0.2.0-abc"))).is_ok());
    assert!(Calls::admit(&api, Some(&session_caller("v0.3.0-new"))).is_err());
    assert!(log.lock().unwrap().is_empty(), "nothing said yet");
    assert!(Calls::admit(&api, Some(&session_caller("v0.1.0-old"))).is_ok());
    let said = log.lock().unwrap().clone();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("v0.1.0-old") && said[0].contains("v0.2.0-abc"),
        "{said:?}"
    );
}
