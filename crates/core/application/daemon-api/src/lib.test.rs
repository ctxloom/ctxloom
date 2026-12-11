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
            "daemon-api-start-up-incomplete",
            "daemon-api-locks-busy",
            "daemon-api-handing-over",
            "daemon-api-projection-behind",
            "daemon-api-as-of",
            "daemon-api-outside-run-scope",
            "daemon-api-runner-hello-missing",
            "daemon-api-runner-not-attached",
            "daemon-api-runner-backlogged",
            "daemon-api-runner-open-missing",
            "daemon-api-runner-stream-missing",
            "daemon-api-runner-write-empty",
            "daemon-api-runner-id-malformed",
            "daemon-api-library-watch-gap",
            "daemon-api-run-launch-failed-child",
            "daemon-api-run-launch-failed",
            "daemon-api-run-launch-unrecorded",
            "daemon-api-turn-rate-limited",
            "daemon-api-turn-credential-refused",
            "daemon-api-turn-engine-error",
            "daemon-api-turn-interrupted",
            "daemon-api-turn-runner-lost",
        ]
    );
}
