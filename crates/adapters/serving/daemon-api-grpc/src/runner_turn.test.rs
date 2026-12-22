//! The runner service's Turn stream (design 3.3): a turn's feeds announced
//! down the control stream with `TurnReady`, served when the runner opens the
//! turn, and what the runner's engine would not take given back to the
//! daemon. Driven over a real listener, as a runner dials it.

use std::sync::Arc;

use daemon_proto::runner::service::runner_service_client::RunnerServiceClient;
use daemon_proto::runner::{
    attach_response, turn_request, turn_response, Open, Refused, Took, TurnRef, TurnRequest,
    TurnResponse,
};
use run_ports::{Bearer, Token};
use tokio::sync::mpsc;
use tonic::codegen::tokio_stream::wrappers::ReceiverStream;
use tonic::Code;

use crate::runner::tests::{
    attach_key, bootstrap, daemon_over, dial, hello, store, with_key, Daemon, Stream, RUN, SESSION,
};

const TURN: &str = "4";

fn turn_of(run: &str) -> TurnRef {
    TurnRef {
        run: run.to_string(),
        turn: TURN.to_string(),
    }
}

fn open(run: &str) -> TurnRequest {
    TurnRequest {
        kind: Some(turn_request::Kind::Open(Open {
            turn: Some(turn_of(run)),
        })),
    }
}

/// A runner's side of one Turn stream.
struct Turn {
    up: mpsc::Sender<TurnRequest>,
    down: tonic::Streaming<TurnResponse>,
}

async fn dial_turn(
    daemon: &Daemon,
    bearer: &Bearer,
    first: TurnRequest,
) -> Result<Turn, tonic::Status> {
    let (up, receiver) = mpsc::channel(8);
    up.send(first).await.unwrap();
    let down = RunnerServiceClient::new(daemon.channel.clone())
        .turn(with_key(ReceiverStream::new(receiver), bearer))
        .await?
        .into_inner();
    Ok(Turn { up, down })
}

/// The runner, attached and welcomed.
async fn attached(daemon: &Daemon) -> Stream {
    let mut runner = dial(&daemon.channel, &attach_key(), hello(SESSION))
        .await
        .unwrap();
    runner.down.message().await.unwrap().unwrap(); // Welcome
    runner
}

/// The next feed down the Turn stream, by id.
async fn next_fed(turn: &mut Turn) -> String {
    match turn.down.message().await.unwrap().unwrap().kind {
        Some(turn_response::Kind::Feed(feed)) => feed.message_id,
        other => panic!("a feed, not {other:?}"),
    }
}

/// A Turn stream whose first message is not Open is refused as an invalid argument under its own
/// open-missing code.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_turn_stream_that_does_not_begin_with_open_is_refused_by_code() {
    let daemon = daemon_over(&store()).await;
    let took = TurnRequest {
        kind: Some(turn_request::Kind::Took(Took::default())),
    };
    let refused = dial_turn(&daemon, &attach_key(), took).await.err().unwrap();
    assert_eq!(refused.code(), Code::InvalidArgument);
    assert_eq!(refused.message(), "daemon-api-runner-open-missing");
}

/// A Turn stream is the attach key's alone: the key opens its own run's turns only, and another
/// run's turn, the bootstrap token (which only the control stream exchanges) and another key each
/// open none.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_turn_is_opened_with_its_own_runs_attach_key_only() {
    let daemon = daemon_over(&store()).await;
    let _runner = attached(&daemon).await;
    let other = "5f0c7a52-1111-5111-8111-000000000009";
    let cases = [
        ("another run's turn", attach_key(), open(other)),
        (
            "the bootstrap token",
            Bearer::compose(RUN, &bootstrap()),
            open(RUN),
        ),
        (
            "another key",
            Bearer::compose(RUN, &Token::from_bytes([1; 32])),
            open(RUN),
        ),
    ];
    for (what, bearer, first) in cases {
        let refused = dial_turn(&daemon, &bearer, first).await.err();
        assert_eq!(
            refused.map(|s| s.code()),
            Some(Code::Unauthenticated),
            "{what}"
        );
    }
}

mod feeding {
    use std::sync::Mutex;

    use angzarr_coordinator::angzarr_ports::BoxFuture;
    use angzarr_coordinator::Credential;
    use daemon_api::{Due, MessageTexts, RunOwed};
    use daemon_proto::runner::{
        Accepted, Closing, Queued, RecordRequest, RecordResponse, SendRequest, SendResponse,
        WriteDelivery,
    };

    use super::*;
    use crate::runner::tests::{daemon_serving, hello_after, turn_due, Owes, Texts};
    use crate::RunnerWrites;
    use daemon_proto::runner::{attach_request, AttachRequest};

    /// The facts recorded, in order, as the store would have them.
    #[derive(Default)]
    struct Recorded {
        facts: Mutex<Vec<RecordRequest>>,
        wrote: tokio::sync::Notify,
        /// Answer every record as a duplicate: the fact was recorded before.
        duplicate: std::sync::atomic::AtomicBool,
        /// How many of the next records fail (the store was not reachable), each counted in
        /// `facts` as asked.
        failing: std::sync::atomic::AtomicUsize,
    }

