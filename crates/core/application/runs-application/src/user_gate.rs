//! The user daemon's gate (slice 2, the separation model): ONE principal,
//! the user. A caller is admitted when it presents the user bearer the
//! daemon minted at its start (T12, read from the 0600 discovery file);
//! the daemon keeps only its SHA-256, in memory, and compares in constant
//! time. Anything else (no credential, another bearer, a run's composite
//! bearer, another scheme) is a bare UNAUTHENTICATED that says nothing of why
//! (S11).
//!
//! Authenticated means the user: the principal may send every command and
//! fact the session domain handles (angzarr's allowlist is a closed list, so
//! it is that domain's whole list, read from the aggregate) and the runs
//! domain's `RequestStop` (U4: a hosted one-shot's stop) and the frontend's
//! reports of its terminal session (U5), and owns every
//! stream the daemon reaches. The bearer keeps NON-USER callers off the
//! socket (other users, web pages, containers, machines); it separates
//! nothing among the user's own processes, which can all read the file.

use angzarr_coordinator::angzarr_ports::BoxFuture;
use angzarr_coordinator::{
    Allowlist, Arrival, BodyKind, Credential, Gate, Principal, Scheme, Unauthenticated,
};
use angzarr_embedded::v1::{CommandBook, Cover, Uuid};
use angzarr_embedded::Payload;

use run_ports::{Token, TokenDigest};
use sessions::{LaunchChild, SessionCommand};

use crate::gate::url;

/// Who the daemon's gate admits: the user, the one principal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct User;

/// What the daemon holds of the grants its sessions' launches recorded: where
/// the gate reads the evidence a `LaunchChild` is decided on, so the aggregate
/// itself reads no projection (rule 5).
pub trait DelegationLimits: Send + Sync {
    /// The delegation limit the session whose stream root is `session` was
    /// granted; none: no grant is recorded for it (a primary's).
    fn limit_of(&self, session: &Uuid) -> Option<u32>;
}

/// Where the daemon's projects keep their sessions' outputs, as each
/// project's config says: where the gate reads the outputs folder a
/// `LaunchChild` is minted with, so no client names one.
pub trait ChildOutputs: Send + Sync {
    /// The outputs folder of the child `launch` names, launched by the
    /// session whose stream root is `owner`; none: it cannot be read.
    fn output_dir(&self, owner: &Uuid, launch: &LaunchChild) -> Option<String>;
}

/// The gate over the user bearer's digest. Its `Debug` shows no secret: it
/// holds none.
#[derive(Clone)]
pub struct UserGate {
    digest: TokenDigest,
    /// The delegation limit the gate stamps as the evidence of a
    /// `LaunchChild` whose owner holds no recorded grant: the client names
    /// none.
    delegation_limit: u32,
    /// The grants recorded, which the owner's own limit is read from.
    limits: Option<std::sync::Arc<dyn DelegationLimits>>,
    /// Where the outputs folder of a launch is read from; none: it is left
    /// as the launch said.
    outputs: Option<std::sync::Arc<dyn ChildOutputs>>,
    /// What seals the launch of every `LaunchChild` it admits; none: the
    /// values a client sent in the clear are dropped.
    sealing: Option<std::sync::Arc<dyn crate::LaunchSealing>>,
}

impl std::fmt::Debug for UserGate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UserGate").finish_non_exhaustive()
    }
}

impl UserGate {
    /// The gate of the daemon that minted `bearer`; only its digest is kept.
    /// A launch is stamped the default delegation limit.
    pub fn new(bearer: &Token) -> UserGate {
        UserGate {
            digest: bearer.digest(),
            delegation_limit: sessions::DEFAULT_DELEGATION_LIMIT,
            limits: None,
            outputs: None,
            sealing: None,
        }
    }

    /// This gate sealing the launch of every `LaunchChild` it admits with
    /// `sealing`, before the command reaches its owner.
    pub fn with_sealing(self, sealing: std::sync::Arc<dyn crate::LaunchSealing>) -> UserGate {
        UserGate {
            sealing: Some(sealing),
            ..self
        }
    }

    /// This gate stamping a launch with its owner's recorded grant's limit.
    pub fn with_limits(self, limits: std::sync::Arc<dyn DelegationLimits>) -> UserGate {
        UserGate {
            limits: Some(limits),
            ..self
        }
    }

