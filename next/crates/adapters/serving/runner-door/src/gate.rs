//! The two gates over one judgement. local-serve's gate reads the header and asks [`RunVerifier`]; angzarr's gate is given the same
//! bearer and asks [`RunGate`]. Both ask [`RunKeys::identify`], so a key that opens the one opens the other as the same run.

use angzarr_coordinator::{
    Allowlist, Arrival, BodyKind, Credential, Gate, Principal, ReadOp, Unauthenticated,
};
use angzarr_embedded::v1::Cover;
use angzarr_embedded::BoxFuture;
use local_serve::{BearerVerifier, Judging, Verdict};
use tonic::codegen::http::Extensions;

use crate::keys::{RunCaller, RunKeys};

/// local-serve's judgement: a key of a live run is admitted, and the request carries who it names ([`RunCaller`]).
pub struct RunVerifier(pub RunKeys);

impl BearerVerifier for RunVerifier {
    fn verify<'a>(&'a self, bearer: &'a str) -> Judging<'a> {
        let verdict = match self.0.identify(bearer) {
            Some(caller) => {
                let mut extensions = Extensions::new();
                extensions.insert(caller);
                Verdict::Admit(extensions)
            }
            None => Verdict::Refuse,
        };
        Box::pin(std::future::ready(verdict))
    }
}

/// The type of each fact that a runner reports to its worker, and no other: what its run's policy sends, and the fact by which the runner
/// says that it lives. Made from the messages themselves, so that a fact that is renamed is renamed here.
fn reported() -> Vec<String> {
    use angzarr_embedded::markup::DomainMessage;
    use worker::domain::{
        RecordAgentStarted, RecordAskEnded, RecordAsked, RecordClearTaken, RecordHandedOver,
        RecordLimitWaiting, RecordRunEnded, RecordRunnerConnected, RecordStopTaken, RecordTurnDone,
    };
    fn url<M: DomainMessage>() -> String {
        <M::Wire as prost::Name>::type_url()
    }
    vec![
        url::<RecordRunnerConnected>(),
        url::<RecordAgentStarted>(),
        url::<RecordHandedOver>(),
        url::<RecordAsked>(),
        url::<RecordAskEnded>(),
        url::<RecordLimitWaiting>(),
        url::<RecordStopTaken>(),
        url::<RecordClearTaken>(),
        url::<RecordTurnDone>(),
        url::<RecordRunEnded>(),
    ]
}

/// angzarr's judgement of the same bearer: the principal is the run's caller; it reads and follows the record of its own worker, and
/// records the facts that a runner reports into it. It sends no command, no other fact, and nothing into another stream.
pub struct RunGate(pub RunKeys);

impl Gate for RunGate {
    type Identity = RunCaller;

    fn identify<'a>(
        &'a self,
        _arrival: Arrival,
        credential: Option<&'a Credential>,
    ) -> BoxFuture<'a, Result<Principal<RunCaller>, Unauthenticated>> {
        let caller = credential
            .and_then(|c| std::str::from_utf8(c.expose_secret()).ok())
            .and_then(|bearer| self.0.identify(bearer));
        Box::pin(std::future::ready(match caller {
            Some(caller) => Ok(Principal::new(
                caller,
                reported().into_iter().fold(
                    Allowlist::none()
                        .read(ReadOp::Events)
                        .read(ReadOp::Subscribe),
                    |list, url| list.send(BodyKind::Fact, url),
                ),
            )),
            None => Err(Unauthenticated),
        }))
    }

    fn owns(&self, caller: &RunCaller, cover: &Cover) -> bool {
        let own = worker_rules::worker_root(&caller.worker);
        cover.aggregate == "worker"
            && cover
                .root
                .as_ref()
                .is_some_and(|root| root.value.as_ref() == own.as_slice())
    }

    /// A key that was revoked while a subscription held it shuts that subscription at its next look.
    fn still_valid<'a>(&'a self, caller: &'a RunCaller) -> BoxFuture<'a, bool> {
        let alive = self.0.has(&caller.run);
        Box::pin(std::future::ready(alive))
    }
}
