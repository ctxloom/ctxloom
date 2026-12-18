//! A refusal or failure as the streams store it: a catalog code and its args,
//! never its English.

use coded_diagnostic::{Arg, Diagnostic};

use crate::{CodedNotice, CodedNoticeArg};

impl CodedNotice {
    /// `d` as stored: its code and its args flattened as the wire flattens a
    /// cause (an integer as its digits, a wrapped cause as its code under the
    /// arg's name and each of its own args under `<name>.<arg>`).
    pub fn of(d: &dyn Diagnostic) -> CodedNotice {
        let mut args = Vec::new();
        flatten(d, "", &mut args);
        CodedNotice {
            code: d.code().to_string(),
            args,
        }
    }

    /// Its args as the name and value pairs a catalog renders from.
    pub fn pairs(&self) -> Vec<(&str, &str)> {
        self.args
            .iter()
            .map(|arg| (arg.name.as_str(), arg.text.as_str()))
            .collect()
    }
}

fn flatten(d: &dyn Diagnostic, prefix: &str, flat: &mut Vec<CodedNoticeArg>) {
    for (name, arg) in d.args() {
        let name = format!("{prefix}{name}");
        let text = match arg {
            Arg::Int(n) => n.to_string(),
            Arg::Uint(n) => n.to_string(),
            Arg::Str(text) => text,
            Arg::Nested(cause) => {
                flat.push(CodedNoticeArg {
                    name: name.clone(),
                    text: cause.code().to_string(),
                });
                flatten(cause.as_ref(), &format!("{name}."), flat);
                continue;
            }
            Arg::List(errors) => {
                flat.push(CodedNoticeArg {
                    name: name.clone(),
                    text: format!("[{}]", errors.len()),
                });
                for (i, error) in errors.iter().enumerate() {
                    flat.push(CodedNoticeArg {
                        name: format!("{name}.{i}"),
                        text: error.code().to_string(),
                    });
                }
                continue;
            }
        };
        flat.push(CodedNoticeArg { name, text });
    }
}

#[cfg(test)]
#[path = "notice.test.rs"]
mod tests;