    /// This gate stamping the outputs folder of every `LaunchChild` it
    /// admits from `outputs`: a launch it cannot read one for leaves with
    /// none.
    pub fn with_outputs(self, outputs: std::sync::Arc<dyn ChildOutputs>) -> UserGate {
        UserGate {
            outputs: Some(outputs),
            ..self
        }
    }

    /// This gate stamping `limit` as the delegation limit of every
    /// `LaunchChild` it admits.
    pub fn with_delegation_limit(self, limit: u32) -> UserGate {
        UserGate {
            delegation_limit: limit,
            ..self
        }
    }
}

/// What the user may send: every command and fact of the session domain,
/// the runs domain's `RequestStop` (U4: a hosted one-shot's command stops
/// its run on a signal, API Q11), and the facts a frontend reports of the
/// terminal session it started (U5, S17: `RecordRunnerStarted`, `RecordRunExited`,
/// `RecordLaunchFailed`), and a project's trust given and taken back (step 8
/// U1: `GrantTrust`, `RevokeTrust`), and an ask answered and withdrawn (step
/// 8 U4: `AnswerApproval`, `RecordApprovalWithdrawn`), and the library
/// domain's operations and facts (step 10a U0: the five commands, and
/// `RecordTreeObserved`, `RecordStepDone`, `RecordStepFailed`; the daemon
/// records them in process, and the coordinator's admission lists every
/// message the user may send).
///
/// A removal intent is the destroy build's alone (R-purge-plain): its
/// `RemoveSession` command and `RecordRemovalStepDone` fact are admitted only
/// under the `purge` feature, so a default-build client cannot record a
/// removal whose `PurgeStreams` step no default-build code would ever resume.
/// Generated commands are not feature-gated (angzarr's generator names them
/// whatever the features), so the list is built WITHOUT the pair, and only
/// the destroy build adds it back: in the default build no code admits it.
pub fn user_allowlist() -> Allowlist {
    let list = without_removal();
    #[cfg(feature = "purge")]
    let list = with_removal(list);
    list
}

/// Whether this build is the destroy build.
#[cfg(all(test, feature = "purge"))]
pub(crate) const DESTRUCTIVE: bool = true;
/// Whether this build is the destroy build.
#[cfg(all(test, not(feature = "purge")))]
pub(crate) const DESTRUCTIVE: bool = false;

/// [`user_allowlist`] for the destroy build (`destructive`) or the default
/// one, whatever this crate was built with: what the tests of both read.
#[cfg(test)]
pub(crate) fn allowlist_for(destructive: bool) -> Allowlist {
    let list = without_removal();
    if destructive {
        with_removal(list)
    } else {
        list
    }
}

/// `list` with the removal pair the destroy build admits: a session's
/// `RemoveSession` and `RecordRemovalStepDone`. Absent from the default
/// build.
#[cfg(any(test, feature = "purge"))]
fn with_removal(list: Allowlist) -> Allowlist {
    list.send(BodyKind::Command, url::<sessions::RemoveSession>())
        .send(BodyKind::Fact, url::<sessions::RecordRemovalStepDone>())
}

/// What the user may send, but for a session's removal intent, as (kind,
/// type URL) pairs.
fn entries_without_removal() -> Vec<(BodyKind, String)> {
    let removal_command = url::<sessions::RemoveSession>();
    let removal_fact = url::<sessions::RecordRemovalStepDone>();
    let commands = <sessions::SessionCommand as Payload>::type_urls();
    let facts = <sessions::SessionFact as Payload>::type_urls();
    let commands = commands
        .into_iter()
        .filter(|url| *url != removal_command)
        .map(|url| (BodyKind::Command, url));
    let facts = facts
        .into_iter()
        .filter(|url| *url != removal_fact)
        .map(|url| (BodyKind::Fact, url));
    let stop = (BodyKind::Command, url::<runs::RequestStop>());
    // U5: a frontend's reports of the terminal session it started, keyed
    // by their run (a stray one is a DUPLICATE, or names no run).
    let capture = crate::capture_fact_urls();
    let reports = [
        url::<runs::RecordRunnerStarted>(),
        url::<runs::RecordRunExited>(),
        url::<runs::RecordLaunchFailed>(),
        url::<runs::RecordLeaseTaken>(),
    ]
    .into_iter()
    .chain(capture)
    .map(|url| (BodyKind::Fact, url));
    // Step 8 U1: the user's trust in a project, given and taken back.
    let trust = [url::<trust::GrantTrust>(), url::<trust::RevokeTrust>()]
        .into_iter()
        .map(|url| (BodyKind::Command, url));
    // Step 8 U4: the user's answer to an ask, and an engine's withdrawal of
    // its ask (`mcp serve`, on `notifications/cancelled`). The ask itself
    // is the daemon's own (`CreateApproval`, D10), never sent.
    let approvals = [
        (BodyKind::Command, url::<runs::AnswerRunAsk>()),
        (BodyKind::Fact, url::<runs::RecordRunAskWithdrawn>()),
    ];
    // Step 10a U0: the library domain, read from its aggregate.
    let library = <library_tree::LibraryCommand as Payload>::type_urls()
        .into_iter()
        .map(|url| (BodyKind::Command, url))
        .chain(
            <library_tree::LibraryFact as Payload>::type_urls()
                .into_iter()
                .map(|url| (BodyKind::Fact, url)),
        );
    commands
        .chain(facts)
        .chain(std::iter::once(stop))
        .chain(reports)
        .chain(trust)
        .chain(approvals)
        .chain(library)
        .collect()
}

