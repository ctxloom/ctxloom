//! What the daemon records of a run's end for its watchers.

use run_control::EndedBy;

use crate::RunError;

/// How a run ended, as its end records it for its watchers (the diagnostic's
/// code, args and refusals, the exit its command ends with, the notices it
/// said): none for a run that answered. What the run's watch tells back is
/// `v1::RunEnd` ([`run_control::client::end_of`]), its text left to the
/// watcher's own catalog.
pub fn diagnosis_of<'a>(
    error: Option<&RunError>,
    notices: impl IntoIterator<Item = &'a run_control::Notice>,
) -> runs::RunDiagnosis {
    let mut diagnosis = runs::RunDiagnosis {
        notices: notices
            .into_iter()
            .map(|notice| runs_application::run_diagnostic(notice))
            .collect(),
        ..runs::RunDiagnosis::default()
    };
    if let Some(error) = error {
        use exit_code::ExitClass as _;
        diagnosis.exit_status = i32::from(error.exit().code(true));
        let cause = runs_application::run_diagnostic(error);
        diagnosis.code = cause.code;
        diagnosis.args = cause.args;
        diagnosis.refusals = error
            .refusals()
            .iter()
            .map(|refusal| runs_application::run_diagnostic(refusal.as_ref()))
            .collect();
    }
    diagnosis
}
