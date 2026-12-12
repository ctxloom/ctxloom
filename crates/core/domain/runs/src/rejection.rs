//! Why a command to a run was refused.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// One fatal finding of a launch's plan, as the library said it, carried by
/// the refusal for a caller with nobody else to say it (owner ruling
/// 2026-11-21). It is a diagnostic of its own, so a command lists it beside
/// the checks that failed: its text, and its remedy as the fix line.
#[derive(Clone, PartialEq, Debug)]
pub struct LaunchFinding {
    pub text: String,
    pub remedy: String,
    /// The finding's typed cause (its code and flattened args); none for a
    /// finding that was said before one was carried, whose `text` and
    /// `remedy` are then all there is.
    pub finding: Option<crate::RunDiagnostic>,
}

impl fmt::Display for LaunchFinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for LaunchFinding {}

impl Diagnostic for LaunchFinding {
    fn code(&self) -> &str {
        if let Some(cause) = &self.finding {
            return &cause.code;
        }
        // Two codes, so a finding with no remedy has no `-fix` line to print.
        match self.remedy.is_empty() {
            true => code!("fatal-finding-said"),
            false => code!("fatal-finding"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        if let Some(cause) = &self.finding {
            let pairs: Vec<(&str, &str)> = cause
                .args
                .iter()
                .map(|arg| (arg.name.as_str(), arg.text.as_str()))
                .collect();
            return args_of(&pairs);
        }
        match self.remedy.is_empty() {
            true => vec![("text", self.text.as_str().into())],
            false => vec![
                ("text", self.text.as_str().into()),
                ("remedy", self.remedy.as_str().into()),
            ],
        }
    }
}

/// A cause that rode as its code and flattened args, read back as a
/// diagnostic so a wrapped cause renders from its own catalog message.
#[derive(Debug)]
struct Flat {
    code: String,
    pairs: Vec<(String, String)>,
}

impl fmt::Display for Flat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for Flat {
    fn code(&self) -> &str {
        &self.code
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        let pairs: Vec<(&str, &str)> = self
            .pairs
            .iter()
            .map(|(name, text)| (name.as_str(), text.as_str()))
            .collect();
        args_of(&pairs)
    }
}

/// The args that `pairs` (a cause's flattened args: a wrapped cause's under
/// `<name>.<arg>`) name at the top: a name others extend is the cause it
/// wrapped, an integer's canonical digits a number, anything else text.
fn args_of<'a>(pairs: &[(&'a str, &str)]) -> Vec<(&'a str, Arg)> {
    let mut out = Vec::new();
    for (at, (name, value)) in pairs.iter().enumerate() {
        if name.contains('.') {
            continue;
        }
        let prefix = format!("{name}.");
        let inner: Vec<(String, String)> = pairs[at + 1..]
            .iter()
            .filter_map(|(n, v)| {
                n.strip_prefix(prefix.as_str())
                    .map(|rest| (rest.to_string(), (*v).to_string()))
            })
            .collect();
        let arg = if inner.is_empty() {
            match value.parse::<i64>() {
                Ok(n) if n.to_string() == *value => Arg::Int(n),
                _ => Arg::Str((*value).to_string()),
            }
        } else {
            Arg::Nested(Box::new(Flat {
                code: (*value).to_string(),
                pairs: inner,
            }))
        };
        out.push((*name, arg));
    }
    out
}

