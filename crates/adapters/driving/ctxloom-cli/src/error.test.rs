//! The command line's own errors: their codes, args and exit codes (D28).

use cli_support::{Exit, ExitClass};
use coded_diagnostic::Diagnostic;

use super::CliError;

/// A usage error is a refusal that carries the parser's detail.
#[test]
fn a_usage_error_is_a_refusal_with_its_detail() {
    let error = CliError::Usage {
        detail: "unexpected argument".to_string(),
    };
    assert_eq!(
        (error.code(), error.exit()),
        ("ctxloom-cli-usage", Exit::REFUSED)
    );
    assert_eq!(error.args()[0].0, "ext_err_txt");
}

/// An unknown verb and an unknown format are both refusals, each with its own code and args.
#[test]
fn an_unknown_verb_and_an_unknown_format_are_refusals() {
    let verb = CliError::UnknownVerb {
        verb: "x".to_string(),
        command: "ctxloom".to_string(),
        choices: "version".to_string(),
    };
    assert_eq!(
        (verb.code(), verb.exit()),
        ("ctxloom-cli-unknown-verb", Exit::REFUSED)
    );
    let names: Vec<&str> = verb.args().into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["verb", "command", "choices"]);
    let format = CliError::Format {
        value: "yaml".to_string(),
    };
    assert_eq!(
        (format.code(), format.exit()),
        ("ctxloom-cli-unknown-format", Exit::REFUSED)
    );
    assert_eq!(format.args()[0].0, "value");
}

/// An output error is a failure, exit class 1, not a refusal.
#[test]
fn an_output_error_fails_with_1() {
    let error = CliError::Output {
        detail: "broken pipe".to_string(),
    };
    assert_eq!(
        (error.code(), error.exit()),
        ("ctxloom-cli-output", Exit::FAILED)
    );
}

/// A command's failure carries its own diagnostic's code and args, with the exit code the command asked for.
#[test]
fn a_commands_failure_is_its_diagnostic_and_its_exit_code() {
    let inner = CliError::Format {
        value: "yaml".to_string(),
    };
    let error = CliError::Command {
        error: Box::new(inner),
        exit: Exit::failed(40),
    };
    assert_eq!(error.exit(), Exit::failed(40));
    assert_eq!(error.code(), "ctxloom-cli-unknown-format");
    assert_eq!(error.args().len(), 1);
}

/// The diagnostic samples are exactly one of each error this crate has, in order, so the catalog test covers them all.
#[test]
fn the_samples_are_one_of_each_error_here() {
    let codes: Vec<String> = super::diagnostic_samples()
        .iter()
        .map(|sample| sample.code().to_string())
        .collect();
    assert_eq!(
        codes,
        [
            "ctxloom-cli-usage",
            "ctxloom-cli-unknown-verb",
            "ctxloom-cli-unknown-format",
            "ctxloom-cli-output"
        ]
    );
}
