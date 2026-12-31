use crate::diagnostic_samples;

/// The crate's diagnostic samples hold a value of every error family it
/// defines, which the binary's catalog test reads.
#[test]
fn the_samples_hold_a_value_of_every_error() {
    let samples = diagnostic_samples();
    let codes: Vec<&str> = samples.iter().map(|s| s.code()).collect();
    assert_eq!(samples.len(), 44, "{codes:?}");
    for prefix in [
        "run-ports-endpoint-",
        "run-ports-sealing-",
        "run-ports-bearer-",
        "run-ports-cert-",
        "run-ports-engine-",
        "run-ports-records-",
        "run-ports-hold-",
        "run-ports-child-",
        "run-ports-process-",
        "run-ports-command-",
        "run-ports-program-",
        "run-ports-batch-",
    ] {
        assert!(
            codes.iter().any(|c| c.starts_with(prefix)),
            "{prefix} in {codes:?}"
        );
    }
}

/// Every error's code is what it was before the engine modules moved to
/// `engine-ports`: the code names the crate it was first written in, and the
/// catalogs, the clients and other crates' tests spell it.
#[test]
fn the_codes_of_the_samples_are_stable() {
    let mut codes: Vec<String> = diagnostic_samples()
        .iter()
        .map(|s| s.code().to_string())
        .collect();
    codes.sort();
    let expected: Vec<&str> = vec![
        "run-ports-batch-arguments",
        "run-ports-bearer-malformed",
        "run-ports-cannot-tell-running",
        "run-ports-cert-malformed",
        "run-ports-cert-missing",
        "run-ports-child-not-started",
        "run-ports-child-session-mismatch",
        "run-ports-command-too-long",
        "run-ports-endpoint-malformed",
        "run-ports-endpoint-plaintext",
        "run-ports-endpoint-port-zero",
        "run-ports-endpoint-scheme",
        "run-ports-engine-bad-permissions",
        "run-ports-engine-cannot-carry",
        "run-ports-engine-no-host-home",
        "run-ports-engine-not-yet",
        "run-ports-engine-unknown-effort",
        "run-ports-guard-not-carried",
        "run-ports-hold-format",
        "run-ports-hold-io",
        "run-ports-hold-lock",
        "run-ports-hold-restrict",
        "run-ports-model-failed",
        "run-ports-model-no-login",
        "run-ports-model-usage-limit",
        "run-ports-no-project-switch",
        "run-ports-not-given-no-such-moment",
        "run-ports-not-given-no-such-tool",
        "run-ports-not-given-replaced-by-own",
        "run-ports-not-given-server-empty",
        "run-ports-process-io",
        "run-ports-program-not-found",
        "run-ports-program-not-found-no-path",
        "run-ports-records-bad-path",
        "run-ports-records-io",
        "run-ports-sealing-bad-key",
        "run-ports-sealing-key-conflict",
        "run-ports-sealing-key-file",
        "run-ports-sealing-key-file-exists",
        "run-ports-sealing-no-key",
        "run-ports-sealing-open",
        "run-ports-sealing-seal",
        "run-ports-sealing-unknown-key",
        "run-ports-sealing-unregistered",
    ];
    assert_eq!(codes, expected);
}