#[derive(Clone, PartialEq, Debug)]
pub enum RunRejection {
    /// An enqueue on a stream that already holds a run.
    AlreadyEnqueued,
    /// A command to a stream holding no run.
    NoRun,
    /// An enqueue on a stream whose stop was requested before it.
    StoppedBeforeEnqueue,
    /// An enqueue for an incarnation the session does not have open.
    NotTheOpenIncarnation { incarnation: u32, open: u32 },
    /// A turn queued while one is in flight.
    TurnInFlight { turn: u64 },
    /// A command to a run that has ended (the end fence).
    Ended,
    /// A stream whose root is not the run's derived root.
    NotItsStream,
    /// A child agent's run asked for with none of the environment
    /// credentials its engine authenticates with.
    NoCredential { engine: String, variables: String },
    /// A child agent's run whose engine's credential source names a file and
    /// no variable (owner ruling 53): only the human's primary session may
    /// use a file. `variables` are the ones the engine's built-in source
    /// accepts, to name in the source and export.
    FileOnlyCredential { engine: String, variables: String },
    /// A one-shot with no prompt from any door: it would ask nothing (ruling
    /// 73c).
    NoPrompt,
    /// A run on an engine this build cannot drive (ruling 73c): `known` are
    /// the ones it drives, comma separated.
    UnknownEngine { name: String, known: String },
    /// A launch that reads project-only settings (ruling 46's keys, D3) the
    /// project's own config says and the user has not trusted (step 8 U2,
    /// ruling 142): `paths`, their dotted paths, comma separated, sorted.
    UntrustedProjectSettings { paths: String },
    /// An answer to an ask the run does not hold.
    AskUnknown { request_id: String },
    /// An answer to an ask answered, expired or withdrawn already; `how` says
    /// which (`answered (<option>)`, `expired`, `withdrawn`).
    AskSettled { request_id: String, how: String },
    /// An answer naming an option the ask does not offer; `offered` is the
    /// ask's option ids, comma separated, in order.
    AskOptionNotOffered {
        request_id: String,
        option: String,
        offered: String,
    },
    /// A message given with the answer to an ask whose engine's answer carries
    /// none (ACP, Q6).
    AskMessageNotRelayed { request_id: String, engine: String },
    /// A grant asked for by a container runner on the home tree: its mounts
    /// were fixed at its launch, so only a new run can hold the write.
    NeedsRelaunch { tree: String },
    /// A grant ask that names nothing a gate could judge.
    GrantMalformed { why: String },
    /// A launch refused for more than one reason, or for one beside the plan's
    /// fatal findings (rulings 73, 73b, 73c): each refusal, in check order;
    /// `fatal_findings`, how many fatal findings the plan had too (the library says
    /// them). Its `count` is how many checks failed, the findings one of them.
    ///
    /// `findings` are those findings themselves where the refusing side had
    /// them to give (a child's launch); empty where the library says them.
    LaunchRefused {
        refusals: Vec<RunRejection>,
        fatal_findings: u32,
        findings: Vec<LaunchFinding>,
    },
}

impl RunRejection {
    /// The refusals this one stands for, in check order: an aggregate's
    /// own, else itself.
    pub fn refusals(&self) -> Vec<RunRejection> {
        match self {
            RunRejection::LaunchRefused { refusals, .. } => refusals.clone(),
            other => vec![other.clone()],
        }
    }

    /// The fatal findings an aggregate carries, in the order the plan gave.
    pub fn findings(&self) -> Vec<LaunchFinding> {
        match self {
            RunRejection::LaunchRefused { findings, .. } => findings.clone(),
            _ => Vec::new(),
        }
    }
}

