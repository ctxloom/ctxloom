use coded_diagnostic::catalog::{check, Catalog};
use coded_diagnostic::Diagnostic;

use super::*;

/// The program's own errors have a message each that uses exactly their args, and every message has an error.
#[test]
fn the_catalog_has_a_message_for_every_error_of_the_program_and_no_other() {
    let problems = check(EN_US.0, EN_US.1, &crate::error::diagnostic_samples());
    assert_eq!(problems, vec![]);
}

/// Every error of every crate that can reach the person is said in words: its code is in the catalog of the crate that
/// names it. `engine-ports`' codes begin `run-ports-` and its catalog is named so: they are said like the others.
#[test]
fn every_error_that_can_reach_the_person_is_said_in_words() {
    let mut samples: Vec<Box<dyn Diagnostic>> = crate::error::diagnostic_samples();
    samples.extend(worker_host::diagnostic_samples());
    samples.extend(worker_bus::diagnostic_samples());
    samples.extend(worker_ports::diagnostic_samples());
    samples.extend(runner_wire::diagnostic_samples());
    samples.extend(door_grpc::diagnostic_samples());
    samples.extend(worker_cli::diagnostic_samples());
    samples.extend(worker_config::diagnostic_samples());
    samples.extend(agent_tools::diagnostic_samples());
    samples.extend(engine_ports::diagnostic_samples());
    samples.extend(container_rules::diagnostic_samples());
    samples.extend(container_ports::diagnostic_samples());
    samples.extend(container_app::diagnostic_samples());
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
    assert!(wordless.is_empty(), "no words for {wordless:?}");
}

/// The texts of `engine-ports` are in the program's catalogs, each with the args of its error and none left unused.
#[test]
fn the_texts_of_engine_ports_are_in_the_catalog() {
    let (name, ftl) = engine_ports::EN_US;
    assert!(sources().contains(&engine_ports::EN_US));
    let samples = engine_ports::diagnostic_samples();
    for sample in &samples {
        assert_eq!(catalog_of(sample.code()), Some(ftl), "{}", sample.code());
    }
    let problems: Vec<_> = check(name, ftl, &samples)
        .into_iter()
        .filter(|p| !matches!(p, coded_diagnostic::catalog::Problem::Unsampled { id } if id.ends_with("-fix")))
        .collect();
    assert_eq!(problems, vec![]);
}

/// An error of this program is said in its words, and one that has none is shown as its code, never guessed.
#[test]
fn an_error_is_said_in_its_words_and_a_wordless_one_as_its_code() {
    let said = say(&crate::error::NextError::StopFailed {
        why: "it stayed".into(),
    });
    assert_eq!(said, "the daemon could not be stopped: it stayed");
    let wordless = Stranger;
    assert_eq!(catalog_of(wordless.code()), None);
    assert!(say(&wordless).starts_with(wordless.code()));
}

/// An error of a crate whose catalog the program does not hold.
#[derive(Debug)]
struct Stranger;

impl Diagnostic for Stranger {
    fn code(&self) -> &str {
        "stranger-unknown"
    }
    fn args(&self) -> Vec<(&str, coded_diagnostic::Arg)> {
        Vec::new()
    }
}

impl fmt::Display for Stranger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}
