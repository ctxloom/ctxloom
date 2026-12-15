//! The setup use cases, wired.

/// Doctor evaluates with the machinery of a real run, so an agent whose profile names a bundle installed from a remote is not reported unresolvable.
#[test]
fn doctor_resolves_an_agent_naming_a_remote_installed_bundle_as_a_run_does() {
    let (root, dir) = crate::fixtures::project_with_a_remote_bundle();
    let home = root.root().join("home");
    let wiring = crate::daemon::caller_wiring(
        &home,
        std::path::Path::new("/tmp"),
        (&dir, Some(&dir)),
        [(
            crate::fixtures::home_var(),
            home.display().to_string().as_str(),
        )],
    );
    let uses = super::SetupUseCases::build(&wiring, "v0.0.0").expect("builds");
    let report = uses.doctor.report(false);
    let agents = report
        .checks
        .iter()
        .find(|c| c.detail.contains("orch") && c.check.contains("agents"))
        .map(|c| (c.status, c.detail.clone()));
    let rows: Vec<String> = report
        .checks
        .iter()
        .filter(|c| c.detail.contains("hub/demo"))
        .map(|c| format!("{} {:?}: {}", c.check, c.status, c.detail))
        .collect();
    assert!(rows.is_empty(), "doctor says: {rows:?} ({agents:?})");
}

/// What doctor says of the broker's sibling follows what the sibling is
/// against the pin: each way it can be off carries what it found.
#[test]
fn the_broker_sibling_is_told_by_what_it_is_against_the_pin() {
    use crate::daemon::broker_pin::Found;
    use doctor_checks::Sibling;
    let path = std::path::Path::new("/l/nats-server");
    let at = || "/l/nats-server".to_string();
    let said = |found| super::sibling_of_found(path, found, "v2.14.10");
    assert_eq!(said(Found::Missing), Sibling::Missing { path: at() });
    assert_eq!(
        said(Found::Unreadable("denied".to_string())),
        Sibling::Unreadable {
            path: at(),
            why: "denied".to_string()
        }
    );
    assert_eq!(
        said(Found::Version {
            found: "v2.9.0".to_string()
        }),
        Sibling::Version {
            path: at(),
            found: "v2.9.0".to_string(),
            expected: "v2.14.10".to_string()
        }
    );
    assert_eq!(
        said(Found::Altered {
            found: "aa".to_string(),
            expected: "bb".to_string()
        }),
        Sibling::Altered {
            path: at(),
            found: "aa".to_string(),
            expected: "bb".to_string()
        }
    );
    assert_eq!(
        said(Found::Sound),
        Sibling::Sound {
            path: at(),
            version: "v2.14.10".to_string()
        }
    );
}

/// Doctor's `engine-version` row probes the command `engines.opencode.command` configures, the one a launch runs, and not `opencode` from the PATH.
#[test]
fn doctor_probes_the_configured_opencode_command() {
    let (root, dir) = crate::fixtures::project_with_a_remote_bundle();
    let home = root.root().join("home");
    let command = "/nonexistent/ctxloom-doctor-test-opencode";
    let library = home.join("library/config.yaml");
    crate::fixtures::mkdirs(library.parent().unwrap());
    crate::fixtures::put_mode(
        &library,
        &format!("schema_version: 9\nengines:\n  opencode:\n    command: {command}\n"),
        0o644,
    );
    let wiring = crate::daemon::caller_wiring(
        &home,
        std::path::Path::new("/tmp"),
        (&dir, Some(&dir)),
        [(
            crate::fixtures::home_var(),
            home.display().to_string().as_str(),
        )],
    );
    let uses = super::SetupUseCases::build(&wiring, "v0.0.0").expect("builds");
    let report = uses.doctor.report(false);
    let row = report
        .checks
        .iter()
        .find(|c| c.check == "engine-version")
        .expect("the engine-version row");
    assert!(row.detail.contains(command), "{}", row.detail);
}
