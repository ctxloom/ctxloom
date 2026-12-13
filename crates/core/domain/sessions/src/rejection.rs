//! Why a command to a session, or to a name's claim, was refused.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SessionRejection {
    /// A mint on a stream that already holds a session.
    SessionExists { harp: String },
    /// A command to a stream holding no session.
    NoSession,
    /// A harp that cannot be a session's name; `reason` is one of `empty`,
    /// `directory`, `separator`, `control`, `whitespace` (Go's
    /// `harp.Validate`).
    HarpInvalid { harp: String, reason: String },
    /// A resource name that is not one (owner, 2026-11-12, slice 2 B3):
    /// `reason` is `shape`, or the harp grammar's for the segment.
    NameMalformed { name: String, reason: String },
    /// A claim on a name another session holds.
    NamesTaken { harp: String },
    /// A release of a name nobody holds.
    NoClaim,
    /// A release by a session that does not hold the name.
    NotHolder { harp: String },
    /// A command from a session that is not the target's owner (D25, S-f);
    /// `requester` is its stable id.
    NotOwner { requester: String },
    /// A message, a clear or a wake to a closed session (K1).
    SessionClosed { harp: String },
    /// A child launched by a closed owner.
    OwnerClosed { harp: String },
    /// A child launched by an owner with no incarnation running.
    NoOpenIncarnation { harp: String },
    /// A child past the owner's delegation limit.
    DelegationLimit { limit: u64, open: u64 },
    /// A child in another repository that has not passed the trust check.
    UntrustedTarget { root: String },
    /// A launch whose target is not named: `field` of it is empty.
    ChildTargetMissing { field: String },
    /// A command that evidences nothing of what it computed a value from
    /// (`field` names the absent evidence): a client older than the evidence.
    EvidenceMissing { field: String },
    /// Evidence computed from a file the library stream no longer holds as
    /// supplied: `supplied` is the id the station read, `recorded` the id
    /// the stream holds (empty: never observed).
    EvidenceStale {
        tree: String,
        path: String,
        supplied: String,
        recorded: String,
    },
    /// A launch naming an isolation axis empty or outside its vocabulary.
    IsolationAxisInvalid { axis: String, value: String },
    /// A child launched less contained than its owner.
    LessContainedChild { owner: String, child: String },
    /// A delivery the recipient's engine cannot honour (S-c): its word, the
    /// engine, and the words the engine does take (comma-separated).
    DeliveryUnsupported {
        delivery: String,
        engine: String,
        takes: String,
    },
    /// A message to a session nobody can wake: no watch of it is open.
    NotWakeable { harp: String },
    /// A wake while another is outstanding (the terminal wake).
    WakeOutstanding { nonce: String },
    /// A resume of a name no session holds (owner ruling 115).
    SessionUnknown { harp: String },
    /// A resume of a session `session remove` destroyed.
    SessionDestroyed { harp: String },
    /// A resume of a running session: its run is open, or its last
    /// incarnation has not ended.
    SessionRunning { harp: String },
    /// A resume of a session whose engine bound no native session.
    NoNativeSession { harp: String },
    /// A restart of a session with no incarnation open (Stage 2a).
    NoRunToRestart { harp: String },
    /// A resume on another engine than the session's.
    EngineMismatch {
        harp: String,
        engine: String,
        asked: String,
    },
    /// A resume asked for another workspace axis than the session's.
    WorkspaceMismatch {
        harp: String,
        workspace: String,
        asked: String,
    },
    /// A re-host of a child re-hosted `limit` times or more in the last
    /// hour (S47): `recent` is how many.
    RehostBudgetSpent {
        harp: String,
        limit: u32,
        recent: u32,
    },
    /// A removal of a session whose lock does not prove its owner ended,
    /// without `--even-if-live` (O2); `reason` says why.
    SessionLive { harp: String, reason: String },
    /// A removal of a session marked keep (O2).
    SessionKept { harp: String },
    /// A removal within the transcript retention (O2); `detail` says how.
    WithinRetention { harp: String, detail: String },
    /// A removal of a session whose held lock keeps its directory from
    /// being moved (D18, Windows), `--even-if-live` or not; `lock` is its
    /// path.
    SessionLockHeld { harp: String, lock: String },
    /// A removal a spared or skipped worktree keeps from being whole (O2).
    KeepsSession {
        harp: String,
        spared: u64,
        skipped: u64,
    },
}

