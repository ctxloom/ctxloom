//! angzarr's judgement of a runner of the new core: it reports facts into its OWN session, and what a turn settled into its OWN worker,
//! of the types that the runs page lists for the policy `ToDaemon`, and nothing else. No command, no other fact, no other session or
//! worker, no read. A key whose run is over is no key
//! ([`RunKeys::revoke`]); a subscription that held it is shut at its next look.

use angzarr_coordinator::{
    Allowlist, Arrival, BodyKind, Credential, Gate, Principal, Unauthenticated,
};
use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::v1::Cover;
use angzarr_embedded::BoxFuture;

use crate::keys::{RunCaller, RunKeys};

/// The type of each fact that `ToDaemon` sends to the session, and no other. Made from the messages themselves, so that a fact that is
/// renamed is renamed here. `RecordNotSettled` is here too: a runner that cannot end the agent that was left says so of its own session
/// (the page names it). `RecordRunTakenOver` is one too: a run that goes on after a typed clear is a run of its own, with the key that the
/// daemon made for it from the end of the one before, and it tells its own session that it took over.
fn reported() -> Vec<String> {
    use session::domain::{
        RecordFirstWords, RecordModelChosen, RecordNotSettled, RecordRunEnded, RecordRunStarted,
        RecordRunTakenOver, RecordTitle,
    };
    use worker_v2::domain::RecordMessagesSettled;
    fn url<M: DomainMessage>() -> String {
        <M::Wire as prost::Name>::type_url()
    }
    vec![
        url::<RecordRunStarted>(),
        url::<RecordMessagesSettled>(),
        url::<RecordTitle>(),
        url::<RecordModelChosen>(),
        url::<RecordFirstWords>(),
        url::<RecordRunEnded>(),
        url::<RecordNotSettled>(),
        url::<RecordRunTakenOver>(),
    ]
}

/// The gate of the door of the new core.
pub struct SessionGate(pub RunKeys);

impl Gate for SessionGate {
    type Identity = RunCaller;

    fn identify<'a>(
        &'a self,
        _arrival: Arrival,
        credential: Option<&'a Credential>,
    ) -> BoxFuture<'a, Result<Principal<RunCaller>, Unauthenticated>> {
        let caller = credential
            .and_then(|c| std::str::from_utf8(c.expose_secret()).ok())
            .and_then(|bearer| self.0.identify(bearer))
            // A key that names no session is one of the old core: it speaks to no session.
            .filter(|caller| !caller.session.is_empty());
        Box::pin(std::future::ready(match caller {
            // A run whose end is on record takes no new fact for its session: what it still delivers goes to the projectors.
            Some(caller) if self.0.is_ended(&caller.run) => {
                Ok(Principal::new(caller, Allowlist::none()))
            }
            Some(caller) => Ok(Principal::new(
                caller,
                reported().into_iter().fold(Allowlist::none(), |list, url| {
                    list.send(BodyKind::Fact, url)
                }),
            )),
            None => Err(Unauthenticated),
        }))
    }

    /// Its own session, and the worker whose session it is: what a turn answered or had taken goes to the worker, which crosses it off.
    fn owns(&self, caller: &RunCaller, cover: &Cover) -> bool {
        let root = |own: [u8; 16]| {
            cover
                .root
                .as_ref()
                .is_some_and(|root| root.value.as_ref() == own.as_slice())
        };
        match cover.aggregate.as_str() {
            "session" => root(worker_rules::session_root(&caller.session)),
            // A one-off request has no worker: nothing of it is a worker's, whatever a worker is named. A worker's session is
            // `<worker>.<n>`; a one-off's is its own name, with no dot (the key's `worker` is not told for every run).
            "worker" => {
                worker_rules::session_of(&caller.run).contains('.')
                    && root(worker_rules::worker_root(worker_rules::run_worker(
                        &caller.run,
                    )))
            }
            _ => false,
        }
    }

    fn still_valid<'a>(&'a self, caller: &'a RunCaller) -> BoxFuture<'a, bool> {
        let alive = self.0.has(&caller.run);
        Box::pin(std::future::ready(alive))
    }
}
