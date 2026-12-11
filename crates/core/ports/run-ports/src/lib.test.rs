use crate::diagnostic_samples;

/// The crate's diagnostic samples hold a value of every error family it
/// defines, which the binary's catalog test reads.
#[test]
fn the_samples_hold_a_value_of_every_error() {
    let samples = diagnostic_samples();
    let codes: Vec<&str> = samples.iter().map(|s| s.code()).collect();
    assert_eq!(samples.len(), 33, "{codes:?}");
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