/// Its key and args, never English (angzarr decision 14.37).
impl fmt::Display for SessionRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl SessionRejection {
    /// The args of the refusals of a launch and of the owner rule.
    fn launch_args(&self) -> Vec<(&str, Arg)> {
        match self {
            SessionRejection::NotOwner { requester } => {
                vec![("requester", requester.as_str().into())]
            }
            SessionRejection::DelegationLimit { limit, open } => {
                vec![("limit", (*limit).into()), ("open", (*open).into())]
            }
            SessionRejection::UntrustedTarget { root } => vec![("root", root.as_str().into())],
            SessionRejection::ChildTargetMissing { field }
            | SessionRejection::EvidenceMissing { field } => {
                vec![("field", field.as_str().into())]
            }
            SessionRejection::EvidenceStale {
                tree,
                path,
                supplied,
                recorded,
            } => vec![
                ("tree", tree.as_str().into()),
                ("path", path.as_str().into()),
                ("supplied", supplied.as_str().into()),
                ("recorded", recorded.as_str().into()),
            ],
            SessionRejection::IsolationAxisInvalid { axis, value } => {
                vec![
                    ("axis", axis.as_str().into()),
                    ("value", value.as_str().into()),
                ]
            }
            SessionRejection::LessContainedChild { owner, child } => {
                vec![
                    ("owner", owner.as_str().into()),
                    ("child", child.as_str().into()),
                ]
            }
            _ => Vec::new(),
        }
    }
}

