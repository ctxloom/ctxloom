//! Why a runtime could not do what it was asked.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeError {
    /// The runtime's program could not be started.
    NotStarted {
        runtime: String,
        ext_err_txt: String,
    },
    /// An answer of the runtime was not what its program says (a missing field, a number that is none).
    Unexpected { runtime: String, what: String },
    /// The runtime refused what was asked of it; `last` are the last lines it said.
    Refused {
        runtime: String,
        asked: String,
        last: String,
    },
    /// The runtime did not end within the time given, and was ended.
    TimedOut { runtime: String, asked: String },
    /// A file that a build needs could not be written or read.
    Files { path: String, ext_err_txt: String },
    /// Something of the machine itself could not be had: its addresses, a service of the check's own, the claim on what is made.
    Machine { what: String, ext_err_txt: String },
    /// A directory that a box is to see has a name that a runtime's mount option could misread (a colon, a comma, a line's end), or is not
    /// an absolute path: nothing was made.
    MountNotAllowed { path: String },
    /// A variable of the box that a file of variables cannot hold (a name with an equals sign or a space in it, a value with a line's end
    /// in it): the values are given to the runtime on its input, one line each, and nothing was made.
    VariableNotAllowed { name: String },
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for RuntimeError {}

impl Diagnostic for RuntimeError {
    fn code(&self) -> &str {
        match self {
            RuntimeError::NotStarted { .. } => code!("not-started"),
            RuntimeError::Unexpected { .. } => code!("unexpected"),
            RuntimeError::Refused { .. } => code!("refused"),
            RuntimeError::TimedOut { .. } => code!("timed-out"),
            RuntimeError::Files { .. } => code!("files"),
            RuntimeError::Machine { .. } => code!("machine"),
            RuntimeError::MountNotAllowed { .. } => code!("mount-not-allowed"),
            RuntimeError::VariableNotAllowed { .. } => code!("variable-not-allowed"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            RuntimeError::NotStarted {
                runtime,
                ext_err_txt,
            } => vec![
                ("runtime", runtime.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
            RuntimeError::Unexpected { runtime, what } => vec![
                ("runtime", runtime.as_str().into()),
                ("what", what.as_str().into()),
            ],
            RuntimeError::Refused {
                runtime,
                asked,
                last,
            } => vec![
                ("runtime", runtime.as_str().into()),
                ("asked", asked.as_str().into()),
                ("last", last.as_str().into()),
            ],
            RuntimeError::TimedOut { runtime, asked } => vec![
                ("runtime", runtime.as_str().into()),
                ("asked", asked.as_str().into()),
            ],
            RuntimeError::Files { path, ext_err_txt } => vec![
                ("path", path.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
            RuntimeError::Machine { what, ext_err_txt } => vec![
                ("what", what.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
            RuntimeError::MountNotAllowed { path } => vec![("path", path.as_str().into())],
            RuntimeError::VariableNotAllowed { name } => vec![("name", name.as_str().into())],
        }
    }
}

/// Why a proxy cannot be used (ISO-NET-005).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProxyError {
    /// The settings name a proxy that ctxloom has no adapter for.
    Unknown { name: String, known: String },
    /// The settings have an entry for the proxy that its adapter does not understand.
    EntryNotUnderstood { proxy: String, entry: String },
    /// The proxy's program is not made into an image on this machine.
    ProgramMissing { proxy: String, command: String },
    /// The proxy's image holds another program than the one that ctxloom expects.
    ProgramDiffers {
        proxy: String,
        expected: String,
        found: String,
    },
    /// A file for the proxy was not read back as it was written.
    FileDiffers { proxy: String, file: String },
    /// What is asked of the proxy it cannot do.
    Cannot { proxy: String, what: String },
    /// The archive or a file in it is not what the pin says.
    ChecksumDiffers {
        what: String,
        expected: String,
        found: String,
    },
    /// The release could not be fetched or opened.
    FetchFailed { what: String, ext_err_txt: String },
    /// The pinned program is for another kind of machine than this one.
    OtherMachine { proxy: String, machine: String },
}

impl fmt::Display for ProxyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for ProxyError {}

impl Diagnostic for ProxyError {
    fn code(&self) -> &str {
        match self {
            ProxyError::Unknown { .. } => code!("proxy-unknown"),
            ProxyError::EntryNotUnderstood { .. } => code!("proxy-entry-not-understood"),
            ProxyError::ProgramMissing { .. } => code!("proxy-program-missing"),
            ProxyError::ProgramDiffers { .. } => code!("proxy-program-differs"),
            ProxyError::FileDiffers { .. } => code!("proxy-file-differs"),
            ProxyError::Cannot { .. } => code!("proxy-cannot"),
            ProxyError::ChecksumDiffers { .. } => code!("checksum-differs"),
            ProxyError::FetchFailed { .. } => code!("fetch-failed"),
            ProxyError::OtherMachine { .. } => code!("other-machine"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ProxyError::Unknown { name, known } => {
                vec![
                    ("name", name.as_str().into()),
                    ("known", known.as_str().into()),
                ]
            }
            ProxyError::EntryNotUnderstood { proxy, entry } => {
                vec![
                    ("proxy", proxy.as_str().into()),
                    ("entry", entry.as_str().into()),
                ]
            }
            ProxyError::ProgramMissing { proxy, command } => {
                vec![
                    ("proxy", proxy.as_str().into()),
                    ("command", command.as_str().into()),
                ]
            }
            ProxyError::ProgramDiffers {
                proxy,
                expected,
                found,
            } => vec![
                ("proxy", proxy.as_str().into()),
                ("expected", expected.as_str().into()),
                ("found", found.as_str().into()),
            ],
            ProxyError::FileDiffers { proxy, file } => {
                vec![
                    ("proxy", proxy.as_str().into()),
                    ("file", file.as_str().into()),
                ]
            }
            ProxyError::Cannot { proxy, what } => {
                vec![
                    ("proxy", proxy.as_str().into()),
                    ("what", what.as_str().into()),
                ]
            }
            ProxyError::ChecksumDiffers {
                what,
                expected,
                found,
            } => vec![
                ("what", what.as_str().into()),
                ("expected", expected.as_str().into()),
                ("found", found.as_str().into()),
            ],
            ProxyError::FetchFailed { what, ext_err_txt } => vec![
                ("what", what.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
            ProxyError::OtherMachine { proxy, machine } => {
                vec![
                    ("proxy", proxy.as_str().into()),
                    ("machine", machine.as_str().into()),
                ]
            }
        }
    }
}

/// One value of every error, for the catalog test.
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(ProxyError::Unknown {
            name: "smokscreen".into(),
            known: "smokescreen".into(),
        }),
        Box::new(ProxyError::EntryNotUnderstood {
            proxy: "smokescreen".into(),
            entry: "container.proxies.smokescreen.verbose".into(),
        }),
        Box::new(ProxyError::ProgramMissing {
            proxy: "smokescreen".into(),
            command: "ctxloom-next container build --proxy".into(),
        }),
        Box::new(ProxyError::ProgramDiffers {
            proxy: "smokescreen".into(),
            expected: "e232d546".into(),
            found: "0000abcd".into(),
        }),
        Box::new(ProxyError::FileDiffers {
            proxy: "smokescreen".into(),
            file: "acl.yaml".into(),
        }),
        Box::new(ProxyError::Cannot {
            proxy: "smokescreen".into(),
            what: "a list of sites".into(),
        }),
        Box::new(ProxyError::ChecksumDiffers {
            what: "the archive smokescreen_v1.0.1_linux_amd64.tar.gz".into(),
            expected: "6021eda5".into(),
            found: "00000000".into(),
        }),
        Box::new(ProxyError::FetchFailed {
            what: "https://github.com/stripe/smokescreen".into(),
            ext_err_txt: "could not resolve host".into(),
        }),
        Box::new(ProxyError::OtherMachine {
            proxy: "smokescreen".into(),
            machine: "aarch64".into(),
        }),
        Box::new(RuntimeError::NotStarted {
            runtime: "podman".into(),
            ext_err_txt: "permission denied".into(),
        }),
        Box::new(RuntimeError::Unexpected {
            runtime: "docker".into(),
            what: "the size of an image is no number".into(),
        }),
        Box::new(RuntimeError::Refused {
            runtime: "docker".into(),
            asked: "build the image".into(),
            last: "Error: short-name resolution enforced".into(),
        }),
        Box::new(RuntimeError::TimedOut {
            runtime: "podman".into(),
            asked: "build the image".into(),
        }),
        Box::new(RuntimeError::Files {
            path: "/tmp/ctxloom/Containerfile".into(),
            ext_err_txt: "no space left on device".into(),
        }),
        Box::new(RuntimeError::MountNotAllowed {
            path: "/work/a:b,c".into(),
        }),
        Box::new(RuntimeError::VariableNotAllowed {
            name: "TWO_LINES".into(),
        }),
        Box::new(RuntimeError::Machine {
            what: "list the addresses of the machine".into(),
            ext_err_txt: "permission denied".into(),
        }),
    ]
}

#[cfg(test)]
#[path = "error.test.rs"]
mod tests;
