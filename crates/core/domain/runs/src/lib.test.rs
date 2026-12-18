//! The rules that need no stream: the run's root and the catalog.

use crate::{
    diagnostic_samples, run_root, turn_fed, turn_fed_key, RecordTurnFed, EN_US, RUN_DOMAIN,
};

const SESSION: &str = "5f0c7a52-1111-5111-8111-000000000001";
const OTHER: &str = "5f0c7a52-2222-5222-8222-000000000002";

/// A run's stream root is the UUIDv5 of the incarnation's decimal text in the session's
/// own UUID namespace, the formula the wiring's run id also uses.
#[test]
fn the_run_root_is_the_uuid_v5_of_the_incarnation_in_the_sessions_namespace() {
    let session = uuid::Uuid::parse_str(SESSION).unwrap();
    let expected = uuid::Uuid::new_v5(&session, b"1");
    assert_eq!(run_root(SESSION, 1).value, expected.as_bytes().to_vec());
}

/// Each incarnation of a session and each session has its own run root, and the same
/// input always rebuilds the same root, so a retry reaches the same stream.
#[test]
fn incarnations_and_sessions_have_distinct_run_roots_and_the_same_input_the_same_root() {
    assert_ne!(run_root(SESSION, 1), run_root(SESSION, 2));
    assert_ne!(run_root(SESSION, 1), run_root(OTHER, 1));
    assert_eq!(run_root(SESSION, 2), run_root(SESSION, 2));
}

/// A fed record is keyed by the range it covers, so a partial feed and the rest fed
/// later are two facts and a resend of either is a duplicate.
#[test]
fn a_fed_record_is_keyed_by_its_run_page_first_message_and_count() {
    let ids = |of: &[&str]| of.iter().map(|id| id.to_string()).collect::<Vec<_>>();
    assert_eq!(turn_fed_key("r", 4, &ids(&["a", "b", "c"])), "fed:r:4:a:3");
    assert_eq!(turn_fed_key("r", 4, &ids(&["a"])), "fed:r:4:a:1");
    assert_eq!(turn_fed_key("r", 4, &ids(&["b", "c"])), "fed:r:4:b:2");
}

/// The fed fact has one constructor: the runner's record of what its engine took and the daemon's
/// own feed both build it by `turn_fed`, so the two cannot differ in what they name.
#[test]
fn the_fed_fact_is_built_by_one_constructor_naming_its_page_and_messages() {
    let ids = vec!["a".to_string(), "b".to_string()];
    assert_eq!(
        turn_fed(4, &ids),
        RecordTurnFed {
            turn: 4,
            message_ids: ids.clone(),
        }
    );
}

/// The run domain name is the stable string `runs`, which stored streams are keyed
/// under.
#[test]
fn the_domain_name_is_the_one_the_plan_gives() {
    assert_eq!(RUN_DOMAIN, "runs");
}

/// Every diagnostic code has an en-US message, with its remedy line, that uses exactly
/// the diagnostic's args.
#[test]
fn every_diagnostic_has_a_message_that_uses_exactly_its_args() {
    let (name, catalog) = EN_US;
    assert_eq!(name, "runs");
    for sample in diagnostic_samples() {
        let code = sample.code();
        assert!(code.starts_with("runs-"), "{code} is prefixed");
        let line = catalog
            .lines()
            .find(|l| l.starts_with(&format!("{code} =")))
            .unwrap_or_else(|| panic!("{code} has no message"));
        let mut args: Vec<&str> = sample.args().into_iter().map(|(n, _)| n).collect();
        args.sort_unstable();
        // The remedy is the code's `-fix` line, over the same args.
        let fix = catalog
            .lines()
            .find(|l| l.starts_with(&format!("{code}-fix =")))
            .unwrap_or("");
        let mut used: Vec<&str> = [line, fix]
            .into_iter()
            .flat_map(|text| text.split('$').skip(1))
            .map(|rest| {
                rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                    .next()
                    .unwrap()
            })
            .collect();
        used.sort_unstable();
        used.dedup();
        assert_eq!(args, used, "{code}");
    }
}

/// A rejection displays as its code followed by its args, and the catalog test has
/// samples to check.
#[test]
fn rejections_display_their_code_and_the_samples_are_not_empty() {
    use crate::RunRejection;
    assert_eq!(
        RunRejection::NotTheOpenIncarnation {
            incarnation: 4,
            open: 2
        }
        .to_string(),
        "runs-not-the-open-incarnation incarnation=4 open=2"
    );
    assert_eq!(diagnostic_samples().len(), 21);
}

/// A single refusal lists itself and an aggregate lists its member refusals in check
/// order, so a caller printing each refusal never prints none.
#[test]
fn a_refusal_stands_for_itself_and_an_aggregate_for_its_refusals_in_order() {
    use crate::RunRejection;
    assert_eq!(RunRejection::NoPrompt.refusals(), [RunRejection::NoPrompt]);
    let unknown = RunRejection::UnknownEngine {
        name: "bogus".to_string(),
        known: "fake".to_string(),
    };
    let aggregate = RunRejection::LaunchRefused {
        refusals: vec![RunRejection::NoPrompt, unknown.clone()],
        fatal_findings: 0,
        findings: Vec::new(),
    };
    assert_eq!(aggregate.refusals(), [RunRejection::NoPrompt, unknown]);
}

/// A loadout recording is keyed by its run, epoch and the ids it holds,
/// whatever order the files were listed in: a resend is a DUPLICATE, and a
/// re-record at the same epoch over another id is another recording.
#[test]
fn test_loadout_key_is_the_runs_epoch_and_ids() {
    let file = |path: &str, id: &str| crate::LoadedFile {
        tree: "t".to_string(),
        path: path.to_string(),
        content_id: id.to_string(),
    };
    let loadout = |files: Vec<crate::LoadedFile>| crate::Loadout {
        files,
        ..crate::Loadout::default()
    };
    let one = crate::loadout_key("r", 1, &loadout(vec![file("a", "1"), file("b", "2")]));
    assert_eq!(
        one,
        crate::loadout_key("r", 1, &loadout(vec![file("b", "2"), file("a", "1")]))
    );
    assert_ne!(
        one,
        crate::loadout_key("r", 1, &loadout(vec![file("a", "9")]))
    );
    assert_ne!(
        one,
        crate::loadout_key("r", 2, &loadout(vec![file("a", "1"), file("b", "2")]))
    );
    assert!(one.starts_with("loadout:r:1:"), "{one}");
}
