use coded_diagnostic::Diagnostic;

use super::*;

/// A whole stamp in each of its three forms passes the check unchanged.
#[test]
fn test_a_whole_stamp_passes() {
    assert_eq!(checked("v0.1.0-abc1234").unwrap(), "v0.1.0-abc1234");
    for stamp in ["v0.1.0", "v0.1.0-abc1234-20261111T043015"] {
        assert_eq!(checked(stamp).unwrap(), stamp);
    }
}

/// An empty, bare or old-dirty-form stamp is refused as `ctxloom-unstamped` with the stamp as its one arg.
#[test]
fn test_an_empty_or_bare_version_is_refused_naming_it() {
    for version in ["", "0.1.0", "v0.1.0-abc1234-20261111T043015-dirty"] {
        let refused = checked(version).unwrap_err();
        assert_eq!(refused.code(), "ctxloom-unstamped");
        let args = refused.args();
        assert_eq!(args.len(), 1);
        assert_eq!(args[0].0, "stamp");
        match &args[0].1 {
            coded_diagnostic::Arg::Str(stamp) => assert_eq!(stamp, version),
            other => panic!("the stamp is a string: {other:?}"),
        }
    }
}

/// The unstamped refusal displays as its code and the stamp it refused.
#[test]
fn test_the_refusal_displays_its_code_and_the_stamp() {
    let shown = checked("0.1.0").unwrap_err().to_string();
    assert_eq!(shown, "ctxloom-unstamped stamp=0.1.0");
}