    impl Recorded {
        async fn until(&self, count: usize) -> Vec<RecordRequest> {
            loop {
                let wrote = self.wrote.notified();
                tokio::pin!(wrote);
                wrote.as_mut().enable();
                let facts = self.facts.lock().unwrap().clone();
                if facts.len() >= count {
                    return facts;
                }
                wrote.await;
            }
        }
    }

    impl RunnerWrites for Recorded {
        fn record<'a>(
            &'a self,
            _: &'a Credential,
            _: Option<&'a str>,
            request: RecordRequest,
        ) -> BoxFuture<'a, Result<RecordResponse, tonic::Status>> {
            Box::pin(async move {
                self.facts.lock().unwrap().push(request);
                self.wrote.notify_waiters();
                let failing = self.failing.load(std::sync::atomic::Ordering::SeqCst);
                if failing > 0 {
                    self.failing
                        .store(failing - 1, std::sync::atomic::Ordering::SeqCst);
                    return Err(tonic::Status::unavailable("the store is away"));
                }
                let delivery = match self.duplicate.load(std::sync::atomic::Ordering::SeqCst) {
                    true => WriteDelivery::Duplicate,
                    false => WriteDelivery::Applied,
                };
                Ok(RecordResponse {
                    accepted: Some(Accepted {
                        delivery: delivery.into(),
                    }),
                })
            })
        }

        fn send<'a>(
            &'a self,
            _: &'a Credential,
            _: Option<&'a str>,
            _: SendRequest,
        ) -> BoxFuture<'a, Result<SendResponse, tonic::Status>> {
            Box::pin(async { Err(tonic::Status::unimplemented("no sends")) })
        }
    }

    struct World {
        daemon: Daemon,
        owes: Arc<Owes>,
        recorded: Arc<Recorded>,
    }

    async fn world(dues: Vec<Due>) -> World {
        world_over(dues, Arc::new(Recorded::default())).await
    }

    async fn world_over(dues: Vec<Due>, recorded: Arc<Recorded>) -> World {
        let owes = Arc::new(Owes::default());
        owes.set(RUN, dues);
        let daemon = daemon_serving(
            &store(),
            Arc::clone(&recorded) as Arc<dyn RunnerWrites>,
            Some((
                Arc::clone(&owes) as Arc<dyn RunOwed>,
                Arc::new(Texts) as Arc<dyn MessageTexts>,
            )),
        )
        .await;
        World {
            daemon,
            owes,
            recorded,
        }
    }

    /// Attach with `resume_after`, past the Welcome.
    async fn attach_after(world: &World, resume_after: u64) -> Stream {
        let mut runner = dial(
            &world.daemon.channel,
            &attach_key(),
            hello_after(SESSION, resume_after),
        )
        .await
        .unwrap();
        runner.down.message().await.unwrap().unwrap(); // Welcome
        runner
    }

    /// The next control message down, which must be a TurnReady, as the turn it names.
    async fn next_ready(runner: &mut Stream) -> String {
        match runner.down.message().await.unwrap().unwrap().kind {
            Some(attach_response::Kind::TurnReady(ready)) => ready.turn.unwrap().turn,
            other => panic!("a TurnReady, not {other:?}"),
        }
    }

    fn took(id: &str) -> TurnRequest {
        TurnRequest {
            kind: Some(turn_request::Kind::Took(Took {
                message_id: id.to_string(),
                queued: Queued::Written.into(),
            })),
        }
    }

    fn open_turn(turn: &str) -> TurnRequest {
        TurnRequest {
            kind: Some(turn_request::Kind::Open(Open {
                turn: Some(TurnRef {
                    run: RUN.to_string(),
                    turn: turn.to_string(),
                }),
            })),
        }
    }

    /// A Hello of attach number `attach`.
    fn hello_attach(attach: u64) -> AttachRequest {
        AttachRequest {
            kind: Some(attach_request::Kind::Hello(daemon_proto::runner::Hello {
                runner_id: "runner-1".to_string(),
                session: SESSION.to_string(),
                attach,
                ..Default::default()
            })),
        }
    }

    /// A Hello of attach number `attach` from a runner whose last outage was in `outage`.
    fn hello_after_outage(
        attach: u64,
        outage: daemon_proto::runner::runner_state::Outage,
    ) -> AttachRequest {
        AttachRequest {
            kind: Some(attach_request::Kind::Hello(daemon_proto::runner::Hello {
                runner_id: "runner-1".to_string(),
                session: SESSION.to_string(),
                attach,
                state: Some(daemon_proto::runner::RunnerState {
                    outage: Some(outage),
                    ..Default::default()
                }),
                ..Default::default()
            })),
        }
    }

    fn in_grace() -> daemon_proto::runner::runner_state::Outage {
        daemon_proto::runner::runner_state::Outage::Grace(daemon_proto::runner::OutageGrace {
            since: None,
        })
    }

    /// Attach as `hello`, past the Welcome.
    async fn attach_as(world: &World, hello: AttachRequest) -> Stream {
        let mut runner = dial(&world.daemon.channel, &attach_key(), hello)
            .await
            .unwrap();
        runner.down.message().await.unwrap().unwrap(); // Welcome
        runner
    }

    /// An attach records the grant of an outage warning on the run, keyed by the attach, and tells
    /// the runner the page it cites: the warning's right is recorded while the daemon is up.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn an_attach_records_the_outage_warning_grant_then_tells_the_runner_its_page() {
        let world = world(vec![]).await;
        let mut runner = attach_as(&world, hello_attach(2)).await;

        match runner.down.message().await.unwrap().unwrap().kind {
            Some(attach_response::Kind::OutageWarnGrant(grant)) => {
                let cause = grant.cause.unwrap();
                assert_eq!(cause.stream, format!("runs/{RUN}"));
                assert_eq!(cause.sequence, 2);
            }
            other => panic!("an OutageWarnGrant, not {other:?}"),
        }
        let facts = world.recorded.until(1).await;
        assert_eq!(facts[0].fact_id, runs::outage_warn_key(RUN, 2));
        assert_eq!(
            facts[0].stream,
            i32::from(daemon_proto::runner::OwnStream::Run)
        );
    }

    /// A grant resent (the same attach's, answered DUPLICATE) mints nothing: the runner is told no
    /// page, so it holds no right to warn.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_resent_outage_warning_grant_is_a_duplicate_and_tells_the_runner_nothing() {
        let recorded = Arc::new(Recorded::default());
        recorded
            .duplicate
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let world = world_over(vec![], recorded).await;
        let mut runner = attach_as(&world, hello_attach(2)).await;
        world.recorded.until(1).await;

        // A marker after the attach: what the attach sent comes before it.
        world
            .daemon
            .registry
            .send(
                RUN,
                attach_response::Kind::Leaving(daemon_proto::runner::Leaving::default()),
            )
            .unwrap();
        let next = runner.down.message().await.unwrap().unwrap();
        assert!(
            matches!(next.kind, Some(attach_response::Kind::Leaving(_))),
            "{next:?}"
        );
    }

    /// A re-attach after an outage that warned the engine records that the daemon is back, keyed
    /// by the attach, before it tells the runner the page: the withdrawal's right is recorded.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_reattach_after_a_warned_outage_records_the_daemon_back_then_tells_the_runner() {
        let world = world(vec![]).await;
        let mut runner = attach_as(&world, hello_after_outage(3, in_grace())).await;

        let granted = runner.down.message().await.unwrap().unwrap();
        assert!(matches!(
            granted.kind,
            Some(attach_response::Kind::OutageWarnGrant(_))
        ));
        match runner.down.message().await.unwrap().unwrap().kind {
            Some(attach_response::Kind::OutageBack(back)) => {
                let cause = back.cause.unwrap();
                assert_eq!(cause.stream, format!("runs/{RUN}"));
                assert_eq!(cause.sequence, 3);
            }
            other => panic!("an OutageBack, not {other:?}"),
        }
        let facts = world.recorded.until(2).await;
        assert_eq!(facts[1].fact_id, runs::outage_back_key(RUN, 3));
    }

    /// A re-attach after an outage that warned nobody records nothing of it and tells nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_reattach_after_an_unwarned_outage_records_no_daemon_back() {
        let detached = daemon_proto::runner::runner_state::Outage::Detached(
            daemon_proto::runner::OutageDetached {},
        );
        let world = world(vec![]).await;
        let mut runner = attach_as(&world, hello_after_outage(3, detached)).await;
        let _grant = runner.down.message().await.unwrap().unwrap();
        world
            .daemon
            .registry
            .send(
                RUN,
                attach_response::Kind::Leaving(daemon_proto::runner::Leaving::default()),
            )
            .unwrap();
        let next = runner.down.message().await.unwrap().unwrap();
        assert!(matches!(next.kind, Some(attach_response::Kind::Leaving(_))));
        let facts = world.recorded.facts.lock().unwrap().clone();
        assert_eq!(facts.len(), 1, "the grant alone");
        assert_eq!(facts[0].fact_id, runs::outage_warn_key(RUN, 3));
    }

    /// The daemon's record that it is back resent (DUPLICATE) tells the runner nothing: no page,
    /// no withdrawal.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_resent_daemon_back_record_is_a_duplicate_and_tells_the_runner_nothing() {
        let recorded = Arc::new(Recorded::default());
        recorded
            .duplicate
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let world = world_over(vec![], recorded).await;
        let mut runner = attach_as(&world, hello_after_outage(3, in_grace())).await;
        world.recorded.until(2).await;
        world
            .daemon
            .registry
            .send(
                RUN,
                attach_response::Kind::Leaving(daemon_proto::runner::Leaving::default()),
            )
            .unwrap();
        let next = runner.down.message().await.unwrap().unwrap();
        assert!(
            matches!(next.kind, Some(attach_response::Kind::Leaving(_))),
            "{next:?}"
        );
    }

    /// A runner that counts no attach (ordinal zero) is granted nothing, and nothing is recorded.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn an_attach_with_no_ordinal_records_no_grant() {
        let world = world(vec![]).await;
        let mut runner = attach_as(&world, hello_attach(0)).await;
        world
            .daemon
            .registry
            .send(
                RUN,
                attach_response::Kind::Leaving(daemon_proto::runner::Leaving::default()),
            )
            .unwrap();
        let next = runner.down.message().await.unwrap().unwrap();
        assert!(matches!(next.kind, Some(attach_response::Kind::Leaving(_))));
        assert!(world.recorded.facts.lock().unwrap().is_empty());
    }

    /// A client attaching with resume_after 0 is told every turn its run owes, oldest first.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_client_attaching_with_resume_after_zero_is_told_every_owed_turn() {
        let world = world(vec![turn_due(3, &["a"]), turn_due(5, &["b"])]).await;
        let mut runner = attach_after(&world, 0).await;
        assert_eq!(next_ready(&mut runner).await, "3");
        assert_eq!(next_ready(&mut runner).await, "5");
    }

    /// A clear owed is recorded handed on the session before it is told (rule 6), told down the
    /// control stream as a `Clear` citing its page, and recorded fed on the run, in that order; the
    /// turn behind it is told after it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_clear_owed_is_recorded_handed_then_told_then_recorded_fed() {
        let clear = Due::Clear {
            sequence: 3,
            clear_id: "c1".to_string(),
            session: crate::runner::tests::SESSION.to_string(),
        };
        let world = world(vec![clear.clone(), turn_due(5, &["after"])]).await;
        let mut runner = attach_after(&world, 0).await;
        match runner.down.message().await.unwrap().unwrap().kind {
            Some(attach_response::Kind::Clear(told)) => {
                assert_eq!(told.clear_id, "c1");
                assert_eq!(told.cause.unwrap().sequence, 3);
            }
            other => panic!("a Clear, not {other:?}"),
        }
        let facts = world.recorded.until(2).await;
        assert_eq!(
            facts[0].fact_id,
            sessions::clear_handed_key(crate::runner::tests::SESSION, "c1")
        );
        assert_eq!(
            facts[0].stream,
            i32::from(daemon_proto::runner::OwnStream::Session)
        );
        assert_eq!(facts[1].fact_id, runs::clear_fed_key(RUN, "c1"));
        assert_eq!(
            facts[1].stream,
            i32::from(daemon_proto::runner::OwnStream::Run)
        );
        // Fed, the clear is owed no more: the turn behind it is told.
        world.owes.set(RUN, vec![turn_due(5, &["after"])]);
        assert_eq!(next_ready(&mut runner).await, "5");
    }

    /// The same message refused again is recorded again under the key of its attempt, so the run
    /// counts the refusals and gives the message up; a resend of one refusal stays a DUPLICATE.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_message_refused_again_is_recorded_under_the_key_of_its_attempt() {
        let mut due = turn_due(3, &["m1"]);
        if let Due::Turn { attempts, .. } = &mut due {
            *attempts = 2;
        }
        let world = world(vec![due]).await;
        let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn("3"))
            .await
            .unwrap();
        assert_eq!(next_fed(&mut turn).await, "m1");
        turn.up
            .send(TurnRequest {
                kind: Some(turn_request::Kind::Refused(Refused {
                    message_id: "m1".to_string(),
                    ..Refused::default()
                })),
            })
            .await
            .unwrap();
        let facts = world.recorded.until(2).await;
        assert_eq!(
            facts[1].fact_id,
            runs::feed_refused_key(RUN, 3, &["m1".to_string()], 2)
        );
    }

    /// A clear whose runner cannot take it now (its control stream is backed up) is neither recorded
    /// handed nor recorded fed, and the feed still owes it: recording it handed and then failing to tell
    /// it would answer every retry DUPLICATE and feed what was held behind it into the old conversation.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_clear_a_backlogged_runner_cannot_take_is_recorded_nowhere_and_stays_owed() {
        use crate::runner::{tell_owed, Acting, Feeding, Registry, Told};
        let registry = Arc::new(Registry::default());
        let (_attachment, _unread) = registry.attach(RUN);
        // Fill the control stream to its backlog: nothing reads it.
        while registry
            .send(
                RUN,
                attach_response::Kind::Leaving(daemon_proto::runner::Leaving::default()),
            )
            .is_ok()
        {}
        let owes = Arc::new(crate::runner::tests::Owes::default());
        let clear = Due::Clear {
            sequence: 3,
            clear_id: "c1".to_string(),
            session: crate::runner::tests::SESSION.to_string(),
        };
        owes.set(RUN, vec![clear]);
        let feeding = Feeding {
            owed: Arc::clone(&owes) as Arc<dyn RunOwed>,
            texts: Arc::new(Texts) as Arc<dyn MessageTexts>,
            retell: Arc::default(),
        };
        let recorded = Arc::new(Recorded::default());
        let acting = Acting {
            writes: Arc::clone(&recorded) as Arc<dyn RunnerWrites>,
            credential: Credential::bearer(b"key".to_vec()),
        };
        let mut told = Told::default();
        assert_eq!(
            tell_owed(&feeding, &acting, &registry, RUN, &mut told).await,
            Ok(())
        );
        assert!(told.owes(3, 0), "not told: the feed still owes the clear");
        assert!(
            recorded.facts.lock().unwrap().is_empty(),
            "neither handed nor fed was recorded"
        );
    }

    /// A turn whose fed record FAILS (the write did not reach the store) is told again on the same
    /// attach, not only when the runner re-attaches: nothing was handed (rule 6, the record comes
    /// first), the feed still owes it, and the control stream had told it once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_turn_whose_fed_record_failed_is_told_again_on_the_same_attach() {
        let recorded = Arc::new(Recorded::default());
        recorded
            .failing
            .store(1, std::sync::atomic::Ordering::SeqCst);
        let world = world_over(vec![turn_due(4, &["m1"])], recorded).await;
        let mut runner = attach_after(&world, 0).await;
        assert_eq!(next_ready(&mut runner).await, "4");
        let mut first = dial_turn(&world.daemon, &attach_key(), open_turn("4"))
            .await
            .unwrap();
        assert!(
            first.down.message().await.unwrap().is_none(),
            "the record failed: nothing was handed"
        );
        let again =
            tokio::time::timeout(std::time::Duration::from_secs(10), next_ready(&mut runner))
                .await
                .expect("the turn is told again on this attach");
        assert_eq!(again, "4");
        let mut again = dial_turn(&world.daemon, &attach_key(), open_turn("4"))
            .await
            .unwrap();
        assert_eq!(next_fed(&mut again).await, "m1");
        assert_eq!(world.recorded.until(2).await.len(), 2);
    }

    /// A message told again after the engine refused or held it is recorded fed under the key of its
    /// attempt: under the first attempt's key the record would be a DUPLICATE, nothing would fold, and
    /// the message would be owed again for good.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_message_told_again_is_recorded_fed_under_the_key_of_its_attempt() {
        let mut due = turn_due(3, &["m1"]);
        if let Due::Turn { attempts, .. } = &mut due {
            *attempts = 1;
        }
        let world = world(vec![due]).await;
        let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn("3"))
            .await
            .unwrap();
        assert_eq!(next_fed(&mut turn).await, "m1");
        let facts = world.recorded.until(1).await;
        let ids = ["m1".to_string()];
        assert_eq!(
            facts[0].fact_id,
            runs::turn_fed_key_attempt(RUN, 3, &ids, 1)
        );
        assert_ne!(facts[0].fact_id, runs::turn_fed_key(RUN, 3, &ids));
    }

    /// A client attaching at sequence s is told only what comes after s.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_client_attaching_at_a_sequence_is_told_only_what_comes_after() {
        let world = world(vec![turn_due(3, &["a"]), turn_due(5, &["b"])]).await;
        let mut runner = attach_after(&world, 3).await;
        assert_eq!(next_ready(&mut runner).await, "5");
        let leaving = attach_response::Kind::Leaving(daemon_proto::runner::Leaving::default());
        assert_eq!(
            world.daemon.registry.send(RUN, leaving),
            Ok(3),
            "Welcome (1) and one TurnReady (2) only"
        );
    }

    /// Rule 6, a DUPLICATE answer does nothing: a message whose fed record is answered DUPLICATE was
    /// recorded fed before, so handing it to the engine again would hand over what the record says
    /// was handed, and nothing would fold to stop the next attach doing it once more.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_message_whose_fed_record_is_a_duplicate_is_not_sent() {
        let recorded = Arc::new(Recorded::default());
        recorded
            .duplicate
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let world = world_over(vec![turn_due(4, &["m1"])], Arc::clone(&recorded)).await;
        let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn("4"))
            .await
            .unwrap();
        world.recorded.until(1).await;
        assert!(
            turn.down.message().await.unwrap().is_none(),
            "nothing was sent down the stream"
        );
    }

    /// A turn refused twice on one attach is told twice: each refusal raises the count, and the client
    /// is told the turn again at each.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_turn_refused_again_on_the_same_attach_is_told_again() {
        let world = world(vec![turn_due(3, &["a"])]).await;
        let mut runner = attach_after(&world, 0).await;
        assert_eq!(next_ready(&mut runner).await, "3");
        for refusals in 1..=2 {
            let mut due = turn_due(3, &["a"]);
            if let Due::Turn { attempts, .. } = &mut due {
                *attempts = refusals;
            }
            world.owes.set(RUN, vec![due]);
            assert_eq!(next_ready(&mut runner).await, "3", "refusal {refusals}");
        }
    }

    /// A turn the engine refused is owed again once the feed releases its hold, and the attached client
    /// is told it again: the feed lists it past what was told, so only its count of refusals shows.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_turn_refused_after_it_was_told_is_told_again_to_the_attached_client() {
        let world = world(vec![turn_due(3, &["a"])]).await;
        let mut runner = attach_after(&world, 0).await;
        assert_eq!(next_ready(&mut runner).await, "3");
        let mut refused = turn_due(3, &["a"]);
        if let Due::Turn { attempts, .. } = &mut refused {
            *attempts = 1;
        }
        world.owes.set(RUN, vec![refused]);
        assert_eq!(next_ready(&mut runner).await, "3");
    }

    /// A turn the run comes to owe while the client is attached is told it when the feed moves,
    /// and a turn already told is not told again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_turn_queued_while_attached_is_told_when_the_feed_moves() {
        let world = world(vec![turn_due(3, &["a"])]).await;
        let mut runner = attach_after(&world, 0).await;
        assert_eq!(next_ready(&mut runner).await, "3");
        world
            .owes
            .set(RUN, vec![turn_due(3, &["a"]), turn_due(7, &["c"])]);
        assert_eq!(next_ready(&mut runner).await, "7");
    }

    /// A stop owed is told as a Close citing its sequence, and the run's end as a dismissal.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_stop_is_told_as_a_close_and_the_end_as_a_dismissal() {
        let world = world(vec![Due::Stop { sequence: 4 }, Due::End { sequence: 6 }]).await;
        let mut runner = attach_after(&world, 0).await;
        match runner.down.message().await.unwrap().unwrap().kind {
            Some(attach_response::Kind::Close(close)) => {
                assert_eq!(close.cause.unwrap().sequence, 4);
            }
            other => panic!("a Close, not {other:?}"),
        }
        assert!(matches!(
            runner.down.message().await.unwrap().unwrap().kind,
            Some(attach_response::Kind::Dismiss(ref dismiss))
                if dismiss.why == i32::from(daemon_proto::runner::DismissReason::Closed)
        ));
    }

    /// A run the feed does not know as terminal is told nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_run_the_feed_does_not_serve_is_told_nothing() {
        let world = world(vec![]).await;
        world.owes.state.lock().unwrap().1.remove(RUN);
        let _runner = attach_after(&world, 0).await;
        let leaving = attach_response::Kind::Leaving(daemon_proto::runner::Leaving::default());
        assert_eq!(world.daemon.registry.send(RUN, leaving), Ok(2));
    }

    /// An opened turn is fed message by message with its sequence, each as the run's own text, and
    /// each message is recorded fed BEFORE it is sent (rule 6), keyed by the run, sequence and message.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_turn_opened_is_fed_and_each_message_is_recorded_fed_before_it_is_sent() {
        let world = world(vec![turn_due(3, &["a", "b"])]).await;
        let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn("3"))
            .await
            .unwrap();
        for id in ["a", "b"] {
            match turn.down.message().await.unwrap().unwrap().kind {
                Some(turn_response::Kind::Feed(feed)) => {
                    assert_eq!(feed.message_id, id);
                    assert_eq!(feed.text, format!("text of {id}"));
                    assert_eq!(feed.sequence, 3);
                    assert_eq!(feed.cause.unwrap().sequence, 3);
                }
                other => panic!("a feed, not {other:?}"),
            }
            // Already recorded when it arrives: recorded before the hand.
            let recorded = world.recorded.facts.lock().unwrap().len();
            assert!(recorded >= 1, "{id} is recorded fed before it is given");
            turn.up.send(took(id)).await.unwrap();
        }
        let facts = world.recorded.until(2).await;
        assert_eq!(
            facts[0].fact_id,
            runs::turn_fed_key(RUN, 3, &["a".to_string()])
        );
        assert_eq!(
            facts[1].fact_id,
            runs::turn_fed_key(RUN, 3, &["b".to_string()])
        );
        assert_eq!(
            facts[0].stream,
            i32::from(daemon_proto::runner::OwnStream::Run)
        );
        assert!(facts[0]
            .fact
            .as_ref()
            .unwrap()
            .type_url
            .ends_with("RecordTurnFed"));
        assert!(
            turn.down.message().await.unwrap().is_none(),
            "the turn's stream ends"
        );
        assert_eq!(world.recorded.facts.lock().unwrap().len(), 2);
    }

    /// A message the engine only holds behind a turn in flight stays recorded fed (recorded before it was
    /// sent, as every message is): the engine's adapter writes it itself when the turn ends, and a host lost
    /// after that write and before the engine's turn start is recorded must not owe it again, which an
    /// un-feeding at the hold would. The runner un-feeds it only when its engine exits still holding it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_message_the_engine_only_holds_stays_recorded_fed() {
        let world = world(vec![turn_due(3, &["m1"])]).await;
        let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn("3"))
            .await
            .unwrap();
        assert_eq!(next_fed(&mut turn).await, "m1");
        turn.up
            .send(TurnRequest {
                kind: Some(turn_request::Kind::Took(Took {
                    message_id: "m1".to_string(),
                    queued: Queued::Held.into(),
                })),
            })
            .await
            .unwrap();
        assert!(
            turn.down.message().await.unwrap().is_none(),
            "the turn's stream ends"
        );
        let facts = world.recorded.facts.lock().unwrap().clone();
        assert_eq!(facts.len(), 1, "only its fed record: {facts:?}");
        assert_eq!(
            facts[0].fact_id,
            runs::turn_fed_key(RUN, 3, &["m1".to_string()])
        );
    }

    /// A turn the feed no longer owes (fed already) is served an empty stream and records nothing;
    /// a message whose text is unknown is not fed and not recorded fed.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn an_unowed_turn_is_empty_and_an_unknown_message_is_not_fed() {
        let world = world(vec![turn_due(3, &["unknown", "a"])]).await;
        let mut gone = dial_turn(&world.daemon, &attach_key(), open_turn("9"))
            .await
            .unwrap();
        assert!(gone.down.message().await.unwrap().is_none());
        let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn("3"))
            .await
            .unwrap();
        assert_eq!(next_fed(&mut turn).await, "a");
        turn.up.send(took("a")).await.unwrap();
        let facts = world.recorded.until(1).await;
        assert_eq!(
            facts[0].fact_id,
            runs::turn_fed_key(RUN, 3, &["a".to_string()])
        );
    }

    /// A client that closes its stream with a message unanswered: each message was recorded fed
    /// before it was sent, so both are recorded fed and none is recorded refused (the unanswered one
    /// is lost with the stream, as the ruling accepts).
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_stream_closed_early_leaves_every_sent_message_recorded_fed() {
        let world = world(vec![turn_due(3, &["a", "b"])]).await;
        let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn("3"))
            .await
            .unwrap();
        assert_eq!(next_fed(&mut turn).await, "a");
        turn.up.send(took("a")).await.unwrap();
        turn.up
            .send(TurnRequest {
                kind: Some(turn_request::Kind::Closing(Closing::default())),
            })
            .await
            .unwrap();
        let facts = world.recorded.until(2).await;
        assert_eq!(
            facts[0].fact_id,
            runs::turn_fed_key(RUN, 3, &["a".to_string()])
        );
        assert_eq!(
            facts[1].fact_id,
            runs::turn_fed_key(RUN, 3, &["b".to_string()])
        );
    }

    /// A message the engine refuses is recorded refused, as a range of its own keyed by the run,
    /// the sequence and the refused messages, beside the fed record of what it took.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_refused_message_is_recorded_refused_beside_what_was_taken() {
        let world = world(vec![turn_due(3, &["a", "b"])]).await;
        let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn("3"))
            .await
            .unwrap();
        assert_eq!(next_fed(&mut turn).await, "a");
        turn.up.send(took("a")).await.unwrap();
        assert_eq!(next_fed(&mut turn).await, "b");
        turn.up
            .send(TurnRequest {
                kind: Some(turn_request::Kind::Refused(Refused {
                    message_id: "b".to_string(),
                    ..Refused::default()
                })),
            })
            .await
            .unwrap();
        let facts = world.recorded.until(3).await;
        assert_eq!(
            facts[0].fact_id,
            runs::turn_fed_key(RUN, 3, &["a".to_string()])
        );
        assert_eq!(
            facts[2].fact_id,
            runs::feed_refused_key(RUN, 3, &["b".to_string()], 0)
        );
        assert!(facts[2]
            .fact
            .as_ref()
            .unwrap()
            .type_url
            .ends_with("RecordFeedRefused"));
    }

    /// Every message fed cites what the run's record of it answers to: a turn's, the page that
    /// queued it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_feed_cites_the_page_that_queued_its_turn() {
        let world = world(vec![turn_due(5, &["m1"])]).await;
        let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn("5"))
            .await
            .unwrap();
        match turn.down.message().await.unwrap().unwrap().kind {
            Some(turn_response::Kind::Feed(feed)) => {
                assert_eq!(feed.cause.unwrap().stream, format!("runs/{RUN}"));
                assert_eq!(feed.sequence, 5);
            }
            other => panic!("a feed, not {other:?}"),
        }
    }

    /// A turn queued as a retry of a lost one is fed with the text its retry asks for, and one
    /// that is not, without: the mark reaches the place the text is made.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_retry_turn_is_fed_text_made_for_a_retry() {
        let mut due = turn_due(6, &["m1"]);
        if let Due::Turn { retry, .. } = &mut due {
            *retry = true;
        }
        let world = world(vec![due, turn_due(7, &["m2"])]).await;
        for (sequence, wanted) in [("6", "text of m1 (a retry)"), ("7", "text of m2")] {
            let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn(sequence))
                .await
                .unwrap();
            match turn.down.message().await.unwrap().unwrap().kind {
                Some(turn_response::Kind::Feed(feed)) => assert_eq!(feed.text, wanted),
                other => panic!("a feed, not {other:?}"),
            }
        }
    }

    /// A steer is a turn of its own, as every hand is: it is fed down its own Turn stream as a
    /// steer, citing the `TurnQueued` page that queued it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_steer_turn_is_fed_as_a_steer_citing_its_own_page() {
        let world = world(vec![Due::Turn {
            sequence: 7,
            session: crate::runner::tests::SESSION.to_string(),
            message_ids: vec!["m2".to_string()],
            delivery: daemon_proto::ctxloom::r#type::v1::Delivery::Steer as i32,
            attempts: 0,
            retry: false,
        }])
        .await;
        let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn("7"))
            .await
            .unwrap();
        match turn.down.message().await.unwrap().unwrap().kind {
            Some(turn_response::Kind::Feed(feed)) => {
                assert_eq!(feed.message_id, "m2");
                assert_eq!(feed.cause.unwrap().sequence, 7);
                assert_eq!(
                    feed.delivery,
                    daemon_proto::ctxloom::r#type::v1::Delivery::Steer as i32
                );
            }
            other => panic!("a feed, not {other:?}"),
        }
    }

    /// A message the engine refuses, and so every later one of its turn (none overtakes it), is
    /// recorded refused, and the feed owes them again in order; what was fed before the refusal
    /// is recorded fed and not sent again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_message_its_runner_refuses_is_sent_again_on_a_later_round() {
        let world = world(vec![turn_due(3, &["m1", "m2", "m3"])]).await;
        let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn("3"))
            .await
            .unwrap();
        assert_eq!(next_fed(&mut turn).await, "m1");
        turn.up.send(took("m1")).await.unwrap();
        for id in ["m2", "m3"] {
            assert_eq!(next_fed(&mut turn).await, id);
            turn.up
                .send(TurnRequest {
                    kind: Some(turn_request::Kind::Refused(Refused {
                        message_id: id.to_string(),
                        ..Refused::default()
                    })),
                })
                .await
                .unwrap();
        }
        let facts = world.recorded.until(4).await;
        assert_eq!(
            facts[0].fact_id,
            runs::turn_fed_key(RUN, 3, &["m1".to_string()])
        );
        assert_eq!(
            facts[3].fact_id,
            runs::feed_refused_key(RUN, 3, &["m2".to_string(), "m3".to_string()], 0)
        );
    }

    /// An interrupt the engine reports it took as a cut of the turn in flight (`Interrupting`) is
    /// recorded as an observed outcome on the run, after its fed record, keyed by the run, the turn
    /// and the message, so the same report sent again is the same fact (a DUPLICATE).
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn an_interrupt_the_engine_took_as_a_cut_is_recorded_observed_under_its_own_key() {
        let world = world(vec![Due::Turn {
            sequence: 4,
            session: crate::runner::tests::SESSION.to_string(),
            message_ids: vec!["m2".to_string()],
            delivery: daemon_proto::ctxloom::r#type::v1::Delivery::Interrupt as i32,
            attempts: 0,
            retry: false,
        }])
        .await;
        let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn("4"))
            .await
            .unwrap();
        assert_eq!(next_fed(&mut turn).await, "m2");
        turn.up
            .send(TurnRequest {
                kind: Some(turn_request::Kind::Took(Took {
                    message_id: "m2".to_string(),
                    queued: Queued::Interrupting.into(),
                })),
            })
            .await
            .unwrap();
        let facts = world.recorded.until(2).await;
        assert!(facts[0]
            .fact
            .as_ref()
            .unwrap()
            .type_url
            .ends_with("RecordTurnFed"));
        assert_eq!(
            facts[1].fact_id,
            runs::interrupt_observed_key(RUN, 4, &["m2".to_string()])
        );
        assert!(facts[1]
            .fact
            .as_ref()
            .unwrap()
            .type_url
            .ends_with("RecordInterruptObserved"));
        assert_eq!(
            facts[1].stream,
            i32::from(daemon_proto::runner::OwnStream::Run)
        );
    }

    /// A message the engine wrote or held records no observation: only an interrupt it took as a cut
    /// does.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_message_the_engine_wrote_records_no_observation() {
        let world = world(vec![turn_due(3, &["m1"])]).await;
        let mut turn = dial_turn(&world.daemon, &attach_key(), open_turn("3"))
            .await
            .unwrap();
        assert_eq!(next_fed(&mut turn).await, "m1");
        turn.up.send(took("m1")).await.unwrap();
        assert!(turn.down.message().await.unwrap().is_none());
        assert_eq!(world.recorded.facts.lock().unwrap().len(), 1);
    }

    /// A turn owed a child whose runner is not attached is not lost and holds nothing: once the
    /// runner attaches, it is told the turn.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_turn_for_a_detached_runner_stays_owed_and_the_rounds_go_on() {
        let world = world(vec![turn_due(3, &["m1"])]).await;
        world
            .owes
            .set(RUN, vec![turn_due(3, &["m1"]), turn_due(6, &["m2"])]);
        let mut runner = attach_after(&world, 0).await;
        assert_eq!(next_ready(&mut runner).await, "3");
        assert_eq!(next_ready(&mut runner).await, "6");
    }

    /// The gate refuses a client without the run's credential on the feed's Turn stream, and on
    /// its Attach, and feeds it nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_client_without_the_runs_credential_is_refused() {
        let world = world(vec![turn_due(3, &["a"])]).await;
        let other = Bearer::compose(RUN, &Token::from_bytes([1; 32]));
        let refused = dial_turn(&world.daemon, &other, open_turn("3")).await.err();
        assert_eq!(refused.map(|s| s.code()), Some(Code::Unauthenticated));
        let refused = dial(&world.daemon.channel, &other, hello_after(SESSION, 0))
            .await
            .err();
        assert_eq!(refused.map(|s| s.code()), Some(Code::Unauthenticated));
        assert!(world.recorded.facts.lock().unwrap().is_empty());
    }
}

