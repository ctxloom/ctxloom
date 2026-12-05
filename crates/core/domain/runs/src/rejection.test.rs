//! A fatal finding as a diagnostic: said from its typed cause where it
//! carries one, from its English where it does not.

use coded_diagnostic::{Arg, Diagnostic};
use prost::Message;

use super::LaunchFinding;
use crate::{DiagnosticArg, FatalFinding, RunDiagnostic};

fn cause() -> RunDiagnostic {
    let arg = |name: &str, text: &str| DiagnosticArg {
        name: name.to_string(),
        text: text.to_string(),
    };
    RunDiagnostic {
        code: "library-bundle-unloaded".to_string(),
        args: vec![
            arg("bundle", "hub/demo"),
            arg("attempts", "3"),
            arg("cause", "file-system-unreadable"),
            arg("cause.path", "/x"),
        ],
    }
}

// A finding that carries its typed cause is said as that cause: its code and
// args, a wrapped cause nested and a count a number, so the catalog renders
// it in its own words.
#[test]
fn a_finding_with_its_cause_is_said_as_the_cause() {
    let finding = LaunchFinding {
        text: "failed to load bundle".to_string(),
        remedy: "run it again".to_string(),
        finding: Some(cause()),
    };
    assert_eq!(finding.code(), "library-bundle-unloaded");
    let args = finding.args();
    let named: Vec<&str> = args.iter().map(|(name, _)| *name).collect();
    assert_eq!(named, ["bundle", "attempts", "cause"]);
    assert!(matches!(&args[0].1, Arg::Str(text) if text == "hub/demo"));
    assert!(matches!(&args[1].1, Arg::Int(3)));
    let Arg::Nested(inner) = &args[2].1 else {
        panic!("the wrapped cause nests: {args:?}");
    };
    assert_eq!(inner.code(), "file-system-unreadable");
    assert!(matches!(&inner.args()[0].1, Arg::Str(path) if path == "/x"));
}

// A finding with no cause (said before one was carried) is said from its
// English, as it always was.
#[test]
fn a_finding_without_its_cause_is_said_from_its_text_and_remedy() {
    let finding = LaunchFinding {
        text: "t".to_string(),
        remedy: "r".to_string(),
        finding: None,
    };
    assert_eq!(finding.code(), "runs-fatal-finding");
    let bare = LaunchFinding {
        remedy: String::new(),
        ..finding
    };
    assert_eq!(bare.code(), "runs-fatal-finding-said");
}

/// `FatalFinding` as it was written before the cause was carried: text and
/// remedy alone. Frozen.
#[derive(Clone, PartialEq, prost::Message)]
struct FatalFindingBefore {
    #[prost(string, tag = "1")]
    text: String,
    #[prost(string, tag = "2")]
    remedy: String,
}

// Bytes of a finding with only its text and remedy still decode, the cause
// left unset: nothing is lifted, and the reader falls back to the English.
#[test]
fn a_finding_written_before_its_cause_was_carried_still_decodes() {
    let old = FatalFindingBefore {
        text: "failed to load".to_string(),
        remedy: "pull".to_string(),
    }
    .encode_to_vec();
    let wire = runs_proto::v1::FatalFinding::decode(&old[..]).expect("decodes");
    let decoded = FatalFinding::try_from(wire).expect("lifts");
    assert_eq!(decoded.text, "failed to load");
    assert_eq!(decoded.remedy, "pull");
    assert_eq!(decoded.finding, None);
}
