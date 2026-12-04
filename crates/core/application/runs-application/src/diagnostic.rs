//! A diagnostic as the run's record and the wire hold it: its code and its
//! args flattened as angzarr flattens a cause, never its English.

use coded_diagnostic::{Arg, Diagnostic};
use daemon_proto::v1;

/// `d`'s args as the wire carries them: each in order, an integer as its
/// digits, a wrapped cause as its code under the arg's name and each of
/// its own args under `<name>.<arg>` (angzarr's flattening, decision 14.37).
pub fn flat_args(d: &dyn Diagnostic) -> Vec<v1::NeedArg> {
    let mut flat = Vec::new();
    flatten(d, "", &mut flat);
    flat
}

fn flatten(d: &dyn Diagnostic, prefix: &str, flat: &mut Vec<v1::NeedArg>) {
    for (name, arg) in d.args() {
        let name = format!("{prefix}{name}");
        let value = match arg {
            Arg::Int(n) => n.to_string(),
            Arg::Uint(n) => n.to_string(),
            Arg::Str(text) => text,
            Arg::Nested(cause) => {
                flat.push(v1::NeedArg {
                    name: name.clone(),
                    value: cause.code().to_string(),
                });
                flatten(cause.as_ref(), &format!("{name}."), flat);
                continue;
            }
        };
        flat.push(v1::NeedArg { name, value });
    }
}

/// `d` as one diagnostic of a run's end: its code and its flattened args.
pub fn run_diagnostic(d: &dyn Diagnostic) -> runs::RunDiagnostic {
    runs::RunDiagnostic {
        code: d.code().to_string(),
        args: flat_args(d)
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
