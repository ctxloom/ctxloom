//! What the daemon says of doctor reads back as the
//! report the CLI has always printed (step 10c U5).

use doctor_checks::{Check, Report, Status};

use super::{checks, report, status_of, status_word};

// Every verdict says itself as its JSON word, and reads back as itself; a
// word no verdict has is never read as a pass.
#[test]
fn a_verdict_reads_back_as_itself_and_an_unknown_word_is_no_pass() {
    for status in [Status::Ok, Status::Warn, Status::Fail, Status::Info] {
        assert_eq!(status_of(status_word(status)), status);
        assert_eq!(
            serde_json::to_value(status).unwrap(),
            serde_json::json!(status_word(status))
        );
    }
    assert_eq!(status_of("bogus"), Status::Info);
}

// doctor's report, said by the daemon, is the report the CLI prints.
#[test]
fn a_doctor_report_reads_back_as_it_was_made() {
    let made = Report {
        checks: vec![
            Check {
                check: "gitignore".to_string(),
                name: ".gitignore posture".to_string(),
                status: Status::Fail,
                detail: "blanket".to_string(),
                remedy: "ctxloom init".to_string(),
            },
            Check {
                check: "version".to_string(),
                name: "version".to_string(),
                status: Status::Ok,
                detail: "v1".to_string(),
                remedy: String::new(),
            },
        ],
    };
    assert_eq!(report(&checks(&made)), made);
}