impl Diagnostic for SessionRejection {
    fn code(&self) -> &str {
        match self {
            SessionRejection::SessionExists { .. } => code!("session-exists"),
            SessionRejection::NoSession => code!("no-session"),
            SessionRejection::HarpInvalid { .. } => code!("harp-invalid"),
            SessionRejection::NameMalformed { .. } => code!("name-malformed"),
            SessionRejection::NamesTaken { .. } => code!("names-taken"),
            SessionRejection::NoClaim => code!("no-claim"),
            SessionRejection::NotHolder { .. } => code!("not-holder"),
            SessionRejection::NotOwner { .. } => code!("not-owner"),
            SessionRejection::SessionClosed { .. } => code!("session-closed"),
            SessionRejection::OwnerClosed { .. } => code!("owner-closed"),
            SessionRejection::NoOpenIncarnation { .. } => code!("no-open-incarnation"),
            SessionRejection::DelegationLimit { .. } => code!("delegation-limit"),
            SessionRejection::UntrustedTarget { .. } => code!("untrusted-target"),
            SessionRejection::ChildTargetMissing { .. } => code!("child-target-missing"),
            SessionRejection::EvidenceMissing { .. } => code!("evidence-missing"),
            SessionRejection::EvidenceStale { .. } => code!("evidence-stale"),
            SessionRejection::IsolationAxisInvalid { .. } => code!("isolation-axis-invalid"),
            SessionRejection::LessContainedChild { .. } => code!("less-contained-child"),
            SessionRejection::DeliveryUnsupported { .. } => code!("delivery-unsupported"),
            SessionRejection::NotWakeable { .. } => code!("not-wakeable"),
            SessionRejection::WakeOutstanding { .. } => code!("wake-outstanding"),
            SessionRejection::SessionUnknown { .. } => code!("session-unknown"),
            SessionRejection::SessionDestroyed { .. } => code!("session-destroyed"),
            SessionRejection::SessionRunning { .. } => code!("session-running"),
            SessionRejection::NoNativeSession { .. } => code!("no-native-session"),
            SessionRejection::NoRunToRestart { .. } => code!("no-run-to-restart"),
            SessionRejection::EngineMismatch { .. } => code!("engine-mismatch"),
            SessionRejection::WorkspaceMismatch { .. } => code!("workspace-mismatch"),
            SessionRejection::RehostBudgetSpent { .. } => code!("rehost-budget-spent"),
            SessionRejection::SessionLive { .. } => code!("session-live"),
            SessionRejection::SessionKept { .. } => code!("session-kept"),
            SessionRejection::WithinRetention { .. } => code!("within-retention"),
            SessionRejection::KeepsSession { .. } => code!("keeps-session"),
            SessionRejection::SessionLockHeld { .. } => code!("session-lock-held"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            SessionRejection::SessionExists { harp }
            | SessionRejection::NamesTaken { harp }
            | SessionRejection::NotHolder { harp }
            | SessionRejection::SessionClosed { harp }
            | SessionRejection::OwnerClosed { harp }
            | SessionRejection::NoOpenIncarnation { harp }
            | SessionRejection::SessionUnknown { harp }
            | SessionRejection::SessionDestroyed { harp }
            | SessionRejection::SessionRunning { harp }
            | SessionRejection::SessionKept { harp }
            | SessionRejection::NoRunToRestart { harp }
            | SessionRejection::NotWakeable { harp }
            | SessionRejection::NoNativeSession { harp } => vec![("harp", harp.as_str().into())],
            SessionRejection::SessionLive { harp, reason }
            | SessionRejection::HarpInvalid { harp, reason } => vec![
                ("harp", harp.as_str().into()),
                ("reason", reason.as_str().into()),
            ],
            SessionRejection::SessionLockHeld { harp, lock } => vec![
                ("harp", harp.as_str().into()),
                ("lock", lock.as_str().into()),
            ],
            SessionRejection::WithinRetention { harp, detail } => vec![
                ("harp", harp.as_str().into()),
                ("detail", detail.as_str().into()),
            ],
            SessionRejection::KeepsSession {
                harp,
                spared,
                skipped,
            } => vec![
                ("harp", harp.as_str().into()),
                ("spared", (*spared).into()),
                ("skipped", (*skipped).into()),
            ],
            SessionRejection::NotOwner { .. }
            | SessionRejection::DelegationLimit { .. }
            | SessionRejection::UntrustedTarget { .. }
            | SessionRejection::ChildTargetMissing { .. }
            | SessionRejection::EvidenceMissing { .. }
            | SessionRejection::EvidenceStale { .. }
            | SessionRejection::IsolationAxisInvalid { .. }
            | SessionRejection::LessContainedChild { .. } => self.launch_args(),
            SessionRejection::DeliveryUnsupported {
                delivery,
                engine,
                takes,
            } => vec![
                text("delivery", delivery),
                text("engine", engine),
                text("takes", takes),
            ],
            SessionRejection::WakeOutstanding { nonce } => vec![("nonce", nonce.as_str().into())],
            SessionRejection::EngineMismatch {
                harp,
                engine,
                asked,
            } => vec![
                text("harp", harp),
                text("engine", engine),
                text("asked", asked),
            ],
            SessionRejection::WorkspaceMismatch {
                harp,
                workspace,
                asked,
            } => vec![
                text("harp", harp),
                text("workspace", workspace),
                text("asked", asked),
            ],
            SessionRejection::RehostBudgetSpent {
                harp,
                limit,
                recent,
            } => vec![
                ("harp", harp.as_str().into()),
                ("limit", u64::from(*limit).into()),
                ("recent", u64::from(*recent).into()),
            ],
            SessionRejection::NoSession | SessionRejection::NoClaim => Vec::new(),
            SessionRejection::NameMalformed { name, reason } => vec![
                ("name", name.as_str().into()),
                ("reason", reason.as_str().into()),
            ],
        }
    }
}

/// A text argument named `name`.
fn text<'a>(name: &'a str, value: &str) -> (&'a str, Arg) {
    (name, value.into())
}

/// This crate's en-US messages, its name first: what an edge's catalog
/// embeds to render its diagnostics.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every rejection, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let mut samples = rejection_samples();
    samples.push(Box::new(crate::IdInvalid {
        id: "r-1".to_string(),
    }));
    samples
}

