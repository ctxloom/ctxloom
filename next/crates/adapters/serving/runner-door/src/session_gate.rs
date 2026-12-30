//! angzarr's judgement of a runner of the new core: it reports facts into its OWN session, of the types that the runs page lists for the
//! policy `ToDaemon`, and nothing else. No command, no other fact, no other session, no read. A key whose run is over is no key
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
        RecordFirstWords, RecordMessagesSettled, RecordModelChosen, RecordNotSettled,
        RecordRunEnded, RecordRunStarted, RecordRunTakenOver, RecordTitle,
    };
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

    fn owns(&self, caller: &RunCaller, cover: &Cover) -> bool {
        let own = worker_rules::session_root(&caller.session);
        cover.aggregate == "session"
            && cover
                .root
                .as_ref()
                .is_some_and(|root| root.value.as_ref() == own.as_slice())
    }

    fn still_valid<'a>(&'a self, caller: &'a RunCaller) -> BoxFuture<'a, bool> {
        let alive = self.0.has(&caller.run);
        Box::pin(std::future::ready(alive))
    }
}
