use coded_diagnostic::catalog::{check, Catalog};
use coded_diagnostic::Diagnostic;

use super::*;

/// The prefix of the codes whose texts are not in this program.
const NOT_SAID: &str = "run-ports-";

/// The program's own errors have a message each that uses exactly their args, and every message has an error.
#[test]
fn the_catalog_has_a_message_for_every_error_of_the_program_and_no_other() {
    let problems = check(EN_US.0, EN_US.1, &crate::error::diagnostic_samples());
    assert_eq!(problems, vec![]);
}

/// Every error of every crate that can reach the person is said in words: its code is in the catalog of the crate that
/// names it. The one set left out, by name, is `engine-ports`' (`run-ports-`): its texts lie in a crate that reaches
/// angzarr, and what is left out is exactly that set, so a new code of it is not hidden.
#[test]
fn every_error_that_can_reach_the_person_is_said_in_words() {
    let mut samples: Vec<Box<dyn Diagnostic>> = crate::error::diagnostic_samples();
    samples.extend(seat_host::diagnostic_samples());
    samples.extend(seat_bus::diagnostic_samples());
    samples.extend(seat_ports::diagnostic_samples());
    samples.extend(door_grpc::diagnostic_samples());
    samples.extend(agent_tools::diagnostic_samples());
    samples.extend(engine_ports::diagnostic_samples());
    let mut wordless = Vec::new();
    for sample in &samples {
        let code = sample.code();
        let said = catalog_of(code)
            .and_then(|ftl| Catalog::parse(ftl).ok())
            .is_some_and(|catalog| catalog.text(code).is_some());
        if !said {
            wordless.push(code.to_string());
        }
    }
    let outside: Vec<&String> = wordless
        .iter()
        .filter(|code| !code.starts_with(NOT_SAID))
        .collect();
    assert!(outside.is_empty(), "no words for {outside:?}");
    assert!(
        !wordless.is_empty(),
        "engine-ports now has its words: take it out of NOT_SAID"
    );
}

/// An error of this program is said in its words, and one that has none is shown as its code, never guessed.
#[test]
fn an_error_is_said_in_its_words_and_a_wordless_one_as_its_code() {
    let said = say(&crate::error::NextError::StopFailed {
        why: "it stayed".into(),
    });
    assert_eq!(said, "the daemon could not be stopped: it stayed");
    let wordless = engine_ports::diagnostic_samples()
        .into_iter()
        .find(|d| d.code().starts_with(NOT_SAID))
        .unwrap();
    assert!(say(&*wordless).starts_with(wordless.code()));
}