/// A turn whose fed record keeps failing is told again at most as many times as the limit says,
/// paced, and then not again on that attach: a store that stays away is not asked in a loop.
#[tokio::test]
async fn a_turn_whose_fed_record_keeps_failing_is_told_again_a_bounded_number_of_times() {
    let retell = Arc::new(super::Retell::paced(std::time::Duration::from_millis(1), 3));
    let wake = retell.wake(RUN);
    let mut told = 0;
    for _ in 0..6 {
        retell.failed(RUN, 4);
        let woken =
            tokio::time::timeout(std::time::Duration::from_millis(300), wake.notified()).await;
        if woken.is_ok() {
            told += 1;
            assert_eq!(retell.take(RUN), [4].into());
        }
    }
    assert_eq!(told, 3);
}

/// A control stream that ended is not woken, and an earlier stream's end leaves a later attach's
/// place of the same run alone.
#[tokio::test]
async fn an_earlier_attachs_end_leaves_a_later_attachs_wake_alone() {
    let retell = Arc::new(super::Retell::paced(std::time::Duration::from_millis(1), 3));
    let earlier = retell.wake(RUN);
    let later = retell.wake(RUN);
    assert!(
        Arc::ptr_eq(&earlier, &later),
        "one place per run until forgotten"
    );
    retell.forget(RUN, &earlier);
    let fresh = retell.wake(RUN);
    assert!(!Arc::ptr_eq(&earlier, &fresh));
    retell.forget(RUN, &earlier);
    retell.failed(RUN, 7);
    tokio::time::timeout(std::time::Duration::from_millis(300), fresh.notified())
        .await
        .expect("the later attach is woken");
    assert_eq!(retell.take(RUN), [7].into());
}
