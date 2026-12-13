/// The catalog test of the binary reads these: one value of every diagnostic
/// of the crate, each this crate's code.
#[test]
fn the_samples_hold_every_diagnostic_of_the_crate() {
    let codes: Vec<String> = crate::diagnostic_samples()
        .iter()
        .map(|s| s.code().to_string())
        .collect();
    assert_eq!(
        codes,
        [
            "daemon-api-contract-failed",
            "daemon-api-contract-refused",
            "daemon-api-contract-name-invalid",
            "daemon-api-contract-session-not-found",
            "daemon-api-contract-project-not-found",
            "daemon-api-contract-run-not-found",
            "daemon-api-contract-unimplemented",
            "daemon-api-contract-transcript-empty",
            "daemon-api-contract-project-unknown",
            "daemon-api-contract-daemon-hosting",
            "daemon-api-contract-draining",
            "daemon-api-contract-client-revision-newer",
            "daemon-api-contract-client-revision-unliftable",
            "daemon-api-contract-client-revision-unoffered",
            "daemon-api-contract-call-package-unoffered",
            "daemon-api-contract-home-gone",
            "daemon-api-contract-age-invalid",
            "daemon-api-contract-request-id-invalid",
            "daemon-api-contract-stream-id-invalid",
            "daemon-api-contract-plan-stale",
            "daemon-api-contract-needs-unanswered",
            "daemon-api-contract-config-unreadable",
            "daemon-api-contract-primary-not-hosted",
            "daemon-api-contract-run-ended",
            "daemon-api-contract-session-not-hosted",
            "daemon-api-contract-approval-ambiguous",
            "daemon-api-contract-approval-none-waiting",
            "daemon-api-contract-approval-needs-project",
            "daemon-api-contract-unknown-home-write",
        ]
    );
}

/// A draining daemon's fix names the verb that stops what it hosts now, and
/// that verb exists: `ctxloom daemon stop now` (the CLI's `daemon stop` takes
/// `now` as its duration, pinned by daemon_stop.feature). The deleted
/// `ctxloom shutdown` verb is not named.
#[test]
fn the_draining_fix_names_the_daemon_stop_verb_that_exists() {
    let fix = crate::EN_US
        .1
        .lines()
        .find(|line| line.starts_with("daemon-api-contract-draining-fix ="))
        .expect("the draining refusal has a fix");
    assert!(fix.contains("ctxloom daemon stop now"), "{fix}");
    assert!(!fix.contains("ctxloom shutdown"), "{fix}");
}
