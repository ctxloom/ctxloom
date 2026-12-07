//! A container run's gate (design 8.1, 8.2). One run, one listener: the
//! bearer `<run>.<token>` of that run alone is admitted, compared in constant
//! time; the user bearer, another run's, a malformed one are a bare
//! UNAUTHENTICATED that says nothing of why (S11).
//!
//! What a run may send is a CLOSED list, deny by default
//! ([`run_allowlist`]): the coordinator commands a session uses to run its
//! own children and its own deliveries. No fact, no wake, no keep-alive, no
//! command only the user sends. The RPCs a run may call are `daemon-api`'s
//! `RunScoped` table.
//!
//! Evidence is the daemon's, never the caller's (8.2). [`RunGate::stamp`]
//! overwrites the requester of every guarded command with the run's own
//! session, addresses a delivery at the run's own session, and, on a
//! `LaunchChild`, replaces everything evidential: the child's project, root
//! and session, its trust, its environment and settings places, the
//! delegation limit and the launching program. The payload names only which
//! registered project, which harp, engine and agent. A launch the daemon can
//! derive nothing for carries the EMPTY target and is refused by the
//! aggregate (`sessions-child-target-missing`).

use std::sync::Arc;

use angzarr_coordinator::angzarr_ports::BoxFuture;
use angzarr_coordinator::{
    Allowlist, Arrival, BodyKind, Credential, Gate, Principal, Scheme, Unauthenticated,
};
use angzarr_embedded::v1::{command_page, CommandBook, Cover};
use angzarr_embedded::Payload;
use run_ports::{Bearer, Token, TokenDigest};
use sessions::{
    ChildEnvEntry, ChildProgram, DeliverMessages, LaunchChild, SessionCommand, TargetTrust,
};

use crate::gate::url;
use crate::identity::Identity;
use crate::stamp::stamped;

/// What a run's gate knows of its run, fixed when its listener opens.
#[derive(Clone, Debug, PartialEq)]
pub struct RunFacts {
    /// The run and the session it speaks for.
    pub identity: Identity,
    /// The project whose store the listener serves.
    pub project_id: String,
    /// The program that launched the run, in host terms: what a child's
    /// hooks run.
    pub client_program: ChildProgram,
}

/// What the daemon derives for one child launch from its registry, its
/// trust index and its own plan of the child (the one function
/// `CreateHandOff` plans and seals with).
#[derive(Clone, Debug, PartialEq)]
pub struct ChildEvidence {
    pub project_id: String,
    pub root: String,
    /// The child's stable session id, derived from its project and harp.
    pub session: String,
    pub trust: TargetTrust,
    pub env: Vec<ChildEnvEntry>,
    pub settings_places: Vec<ChildEnvEntry>,
}

/// The daemon's records a launch's evidence is read from. Synchronous: a
/// gate's stamp returns no error and holds no lock.
pub trait ChildPlans: Send + Sync {
    /// The evidence for the launch `asked`, or none: the project it names is
    /// not registered, or its plan failed.
    fn plan(&self, run: &RunFacts, asked: &LaunchChild) -> Option<ChildEvidence>;
}

/// The commands a run may send: deny by default. Each is one of the
/// session domain's, stamped by [`RunGate::stamp`].
pub fn run_allowlist() -> Allowlist {
    [
        url::<sessions::LaunchChild>(),
        url::<sessions::ClearChild>(),
        url::<sessions::SendMessage>(),
        url::<sessions::SetSessionTitle>(),
        url::<sessions::RequestRetitle>(),
        url::<sessions::DeliverMessages>(),
    ]
    .into_iter()
    .fold(Allowlist::none(), |list, url| {
        list.send(BodyKind::Command, url)
    })
}

/// The gate of ONE container run.
#[derive(Clone)]
pub struct RunGate {
    run: String,
    digest: TokenDigest,
    facts: RunFacts,
    delegation_limit: u32,
    plans: Arc<dyn ChildPlans>,
}

impl std::fmt::Debug for RunGate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunGate").field("run", &self.run).finish()
    }
}

impl RunGate {
    /// The gate of the run `run` (its UUID text) holding `token`, of which
    /// only the digest is kept.
    pub fn new(
        facts: &RunFacts,
        run: &str,
        token: &Token,
        delegation_limit: u32,
        plans: Arc<dyn ChildPlans>,
    ) -> RunGate {
        RunGate {
            run: run.to_string(),
            digest: token.digest(),
            facts: facts.clone(),
            delegation_limit,
            plans,
        }
    }

    /// Whether `credential` is this run's own bearer.
    fn is_this_run(&self, credential: &Credential) -> bool {
        credential.scheme() == Scheme::Bearer
            && std::str::from_utf8(credential.expose_secret())
                .ok()
                .and_then(|text| Bearer::parse(text).ok())
                .is_some_and(|(run, token)| self.run == run && self.digest.matches(&token))
    }

    /// `asked` with its evidence replaced by what the daemon derives.
    fn evidenced(&self, asked: LaunchChild) -> LaunchChild {
        let derived = self.plans.plan(&self.facts, &asked);
        let (project_id, root, session, trust, env, settings_places) = match derived {
            Some(found) => (
                found.project_id,
                found.root,
                found.session,
                found.trust,
                found.env,
                found.settings_places,
            ),
            None => Default::default(),
        };
        LaunchChild {
            child_project_id: project_id,
            child_root: root,
            child_session: session,
            trust,
            env,
            settings_places,
            delegation_limit: self.delegation_limit,
            client_program: self.facts.client_program.clone(),
            ..asked
        }
    }
}

impl Gate for RunGate {
    type Identity = Identity;

    fn identify<'a>(
        &'a self,
        arrival: Arrival,
        credential: Option<&'a Credential>,
    ) -> BoxFuture<'a, Result<Principal<Identity>, Unauthenticated>> {
        let _ = arrival;
        let admitted = credential.is_some_and(|credential| self.is_this_run(credential));
        Box::pin(async move {
            match admitted {
                true => Ok(Principal::new(self.facts.identity.clone(), run_allowlist())),
                false => Err(Unauthenticated),
            }
        })
    }

    /// The run's own streams, and any session stream: whether a child's
    /// stream is the run's to address is the session aggregate's owner rule
    /// over the stamped requester, which the cover alone cannot say.
    fn owns(&self, identity: &Identity, cover: &Cover) -> bool {
        *cover == identity.run_cover()
            || *cover == identity.session_cover()
            || cover.domain == sessions::SESSION_DOMAIN
    }

    fn stamp(&self, identity: &Identity, mut book: CommandBook) -> CommandBook {
        let Some(page) = book.page.as_mut() else {
            return book;
        };
        let Some(command_page::Body::Command(command)) = page.body.as_mut() else {
            return book;
        };
        let Some(Ok(decoded)) = command.payload.as_ref().map(SessionCommand::from_any) else {
            return book;
        };
        let requester = identity.requester(&self.facts.project_id);
        let stamped = match stamped(decoded, &requester) {
            SessionCommand::LaunchChild(asked) => self.evidenced(asked).into(),
            other => other,
        };
        if matches!(
            stamped,
            SessionCommand::DeliverMessages(DeliverMessages { .. })
        ) {
            book.cover = Some(identity.session_cover());
        }
        command.payload = Some(stamped.to_any());
        book
    }
}

#[cfg(test)]
#[path = "run_gate.test.rs"]
mod tests;