impl fmt::Display for RunRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for RunRejection {
    fn code(&self) -> &str {
        match self {
            RunRejection::AlreadyEnqueued => code!("already-enqueued"),
            RunRejection::NoRun => code!("no-run"),
            RunRejection::StoppedBeforeEnqueue => code!("stopped-before-enqueue"),
            RunRejection::NotTheOpenIncarnation { .. } => code!("not-the-open-incarnation"),
            RunRejection::TurnInFlight { .. } => code!("turn-in-flight"),
            RunRejection::Ended => code!("ended"),
            RunRejection::NotItsStream => code!("not-its-stream"),
            RunRejection::NoCredential { .. } => code!("no-credential"),
            RunRejection::FileOnlyCredential { .. } => code!("file-only-credential"),
            RunRejection::NoPrompt => code!("no-prompt"),
            RunRejection::UnknownEngine { .. } => code!("unknown-engine"),
            RunRejection::UntrustedProjectSettings { .. } => {
                code!("untrusted-project-settings")
            }
            RunRejection::AskUnknown { .. } => code!("ask-unknown"),
            RunRejection::AskSettled { .. } => code!("ask-settled"),
            RunRejection::AskOptionNotOffered { .. } => code!("ask-option-not-offered"),
            RunRejection::AskMessageNotRelayed { .. } => code!("ask-message-not-relayed"),
            RunRejection::NeedsRelaunch { .. } => code!("needs-relaunch"),
            RunRejection::GrantMalformed { .. } => code!("grant-malformed"),
            RunRejection::LaunchRefused { .. } => code!("launch-refused"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            RunRejection::TurnInFlight { turn } => vec![("turn", (*turn).into())],
            RunRejection::NotTheOpenIncarnation { incarnation, open } => vec![
                ("incarnation", (*incarnation).into()),
                ("open", (*open).into()),
            ],
            RunRejection::NoCredential { engine, variables }
            | RunRejection::FileOnlyCredential { engine, variables } => vec![
                ("engine", engine.as_str().into()),
                ("variables", variables.as_str().into()),
            ],
            RunRejection::UnknownEngine { name, known } => vec![
                ("name", name.as_str().into()),
                ("known", known.as_str().into()),
            ],
            RunRejection::UntrustedProjectSettings { paths } => {
                vec![("paths", paths.as_str().into())]
            }
            RunRejection::AskUnknown { request_id } => {
                vec![("request_id", request_id.as_str().into())]
            }
            RunRejection::AskSettled { request_id, how } => vec![
                ("request_id", request_id.as_str().into()),
                ("how", how.as_str().into()),
            ],
            RunRejection::AskOptionNotOffered {
                request_id,
                option,
                offered,
            } => vec![
                ("request_id", request_id.as_str().into()),
                ("option", option.as_str().into()),
                ("offered", offered.as_str().into()),
            ],
            RunRejection::AskMessageNotRelayed { request_id, engine } => vec![
                ("request_id", request_id.as_str().into()),
                ("engine", engine.as_str().into()),
            ],
            RunRejection::NeedsRelaunch { tree } => vec![("tree", tree.as_str().into())],
            RunRejection::GrantMalformed { why } => vec![("why", why.as_str().into())],
            RunRejection::LaunchRefused {
                refusals,
                fatal_findings,
                ..
            } => vec![(
                "count",
                (refusals.len() as u64 + u64::from(*fatal_findings > 0)).into(),
            )],
            RunRejection::AlreadyEnqueued
            | RunRejection::NoRun
            | RunRejection::StoppedBeforeEnqueue
            | RunRejection::Ended
            | RunRejection::NotItsStream
            | RunRejection::NoPrompt => Vec::new(),
        }
    }
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every rejection, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(RunRejection::AlreadyEnqueued),
        Box::new(RunRejection::NoRun),
        Box::new(RunRejection::StoppedBeforeEnqueue),
        Box::new(RunRejection::NotTheOpenIncarnation {
            incarnation: 1,
            open: 2,
        }),
        Box::new(RunRejection::TurnInFlight { turn: 1 }),
        Box::new(RunRejection::Ended),
        Box::new(RunRejection::NotItsStream),
        Box::new(RunRejection::NoCredential {
            engine: "claude-code".to_string(),
            variables: "CLAUDE_CODE_OAUTH_TOKEN, ANTHROPIC_API_KEY".to_string(),
        }),
        Box::new(RunRejection::FileOnlyCredential {
            engine: "claude-code".to_string(),
            variables: "CLAUDE_CODE_OAUTH_TOKEN, ANTHROPIC_API_KEY".to_string(),
        }),
        Box::new(RunRejection::NoPrompt),
        Box::new(RunRejection::UnknownEngine {
            name: "bogus".to_string(),
            known: "claude-code, opencode".to_string(),
        }),
        Box::new(RunRejection::UntrustedProjectSettings {
            paths: "engines.claude-code.command".to_string(),
        }),
        Box::new(RunRejection::AskUnknown {
            request_id: "toolu_01".to_string(),
        }),
        Box::new(RunRejection::AskSettled {
            request_id: "toolu_01".to_string(),
            how: "answered (allow-once)".to_string(),
        }),
        Box::new(RunRejection::AskOptionNotOffered {
            request_id: "toolu_01".to_string(),
            option: "deny-always".to_string(),
            offered: "allow-once, deny".to_string(),
        }),
        Box::new(RunRejection::NeedsRelaunch {
            tree: "users/me/library".to_string(),
        }),
        Box::new(RunRejection::GrantMalformed {
            why: "no path".to_string(),
        }),
        Box::new(RunRejection::AskMessageNotRelayed {
            request_id: "toolu_01".to_string(),
            engine: "opencode".to_string(),
        }),
        Box::new(RunRejection::LaunchRefused {
            refusals: vec![RunRejection::NoPrompt],
            fatal_findings: 1,
            findings: Vec::new(),
        }),
        Box::new(LaunchFinding {
            text: "failed to load bundle \"hub/demo\"".to_string(),
            remedy: "run `ctxloom deps pull`".to_string(),
            finding: Default::default(),
        }),
        Box::new(LaunchFinding {
            text: "a finding with no remedy".to_string(),
            remedy: String::new(),
            finding: Default::default(),
        }),
    ]
}

#[cfg(test)]
#[path = "rejection.test.rs"]
mod tests;
