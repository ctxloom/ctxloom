//! A diagnostic as the run's record and the wire hold it: its code and its
//! args flattened as angzarr flattens a cause, never its English.

use coded_diagnostic::Diagnostic;

/// `d` as one diagnostic of a run's end: its code and its flattened args.
pub fn run_diagnostic(d: &dyn Diagnostic) -> runs::RunDiagnostic {
    runs::RunDiagnostic {
        code: d.code().to_string(),
        args: run_control::client::flat_args(d)
            .into_iter()
            .map(|arg| runs::DiagnosticArg {
                name: arg.name,
                text: arg.value,
            })
            .collect(),
    }
}

/// The diagnosis of a run that ended for the cause `d`: its code and args,
/// no refusals, no notices, the exit status unset.
pub fn diagnosis_of_cause(d: &dyn Diagnostic) -> runs::RunDiagnosis {
    let cause = run_diagnostic(d);
    runs::RunDiagnosis {
        code: cause.code,
        args: cause.args,
        ..runs::RunDiagnosis::default()
    }
}