/// What the user may send, as (kind, type URL) pairs: the one list
/// [`user_allowlist`] folds and the re-cut ([`crate::user_allowlist_recut`])
/// filters.
pub(crate) fn user_entries() -> Vec<(BodyKind, String)> {
    let entries = entries_without_removal();
    #[cfg(feature = "purge")]
    let entries = entries
        .into_iter()
        .chain([
            (BodyKind::Command, url::<sessions::RemoveSession>()),
            (BodyKind::Fact, url::<sessions::RecordRemovalStepDone>()),
        ])
        .collect();
    entries
}

/// What the user may send, but for a session's removal intent.
fn without_removal() -> Allowlist {
    entries_without_removal()
        .into_iter()
        .fold(Allowlist::none(), |list, (kind, url)| list.send(kind, url))
}

impl UserGate {
    /// Whether `credential` is the user bearer: its text is a token whose
    /// digest is this gate's, compared in constant time.
    fn is_the_user(&self, credential: &Credential) -> bool {
        credential.scheme() == Scheme::Bearer
            && std::str::from_utf8(credential.expose_secret())
                .ok()
                .and_then(|text| Token::from_text(text).ok())
                .is_some_and(|token| self.digest.matches(&token))
    }
}

impl Gate for UserGate {
    type Identity = User;

    fn identify<'a>(
        &'a self,
        arrival: Arrival,
        credential: Option<&'a Credential>,
    ) -> BoxFuture<'a, Result<Principal<User>, Unauthenticated>> {
        // The arrival adds nothing: the listener binds loopback alone.
        let _ = arrival;
        let admitted = credential.is_some_and(|credential| self.is_the_user(credential));
        Box::pin(async move {
            match admitted {
                true => Ok(Principal::new(User, user_allowlist())),
                false => Err(Unauthenticated),
            }
        })
    }

    /// Every stream the daemon reaches is the user's.
    fn owns(&self, identity: &User, cover: &Cover) -> bool {
        let _ = (identity, cover);
        true
    }

    /// A `LaunchChild`'s delegation limit is the daemon's evidence, not the
    /// client's: whatever the command said, it is its owner's recorded grant's,
    /// else this gate's.
    fn stamp(&self, identity: &User, mut book: CommandBook) -> CommandBook {
        let _ = identity;
        let owner = book.cover.as_ref().and_then(|cover| cover.root.clone());
        let Some(page) = book.page.as_mut() else {
            return book;
        };
        if let Some(Ok(SessionCommand::LaunchChild(asked))) =
            page.payload.as_ref().map(SessionCommand::from_any)
        {
            let granted = owner
                .as_ref()
                .zip(self.limits.as_ref())
                .and_then(|(owner, limits)| limits.limit_of(owner));
            let output_dir = match (&self.outputs, owner.as_ref()) {
                (Some(outputs), Some(owner)) => {
                    outputs.output_dir(owner, &asked).unwrap_or_default()
                }
                (Some(_), None) => String::new(),
                (None, _) => asked.output_dir.clone(),
            };
            let evidenced = LaunchChild {
                delegation_limit: granted.unwrap_or(self.delegation_limit),
                output_dir,
                ..asked
            };
            // The daemon seals the one call: the launch the owner records is
            // the sealing's, made on the evidence stamped above.
            let sealed = crate::launch_sealing::sealed_by(self.sealing.as_deref(), evidenced);
            page.payload = Some(SessionCommand::from(sealed).to_any());
        }
        book
    }
}

#[cfg(test)]
#[path = "user_gate.test.rs"]
mod tests;