/// The samples of the session and name-claim rejections.
#[cfg(any(test, feature = "test-support"))]
fn rejection_samples() -> Vec<Box<dyn Diagnostic>> {
    let harp = || "amber-swift-owl".to_string();
    vec![
        Box::new(SessionRejection::SessionExists { harp: harp() }),
        Box::new(SessionRejection::NoSession),
        Box::new(SessionRejection::HarpInvalid {
            harp: "a/b".to_string(),
            reason: "separator".to_string(),
        }),
        Box::new(SessionRejection::NameMalformed {
            name: "projects/calm-otter/owl".to_string(),
            reason: "shape".to_string(),
        }),
        Box::new(SessionRejection::NamesTaken { harp: harp() }),
        Box::new(SessionRejection::NoClaim),
        Box::new(SessionRejection::NotHolder { harp: harp() }),
        Box::new(SessionRejection::NotOwner {
            requester: "0b0e5f4e-7c1d-4f6a-9d3e-2a1b0c9d8e7f".to_string(),
        }),
        Box::new(SessionRejection::SessionClosed { harp: harp() }),
        Box::new(SessionRejection::OwnerClosed { harp: harp() }),
        Box::new(SessionRejection::NoOpenIncarnation { harp: harp() }),
        Box::new(SessionRejection::DelegationLimit { limit: 2, open: 2 }),
        Box::new(SessionRejection::UntrustedTarget {
            root: "/work/other".to_string(),
        }),
        Box::new(SessionRejection::ChildTargetMissing {
            field: "child_root".to_string(),
        }),
        Box::new(SessionRejection::EvidenceMissing {
            field: "output_sources".to_string(),
        }),
        Box::new(SessionRejection::EvidenceStale {
            tree: "users/me/library".to_string(),
            path: "config.yaml".to_string(),
            supplied: "aa".to_string(),
            recorded: "bb".to_string(),
        }),
        Box::new(SessionRejection::IsolationAxisInvalid {
            axis: "runtime".to_string(),
            value: "kubernetes".to_string(),
        }),
        Box::new(SessionRejection::LessContainedChild {
            owner: "container-rootless".to_string(),
            child: "host".to_string(),
        }),
        Box::new(SessionRejection::DeliveryUnsupported {
            delivery: "urgent".to_string(),
            engine: "opencode".to_string(),
            takes: "wake, steer, interrupt".to_string(),
        }),
        Box::new(SessionRejection::NotWakeable { harp: harp() }),
        Box::new(SessionRejection::WakeOutstanding {
            nonce: "0123456789abcdef".to_string(),
        }),
        Box::new(SessionRejection::SessionUnknown { harp: harp() }),
        Box::new(SessionRejection::SessionDestroyed { harp: harp() }),
        Box::new(SessionRejection::SessionRunning { harp: harp() }),
        Box::new(SessionRejection::NoNativeSession { harp: harp() }),
        Box::new(SessionRejection::NoRunToRestart { harp: harp() }),
        Box::new(SessionRejection::EngineMismatch {
            harp: harp(),
            engine: "claude-code".to_string(),
            asked: "opencode".to_string(),
        }),
        Box::new(SessionRejection::WorkspaceMismatch {
            harp: harp(),
            workspace: "worktree".to_string(),
            asked: "none".to_string(),
        }),
        Box::new(SessionRejection::RehostBudgetSpent {
            harp: harp(),
            limit: 60,
            recent: 60,
        }),
        Box::new(SessionRejection::SessionLive {
            harp: harp(),
            reason: "its run is open: the owner is alive and running".to_string(),
        }),
        Box::new(SessionRejection::SessionKept { harp: harp() }),
        Box::new(SessionRejection::WithinRetention {
            harp: harp(),
            detail: "it ended 2026-11-18T03:00:00Z".to_string(),
        }),
        Box::new(SessionRejection::KeepsSession {
            harp: harp(),
            spared: 1,
            skipped: 0,
        }),
        Box::new(SessionRejection::SessionLockHeld {
            harp: harp(),
            lock: "C:/home/u/.ctxloom/projects/p-1/locks/amber-swift-owl.lock".to_string(),
        }),
    ]
}
