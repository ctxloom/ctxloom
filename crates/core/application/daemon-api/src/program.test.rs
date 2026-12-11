use super::*;

fn caller(stamp: &str) -> v1::Caller {
    v1::Caller {
        client: Some(v1::Client {
            kind: v1::client::Kind::Hook as i32,
            program: "ctxloom".to_string(),
            program_dir: "/opt/ctxloom/bin".to_string(),
            version: stamp.to_string(),
        }),
        ..v1::Caller::default()
    }
}

/// A launch runs the program the calling client named, from the directory it named.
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

/// A call with no client, or a client that names no program, leaves the daemon to use its own program.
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
        }),
        ..v1::Caller::default()
    }
}

/// An editor client's program is never taken as the one to launch an agent with.
#[test]
fn test_an_editors_program_is_never_taken_for_a_launch() {
    let editor = editor("v1");
    assert_eq!(program_of(editor.client.as_ref()), None);
}
